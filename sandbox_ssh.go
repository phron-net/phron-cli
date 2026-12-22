package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"regexp"
	"strings"

	"github.com/phron-net/phron-cli/tunnel"
)

const (
	sandboxSSHUsage = "phron sandbox ssh [ssh options] [user@]ID [-- ssh options] [command]"
	sandboxSCPUsage = "phron sandbox scp [scp options] [[user@]ID:]path ... [[user@]ID:]path"
	// sandboxUser is the login when the caller names none. ssh would send the local user's name, which a Sandbox
	// does not have; this name asks the Sandbox for its default account ("user" where it can run as it, otherwise
	// the account its agent runs as).
	sandboxUser = "phron-default"
)

// hostKeyPattern is the one line the host key may be: a second line would be a second known_hosts entry.
var hostKeyPattern = regexp.MustCompile(`^ssh-ed25519 [A-Za-z0-9+/=]+\n?$`)

// runSandboxSSH is `phron sandbox ssh`: the system ssh, with ssh-proxy as the ProxyCommand and the Sandbox's host
// key pinned. It returns the exit status of ssh. ssh options may come before the ID, so that rsync -e works.
func runSandboxSSH(args []string, stderr io.Writer) int {
	opts, rest := splitArgs(dropSeparator(args), sshValueFlags, true)
	if len(rest) == 0 {
		return usageFail(stderr, "want: "+sandboxSSHUsage)
	}
	login, id := splitLogin(rest[0])
	if !serverIDPattern.MatchString(id) {
		return usageFail(stderr, "want the Sandbox's ID (a UUID): "+sandboxSSHUsage)
	}
	more, command := splitArgs(dropSeparator(rest[1:]), sshValueFlags, true)
	opts = append(opts, more...)

	exe, err := os.Executable()
	if err != nil {
		return fail(stderr, err)
	}
	knownHosts, err := pinHostKey(id)
	if err != nil {
		return fail(stderr, err)
	}
	defer os.Remove(knownHosts)
	return runChild("ssh", sandboxSSHArgv(exe, id, knownHosts, login, opts, command), stderr)
}

// runSandboxSCP is `phron sandbox scp`: the system scp to or from one Sandbox.
func runSandboxSCP(args []string, stderr io.Writer) int {
	opts, operands := splitArgs(dropSeparator(args), scpValueFlags, false)
	if len(operands) < 2 {
		return usageFail(stderr, "want: "+sandboxSCPUsage)
	}
	id, named := "", false
	for _, op := range operands {
		user, ref, _, ok := remoteOperand(op)
		if !ok {
			continue
		}
		if !serverIDPattern.MatchString(ref) {
			return usageFail(stderr, "write a Sandbox's file as [user@]ID:path")
		}
		if id != "" && id != ref {
			return usageFail(stderr, "scp copies to or from one Sandbox at a time")
		}
		id, named = ref, named || user != ""
	}
	if id == "" {
		return usageFail(stderr, "no operand names a Sandbox; write one as [user@]ID:path")
	}
	exe, err := os.Executable()
	if err != nil {
		return fail(stderr, err)
	}
	knownHosts, err := pinHostKey(id)
	if err != nil {
		return fail(stderr, err)
	}
	defer os.Remove(knownHosts)
	return runChild("scp", sandboxSCPArgv(exe, id, knownHosts, named, opts, operands), stderr)
}

// pinOptions reach the Sandbox and trust only its host key. They come first: ssh takes the first value of an
// option, so neither the caller's options nor a configuration file can switch the check off.
func pinOptions(exe, id, knownHosts string) []string {
	return []string{
		"-o", proxyCommand(exe, "--sandbox "+id),
		"-o", `UserKnownHostsFile="` + strings.ReplaceAll(knownHosts, "%", "%%") + `"`,
		"-o", "GlobalKnownHostsFile=" + os.DevNull,
		"-o", "StrictHostKeyChecking=yes",
		"-o", "HostKeyAlias=" + id,
		"-o", "UpdateHostKeys=no",
	}
}

// sandboxSSHArgv is the argument list of the ssh that reaches the Sandbox. The default login comes after the
// caller's options, so that their -l wins.
func sandboxSSHArgv(exe, id, knownHosts, login string, opts, command []string) []string {
	argv := append(pinOptions(exe, id, knownHosts), opts...)
	dest := id
	if login != "" {
		dest = login + "@" + id
	} else {
		argv = append(argv, "-o", "User="+sandboxUser)
	}
	argv = append(argv, dest)
	return append(argv, command...)
}

// sandboxSCPArgv is the argument list of the scp. scp passes a user written in an operand after these options, so
// the default login is given only when no operand names one.
func sandboxSCPArgv(exe, id, knownHosts string, named bool, opts, operands []string) []string {
	argv := pinOptions(exe, id, knownHosts)
	if !named {
		argv = append(argv, "-o", "User="+sandboxUser)
	}
	argv = append(argv, opts...)
	return append(argv, operands...)
}

// pinHostKey reads the Sandbox's host key from the API, as the API client, and writes a known_hosts file holding
// only it. The caller removes the file.
func pinHostKey(id string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return "", err
	}
	key, err := sandboxHostKey(ctx, s.cfg.Endpoint, s.token, id)
	if err != nil {
		return "", err
	}
	f, err := os.CreateTemp("", "phron-known-hosts-*")
	if err != nil {
		return "", err
	}
	_, err = fmt.Fprintf(f, "%s %s\n", id, key)
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		os.Remove(f.Name())
		return "", err
	}
	return f.Name(), nil
}

// sandboxHostKey is GET /sandboxes/{id}/ssh/host-key: one "ssh-ed25519 ..." line, or the refusal's sentence.
func sandboxHostKey(ctx context.Context, endpoint, token, id string) (string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet,
		strings.TrimRight(endpoint, "/")+"/sandboxes/"+url.PathEscape(id)+"/ssh/host-key", nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("User-Agent", "phron-cli/"+version)
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return "", fmt.Errorf("could not reach the API: %w", err)
	}
	defer res.Body.Close()
	body, err := io.ReadAll(io.LimitReader(res.Body, 4<<10))
	if err != nil {
		return "", fmt.Errorf("could not read the host key: %w", err)
	}
	if res.StatusCode != http.StatusOK {
		var connectError struct {
			Message string `json:"message"`
		}
		sentence := strings.TrimSpace(string(body))
		if json.Unmarshal(body, &connectError) == nil && connectError.Message != "" {
			sentence = connectError.Message
		}
		if sentence == "" {
			return "", fmt.Errorf("the API refused the host key (%d)", res.StatusCode)
		}
		return "", errors.New(withResumeHint(sentence, id))
	}
	if !hostKeyPattern.Match(body) {
		return "", errors.New("the API's answer is not an SSH host key")
	}
	return strings.TrimSuffix(string(body), "\n"), nil
}

// withResumeHint adds the command to a refusal that asks for the Sandbox to be resumed.
func withResumeHint(sentence, id string) string {
	if strings.Contains(sentence, "Resume it") {
		return sentence + " Run: phron sandbox resume " + id
	}
	return sentence
}

// sandboxConn makes every end of an SSH connection say why: the API's close sentence, with the resume command where
// it applies, or that the connection was lost.
type sandboxConn struct {
	net.Conn
	id string
}

func (c sandboxConn) Read(p []byte) (int, error) {
	n, err := c.Conn.Read(p)
	var refused *tunnel.CloseError
	switch {
	case err == nil, errors.Is(err, net.ErrClosed), errors.Is(err, os.ErrClosed):
		return n, err
	case errors.As(err, &refused):
		return n, &tunnel.CloseError{Code: refused.Code, Reason: withResumeHint(refused.Reason, c.id)}
	}
	if d, ok := c.Conn.(interface{ Dropped() bool }); errors.Is(err, io.EOF) && (!ok || !d.Dropped()) {
		return n, err
	}
	return n, &tunnel.CloseError{Code: 1006, Reason: "the connection was lost, for example because the API restarted. Connect again."}
}

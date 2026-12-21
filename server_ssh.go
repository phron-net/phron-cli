package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"runtime"
	"strings"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// The options of ssh(1) and scp(1) that take a value, by their letters.
const (
	sshValueFlags = "BbcDEeFIiJLlmOoPpQRSWw"
	scpValueFlags = "cFiJloPS"
)

const (
	sshUsage = "phron server ssh [user@]<server> [-- ssh options] [command]"
	scpUsage = "phron server scp [scp options] [[user@]<server>:]<path> ... [[user@]<server>:]<path>"
)

// runSSH is `phron server ssh`: the system ssh to the Server's address, with
// ssh-proxy as the ProxyCommand. It returns the exit status of ssh.
func runSSH(args []string, stderr io.Writer) int {
	args = dropSeparator(args)
	if len(args) == 0 || strings.HasPrefix(args[0], "-") {
		return usageFail(stderr, "want: "+sshUsage)
	}
	login, ref := splitLogin(args[0])
	opts, command := splitArgs(args[1:], sshValueFlags, true)

	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	s, err := signIn(ctx)
	if err != nil {
		cancel()
		return fail(stderr, err)
	}
	srv, err := s.findServer(ctx, ref)
	cancel()
	if err != nil {
		return fail(stderr, err)
	}
	if err := reachable(srv, ref); err != nil {
		return fail(stderr, err)
	}
	exe, err := os.Executable()
	if err != nil {
		return fail(stderr, err)
	}
	return runChild("ssh", sshArgv(exe, srv.GetId(), login, srv.GetSshAddress(), opts, command), stderr)
}

// runSCP is `phron server scp`: the system scp, with ssh-proxy as the
// ProxyCommand and each operand that names the Server given its address. It
// returns the exit status of scp.
func runSCP(args []string, stderr io.Writer) int {
	args = dropSeparator(args)
	opts, operands := splitArgs(args, scpValueFlags, false)
	if len(operands) < 2 {
		return usageFail(stderr, "want: "+scpUsage)
	}

	type remote struct {
		idx             int
		user, ref, path string
	}
	var remotes []remote
	for i, op := range operands {
		if user, ref, path, ok := remoteOperand(op); ok {
			remotes = append(remotes, remote{idx: i, user: user, ref: ref, path: path})
		}
	}
	if len(remotes) == 0 {
		return usageFail(stderr, "no operand names a Server; write one as [user@]<server>:<path>")
	}

	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	s, err := signIn(ctx)
	if err != nil {
		cancel()
		return fail(stderr, err)
	}
	// One ProxyCommand names one Server, so a copy is to or from one Server.
	var target *phronv1.Server
	for _, r := range remotes {
		srv, err := s.findServer(ctx, r.ref)
		if err != nil {
			cancel()
			return fail(stderr, err)
		}
		if target != nil && target.GetId() != srv.GetId() {
			cancel()
			return usageFail(stderr, "scp copies to or from one Server at a time")
		}
		target = srv
	}
	cancel()
	if err := reachable(target, remotes[0].ref); err != nil {
		return fail(stderr, err)
	}
	for _, r := range remotes {
		operands[r.idx] = scpOperand(r.user, target.GetSshAddress(), r.path)
	}
	exe, err := os.Executable()
	if err != nil {
		return fail(stderr, err)
	}
	return runChild("scp", scpArgv(exe, target.GetId(), opts, operands), stderr)
}

// reachable refuses a Server that ssh or scp cannot reach yet: one that is not
// running, or one with no address.
func reachable(srv *phronv1.Server, ref string) error {
	if err := requireRunning(srv, ref); err != nil {
		return err
	}
	if srv.GetSshAddress() == "" {
		return fmt.Errorf("%s has no address yet", label(srv))
	}
	return nil
}

// splitLogin splits [user@]<server> into the user (empty when there is none)
// and the Server's ref.
func splitLogin(s string) (login, ref string) {
	if user, host, found := strings.Cut(s, "@"); found {
		return user, host
	}
	return "", s
}

// sshArgv is the argument list of the ssh that reaches the Server: the
// ProxyCommand first, then the caller's options, the destination and the
// remote command.
func sshArgv(exe, serverID, login, address string, opts, command []string) []string {
	dest := address
	if login != "" {
		dest = login + "@" + address
	}
	argv := []string{"-o", proxyOption(exe, serverID)}
	argv = append(argv, opts...)
	argv = append(argv, dest)
	return append(argv, command...)
}

// scpArgv is the argument list of the scp that copies to or from the Server:
// the ProxyCommand, the caller's options and the operands, with the Server's
// operands already rewritten.
func scpArgv(exe, serverID string, opts, operands []string) []string {
	argv := []string{"-o", proxyOption(exe, serverID)}
	argv = append(argv, opts...)
	return append(argv, operands...)
}

// scpOperand is an scp operand that names the Server's address: [user@][addr]:path.
// The address is bracketed, as scp reads an IPv6 host.
func scpOperand(user, address, path string) string {
	host := "[" + address + "]"
	if user != "" {
		host = user + "@" + host
	}
	return host + ":" + path
}

// remoteOperand reads an scp operand that names a Server, [user@]<server>:<path>.
// scp's own rule decides it: a colon before any slash names a host, and any
// other operand is a local path.
func remoteOperand(op string) (user, ref, path string, ok bool) {
	colon := strings.IndexByte(op, ':')
	if colon < 0 {
		return "", "", "", false
	}
	if slash := strings.IndexByte(op, '/'); slash >= 0 && slash < colon {
		return "", "", "", false
	}
	host := op[:colon]
	path = op[colon+1:]
	if u, h, found := strings.Cut(host, "@"); found {
		user, host = u, h
	}
	if host == "" {
		return "", "", "", false
	}
	return user, host, path, true
}

// splitArgs sorts the arguments of ssh or scp into their options, each with
// its value, and the rest. An option may come among the rest. With command
// set (ssh), the first operand starts the remote command, and it and every
// argument after it are the rest, as ssh itself reads them. A "--" ends the
// options.
func splitArgs(args []string, valueFlags string, command bool) (opts, rest []string) {
	for i := 0; i < len(args); i++ {
		a := args[i]
		if a == "--" {
			return opts, append(rest, args[i+1:]...)
		}
		if len(a) < 2 || a[0] != '-' {
			if command {
				return opts, append(rest, args[i:]...)
			}
			rest = append(rest, a)
			continue
		}
		opts = append(opts, a)
		if needsValue(a[1:], valueFlags) && i+1 < len(args) {
			i++
			opts = append(opts, args[i])
		}
	}
	return opts, rest
}

// needsValue reports whether the flags of one option argument (the letters
// after its dash) end with an option that takes a value that is the next
// argument. A value written after the letter (-p2222) is in the same argument.
func needsValue(flags, valueFlags string) bool {
	for k := 0; k < len(flags); k++ {
		if strings.IndexByte(valueFlags, flags[k]) >= 0 {
			return k == len(flags)-1
		}
	}
	return false
}

// dropSeparator removes the "--" that separates phron's arguments from the
// ssh or scp arguments, when it comes first.
func dropSeparator(args []string) []string {
	if len(args) > 0 && args[0] == "--" {
		return args[1:]
	}
	return args
}

// proxyOption is the ssh option that runs this binary's ssh-proxy to the
// Server. ssh runs a ProxyCommand through a shell and expands %-tokens in it,
// so the executable's path is quoted for the shell and each % is doubled.
func proxyOption(exe, serverID string) string {
	return proxyCommand(exe, "--server "+serverID)
}

// proxyCommand is the ssh option that runs this binary's ssh-proxy with target.
func proxyCommand(exe, target string) string {
	return "ProxyCommand=" + strings.ReplaceAll(shellQuote(exe)+" ssh-proxy "+target, "%", "%%")
}

// shellQuote quotes one word for the shell that runs a ProxyCommand.
func shellQuote(s string) string {
	if runtime.GOOS == "windows" {
		return `"` + strings.ReplaceAll(s, `"`, `\"`) + `"`
	}
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}

// runChild runs name with argv, connected to this terminal, and returns its
// exit status.
func runChild(name string, argv []string, stderr io.Writer) int {
	cmd := exec.Command(name, argv...)
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	err := cmd.Run()
	if err == nil {
		return 0
	}
	var ee *exec.ExitError
	if errors.As(err, &ee) {
		return ee.ExitCode()
	}
	fmt.Fprintf(stderr, "phron: could not run %s: %v\n", name, err)
	return 1
}

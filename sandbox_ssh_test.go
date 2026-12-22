package main

import (
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"github.com/phron-net/phron-cli/tunnel"
)

const testSandboxID = "0199b0a0-0000-7000-8000-000000000001"

func TestSandboxSSHPinsTheHostKeyAheadOfTheCallersOptions(t *testing.T) {
	argv := sandboxSSHArgv("/bin/phron", testSandboxID, "/tmp/known", "", []string{"-o", "StrictHostKeyChecking=no"}, []string{"ls"})
	strict := slices.Index(argv, "StrictHostKeyChecking=yes")
	callers := slices.Index(argv, "StrictHostKeyChecking=no")
	if strict < 0 || callers < strict {
		t.Fatalf("the pinned check is not first: %q", argv)
	}
	for _, want := range []string{`UserKnownHostsFile="/tmp/known"`, "HostKeyAlias=" + testSandboxID, "User=phron-default"} {
		if !slices.Contains(argv, want) {
			t.Errorf("no %q in %q", want, argv)
		}
	}
	if got := argv[len(argv)-2:]; !slices.Equal(got, []string{testSandboxID, "ls"}) {
		t.Errorf("destination and command = %q", got)
	}
	named := sandboxSSHArgv("/bin/phron", testSandboxID, "/tmp/known", "root", nil, nil)
	if named[len(named)-1] != "root@"+testSandboxID || slices.Contains(named, "User=phron-default") {
		t.Errorf("a named login: %q", named)
	}
}

func TestSandboxSCPGivesTheDefaultLoginOnlyWhenNoneIsNamed(t *testing.T) {
	operands := []string{"a", testSandboxID + ":/tmp/a"}
	if argv := sandboxSCPArgv("/bin/phron", testSandboxID, "/tmp/known", false, nil, operands); !slices.Contains(argv, "User=phron-default") {
		t.Errorf("no default login: %q", argv)
	}
	if argv := sandboxSCPArgv("/bin/phron", testSandboxID, "/tmp/known", true, nil, operands); slices.Contains(argv, "User=phron-default") {
		t.Errorf("the default login overrides a named one: %q", argv)
	}
}

func TestSandboxHostKeyIsOneLineOrARefusal(t *testing.T) {
	status, body := http.StatusOK, "ssh-ed25519 AAAA+/=\n"
	api := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/sandboxes/"+testSandboxID+"/ssh/host-key" || r.Header.Get("Authorization") != "Bearer tok" {
			t.Errorf("asked %s with %q", r.URL.Path, r.Header.Get("Authorization"))
		}
		w.WriteHeader(status)
		_, _ = io.WriteString(w, body)
	}))
	defer api.Close()
	ask := func() (string, error) { return sandboxHostKey(context.Background(), api.URL, "tok", testSandboxID) }

	if key, err := ask(); err != nil || key != "ssh-ed25519 AAAA+/=" {
		t.Fatalf("key = %q, %v", key, err)
	}
	body = "ssh-ed25519 AAAA\n* ssh-ed25519 BBBB\n"
	if _, err := ask(); err == nil {
		t.Error("a second line was accepted")
	}
	status, body = http.StatusConflict, "The Sandbox is not running. Resume it to use SSH."
	_, err := ask()
	if err == nil || !strings.HasSuffix(err.Error(), "Run: phron sandbox resume "+testSandboxID) {
		t.Errorf("a paused Sandbox: %v", err)
	}
	status, body = http.StatusForbidden, `{"code":"permission_denied","message":"No."}`
	if _, err := ask(); err == nil || err.Error() != "No." {
		t.Errorf("a Connect refusal: %v", err)
	}
}

type endedConn struct {
	net.Conn
	err     error
	dropped bool
}

func (c endedConn) Read([]byte) (int, error) { return 0, c.err }
func (c endedConn) Dropped() bool            { return c.dropped }

func TestEveryEndOfASandboxConnectionSaysWhy(t *testing.T) {
	end := func(c endedConn) error {
		_, err := sandboxConn{Conn: c, id: testSandboxID}.Read(make([]byte, 1))
		return err
	}
	var refused *tunnel.CloseError
	err := end(endedConn{err: &tunnel.CloseError{Code: 4409, Reason: "Resume it to use SSH."}})
	if !errors.As(err, &refused) || refused.Code != 4409 || !strings.Contains(refused.Reason, "phron sandbox resume") {
		t.Errorf("a paused Sandbox: %v", err)
	}
	err = end(endedConn{err: io.EOF, dropped: true})
	if !errors.As(err, &refused) || refused.Code != 1006 {
		t.Errorf("a cut connection: %v", err)
	}
	if err := end(endedConn{err: io.EOF}); err != io.EOF {
		t.Errorf("a normal end: %v", err)
	}
}

func TestSandboxSSHAndSCPRefuseWhatNamesNoSandbox(t *testing.T) {
	for _, args := range [][]string{{"ssh"}, {"ssh", "web"}, {"scp", "a", "b"}, {"scp", "a", "web:/tmp"}} {
		if code, _, _ := runSB(args...); code != 2 {
			t.Errorf("%q: exit %d", args, code)
		}
	}
}

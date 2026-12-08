package main

import (
	"reflect"
	"runtime"
	"testing"
)

func TestSplitArgsForSSHStopsAtTheRemoteCommand(t *testing.T) {
	cases := []struct {
		args    []string
		opts    []string
		command []string
	}{
		{[]string{"-v", "uptime", "-x"}, []string{"-v"}, []string{"uptime", "-x"}},
		{[]string{"-L", "8080:localhost:80", "uptime"}, []string{"-L", "8080:localhost:80"}, []string{"uptime"}},
		{[]string{"-p2222", "uptime"}, []string{"-p2222"}, []string{"uptime"}},
		{[]string{"-Cp", "22", "date"}, []string{"-Cp", "22"}, []string{"date"}},
		{[]string{"-o", "StrictHostKeyChecking=no", "--", "-v"}, []string{"-o", "StrictHostKeyChecking=no"}, []string{"-v"}},
		{[]string{"--", "uptime"}, nil, []string{"uptime"}},
		{nil, nil, nil},
	}
	for _, c := range cases {
		opts, command := splitArgs(c.args, sshValueFlags, true)
		if !reflect.DeepEqual(opts, c.opts) || !reflect.DeepEqual(command, c.command) {
			t.Errorf("splitArgs(%q) = %q, %q; want %q, %q", c.args, opts, command, c.opts, c.command)
		}
	}
}

func TestSplitArgsForSCPKeepsOperandsInOrder(t *testing.T) {
	cases := []struct {
		args     []string
		opts     []string
		operands []string
	}{
		{[]string{"-r", "srv:/etc", "./out"}, []string{"-r"}, []string{"srv:/etc", "./out"}},
		{[]string{"./a", "-P", "2222", "srv:/b"}, []string{"-P", "2222"}, []string{"./a", "srv:/b"}},
		{[]string{"-", "srv:/b"}, nil, []string{"-", "srv:/b"}},
	}
	for _, c := range cases {
		opts, operands := splitArgs(c.args, scpValueFlags, false)
		if !reflect.DeepEqual(opts, c.opts) || !reflect.DeepEqual(operands, c.operands) {
			t.Errorf("splitArgs(%q) = %q, %q; want %q, %q", c.args, opts, operands, c.opts, c.operands)
		}
	}
}

func TestNeedsValue(t *testing.T) {
	cases := map[string]bool{
		"v":                         false,
		"Cv":                        false,
		"p":                         true,
		"p2222":                     false,
		"Cp":                        true,
		"oStrictHostKeyChecking=no": false,
		"vo":                        true,
	}
	for flags, want := range cases {
		if got := needsValue(flags, sshValueFlags); got != want {
			t.Errorf("needsValue(%q) = %v, want %v", flags, got, want)
		}
	}
}

func TestRemoteOperandFollowsSCPsRule(t *testing.T) {
	cases := []struct {
		op              string
		user, ref, path string
		ok              bool
	}{
		{"srv:/etc/hosts", "", "srv", "/etc/hosts", true},
		{"root@srv:/x", "root", "srv", "/x", true},
		{"srv:", "", "srv", "", true},
		{"./local:name", "", "", "", false},
		{"/abs/a:b", "", "", "", false},
		{":path", "", "", "", false},
		{"file.txt", "", "", "", false},
	}
	for _, c := range cases {
		user, ref, path, ok := remoteOperand(c.op)
		if user != c.user || ref != c.ref || path != c.path || ok != c.ok {
			t.Errorf("remoteOperand(%q) = %q %q %q %v; want %q %q %q %v",
				c.op, user, ref, path, ok, c.user, c.ref, c.path, c.ok)
		}
	}
}

func TestSCPOperandBracketsTheAddress(t *testing.T) {
	if got := scpOperand("root", "2001:db8::2", "/etc"); got != "root@[2001:db8::2]:/etc" {
		t.Fatalf("got %q", got)
	}
	if got := scpOperand("", "2001:db8::2", "/etc"); got != "[2001:db8::2]:/etc" {
		t.Fatalf("got %q", got)
	}
}

func TestSplitLogin(t *testing.T) {
	if login, ref := splitLogin("root@web"); login != "root" || ref != "web" {
		t.Fatalf("got %q %q", login, ref)
	}
	if login, ref := splitLogin("web"); login != "" || ref != "web" {
		t.Fatalf("got %q %q", login, ref)
	}
}

func TestSSHArgvRunsSSHProxyAndTheAddress(t *testing.T) {
	const id = "0193aaaa-0000-0000-0000-000000000001"
	got := sshArgv("/usr/bin/phron", id, "root", "2001:db8::2", []string{"-v"}, []string{"uptime"})
	want := []string{
		"-o", "ProxyCommand='/usr/bin/phron' ssh-proxy --server " + id,
		"-v",
		"root@2001:db8::2",
		"uptime",
	}
	if runtime.GOOS == "windows" {
		want[1] = `ProxyCommand="/usr/bin/phron" ssh-proxy --server ` + id
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("sshArgv = %q\nwant %q", got, want)
	}
	// No login: the destination is the address alone, and ssh's own default applies.
	got = sshArgv("/usr/bin/phron", id, "", "2001:db8::2", nil, nil)
	if got[len(got)-1] != "2001:db8::2" {
		t.Fatalf("no-login destination: %q", got)
	}
}

func TestSCPArgvRunsSSHProxyThenTheOperands(t *testing.T) {
	const id = "0193aaaa-0000-0000-0000-000000000001"
	got := scpArgv("/usr/bin/phron", id, []string{"-r"}, []string{"root@[2001:db8::2]:/etc", "./out"})
	if got[0] != "-o" || got[2] != "-r" || got[3] != "root@[2001:db8::2]:/etc" || got[4] != "./out" || len(got) != 5 {
		t.Fatalf("scpArgv = %q", got)
	}
}

func TestProxyOptionQuotesAndEscapes(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the quoting is for a POSIX shell")
	}
	// A space in the path is one word for the shell; a % is doubled for ssh's own expansion.
	got := proxyOption("/opt/my dir/50%/phron", "ID")
	want := "ProxyCommand='/opt/my dir/50%%/phron' ssh-proxy --server ID"
	if got != want {
		t.Fatalf("proxyOption = %q, want %q", got, want)
	}
	if got := shellQuote("it's"); got != `'it'\''s'` {
		t.Fatalf("shellQuote = %q", got)
	}
}

func TestDropSeparator(t *testing.T) {
	if got := dropSeparator([]string{"--", "-v", "uptime"}); !reflect.DeepEqual(got, []string{"-v", "uptime"}) {
		t.Fatalf("got %q", got)
	}
	if got := dropSeparator([]string{"root@web", "--"}); !reflect.DeepEqual(got, []string{"root@web", "--"}) {
		t.Fatalf("got %q", got)
	}
}

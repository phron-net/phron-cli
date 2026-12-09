package main

import (
	"errors"
	"io"
	"net"
	"os"
	"path/filepath"
	"runtime"
	"testing"
)

// The listener binds the loopback address only, on the port asked for.
func TestListenLoopbackBindsOnlyTheLoopback(t *testing.T) {
	ln, err := listenLoopback(0)
	if err != nil {
		t.Fatal(err)
	}
	addr := ln.Addr().(*net.TCPAddr)
	ln.Close()
	if !addr.IP.IsLoopback() || addr.Port == 0 {
		t.Fatalf("listening on %v; want a free loopback port", addr)
	}

	ln, err = listenLoopback(addr.Port)
	if err != nil {
		t.Fatalf("the port just freed: %v", err)
	}
	defer ln.Close()
	if got := ln.Addr().(*net.TCPAddr).Port; got != addr.Port {
		t.Fatalf("listening on port %d, want %d", got, addr.Port)
	}
}

// Each local connection is carried to a screen session, both ways, and the
// listener's close ends serveScreen without an error.
func TestServeScreenRelaysBothWays(t *testing.T) {
	ln, err := listenLoopback(0)
	if err != nil {
		t.Fatal(err)
	}
	open := func() (net.Conn, error) {
		client, server := net.Pipe()
		// The session echoes what it is sent, as a screen answers a request.
		go func() {
			_, _ = io.Copy(server, server)
			_ = server.Close()
		}()
		return client, nil
	}
	done := make(chan error, 1)
	go func() { done <- serveScreen(ln, open, io.Discard) }()

	conn, err := net.Dial("tcp", ln.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	const hello = "RFB 003.008\n"
	if _, err := conn.Write([]byte(hello)); err != nil {
		t.Fatal(err)
	}
	got := make([]byte, len(hello))
	if _, err := io.ReadFull(conn, got); err != nil || string(got) != hello {
		t.Fatalf("echo %q, %v", got, err)
	}
	conn.Close()
	ln.Close()
	if err := <-done; err != nil {
		t.Fatalf("serveScreen: %v", err)
	}
}

// writeExecutable puts a stub program named name in dir.
func writeExecutable(t *testing.T, dir, name string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, name), []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
}

// The viewer is found on the PATH: remote-viewer first, then vncviewer, with
// the address each one takes.
func TestVNCViewerIsFoundOnThePath(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the stub viewer is a shell script")
	}
	dir := t.TempDir()
	t.Setenv("PATH", dir)
	if _, _, err := vncViewer(5901); err == nil {
		t.Fatal("no viewer on the PATH must be an error")
	}

	writeExecutable(t, dir, "vncviewer")
	path, args, err := vncViewer(5901)
	if err != nil {
		t.Fatal(err)
	}
	if path != filepath.Join(dir, "vncviewer") || len(args) != 1 || args[0] != "127.0.0.1::5901" {
		t.Fatalf("vncviewer: %q %q", path, args)
	}

	writeExecutable(t, dir, "remote-viewer")
	path, args, err = vncViewer(5901)
	if err != nil {
		t.Fatal(err)
	}
	if path != filepath.Join(dir, "remote-viewer") || len(args) != 1 || args[0] != "vnc://127.0.0.1:5901" {
		t.Fatalf("remote-viewer: %q %q", path, args)
	}
}

// A refused first session is an error before anything else happens: the handoff never opens and nothing is handed out.
func TestFirstScreenRefusalIsAnErrorBeforeAnyConnection(t *testing.T) {
	calls := 0
	refused := errors.New("your role does not allow this")
	_, _, err := firstScreen(func() (net.Conn, error) {
		calls++
		return nil, refused
	})
	if !errors.Is(err, refused) {
		t.Fatalf("firstScreen: %v, want the refusal", err)
	}
	if calls != 1 {
		t.Fatalf("open called %d times, want 1", calls)
	}
}

// The first local connection takes the session opened before printing; a later one opens its own.
func TestFirstScreenHandsTheFirstSessionToTheFirstConnection(t *testing.T) {
	calls := 0
	open := func() (net.Conn, error) {
		calls++
		client, _ := net.Pipe()
		return client, nil
	}
	handoff, release, err := firstScreen(open)
	if err != nil {
		t.Fatal(err)
	}
	defer release()
	if calls != 1 {
		t.Fatalf("open called %d times before the first connection, want 1", calls)
	}
	if _, err := handoff(); err != nil {
		t.Fatal(err)
	}
	if calls != 1 {
		t.Fatalf("the first connection opened a session again (%d calls)", calls)
	}
	if _, err := handoff(); err != nil {
		t.Fatal(err)
	}
	if calls != 2 {
		t.Fatalf("a later connection made %d calls in all, want 2", calls)
	}
}

// Releasing a session that no connection took closes it.
func TestFirstScreenReleaseClosesAnUnusedSession(t *testing.T) {
	client, server := net.Pipe()
	_, release, err := firstScreen(func() (net.Conn, error) { return client, nil })
	if err != nil {
		t.Fatal(err)
	}
	release()
	if _, err := server.Write([]byte("x")); err == nil {
		t.Fatal("the unused session is still open after release")
	}
}

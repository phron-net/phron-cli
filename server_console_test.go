package main

import (
	"bytes"
	"errors"
	"io"
	"strings"
	"sync"
	"testing"

	"github.com/phron-net/phron-cli/tunnel"
)

// syncBuffer is a bytes.Buffer that a relay writes while a test reads it.
type syncBuffer struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (s *syncBuffer) Write(p []byte) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.Write(p)
}

func (s *syncBuffer) String() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.String()
}

// fakeSession stands in for the tunnel: r is what the server sends, and what
// the client sends is recorded in sent.
type fakeSession struct {
	r    io.Reader
	sent syncBuffer
}

func (f *fakeSession) Read(p []byte) (int, error)  { return f.r.Read(p) }
func (f *fakeSession) Write(p []byte) (int, error) { return f.sent.Write(p) }
func (f *fakeSession) Close() error                { return nil }

// errReader fails every read with err.
type errReader struct{ err error }

func (e errReader) Read([]byte) (int, error) { return 0, e.err }

func TestConsoleLeavesOnCtrlBracket(t *testing.T) {
	serverSide, serverW := io.Pipe()
	t.Cleanup(func() { serverW.Close() })
	sess := &fakeSession{r: serverSide}
	keysR, keysW := io.Pipe()
	go func() {
		// The bytes after Ctrl+] are never sent.
		_, _ = keysW.Write([]byte("ls\r\x1dtail"))
	}()
	var out syncBuffer
	left, err := relayConsole(sess, keysR, &out)
	if err != nil || !left {
		t.Fatalf("left=%v err=%v; want left by the key", left, err)
	}
	if got := sess.sent.String(); got != "ls\r" {
		t.Fatalf("sent %q, want only what came before the key", got)
	}
}

func TestConsoleCarriesTheServersBytesUntilItEnds(t *testing.T) {
	serverSide, serverW := io.Pipe()
	sess := &fakeSession{r: serverSide}
	keysR, _ := io.Pipe()
	go func() {
		_, _ = serverW.Write([]byte("login: "))
		_ = serverW.Close()
	}()
	var out syncBuffer
	left, err := relayConsole(sess, keysR, &out)
	if left || err != nil {
		t.Fatalf("left=%v err=%v; want a normal end", left, err)
	}
	if got := out.String(); got != "login: " {
		t.Fatalf("out %q", got)
	}
}

func TestConsoleReportsTheAPIsCloseReason(t *testing.T) {
	sess := &fakeSession{r: errReader{&tunnel.CloseError{Code: 4409, Reason: "The Server is not running."}}}
	keysR, _ := io.Pipe()
	var out syncBuffer
	left, err := relayConsole(sess, keysR, &out)
	if left {
		t.Fatal("the key was not typed")
	}
	var ce *tunnel.CloseError
	if !errors.As(err, &ce) || ce.Code != 4409 {
		t.Fatalf("err %v; want the close reason", err)
	}
	if got := sessionError(err).Error(); got != "The Server is not running. (code 4409)" {
		t.Fatalf("sessionError = %q", got)
	}
}

func TestConsoleEndsWhenTheTerminalEnds(t *testing.T) {
	serverSide, _ := io.Pipe()
	sess := &fakeSession{r: serverSide}
	keysR, keysW := io.Pipe()
	go func() {
		_, _ = keysW.Write([]byte("abc"))
		_ = keysW.Close()
	}()
	var out syncBuffer
	left, err := relayConsole(sess, keysR, &out)
	if left || err != nil {
		t.Fatalf("left=%v err=%v; want the relay to stop quietly", left, err)
	}
	if got := sess.sent.String(); got != "abc" {
		t.Fatalf("sent %q", got)
	}
}

func TestConsoleEndExitStatus(t *testing.T) {
	var stderr bytes.Buffer
	if code := consoleEnd(true, nil, &stderr); code != 0 || !strings.Contains(stderr.String(), "left the console") {
		t.Fatalf("left: code %d, stderr %q", code, stderr.String())
	}
	stderr.Reset()
	if code := consoleEnd(false, nil, &stderr); code != 0 || stderr.Len() != 0 {
		t.Fatalf("normal end: code %d, stderr %q", code, stderr.String())
	}
	stderr.Reset()
	ce := &tunnel.CloseError{Code: 4423, Reason: "The Server is locked."}
	if code := consoleEnd(false, ce, &stderr); code != 1 || stderr.String() != "phron: The Server is locked. (code 4423)\n" {
		t.Fatalf("close reason: code %d, stderr %q", code, stderr.String())
	}
}

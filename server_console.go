package main

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"sync"
	"syscall"
	"time"

	"golang.org/x/term"

	"github.com/phron-net/phron-cli/tunnel"
)

// consoleLeaveKey is Ctrl+], the byte that leaves the console (as in telnet).
// In raw mode the terminal sends it as a byte, so the console never sees it.
const consoleLeaveKey = 0x1d

// runConsole is `phron server console`: the Server's serial console on this
// terminal until Ctrl+] or until the API ends the session.
func runConsole(args []string, in *os.File, stdout, stderr io.Writer) int {
	fs := newFlagSet("server console", "phron server console <server>", stderr)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if !term.IsTerminal(int(in.Fd())) {
		return usageFail(stderr, "server console needs a terminal on standard input")
	}

	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	s, err := signIn(ctx)
	if err != nil {
		cancel()
		return fail(stderr, err)
	}
	srv, err := s.findServer(ctx, operands[0])
	cancel()
	if err != nil {
		return fail(stderr, err)
	}
	if err := requireRunning(srv, operands[0]); err != nil {
		return fail(stderr, err)
	}

	ctx, cancel = context.WithTimeout(context.Background(), time.Minute)
	conn, err := tunnel.Open(ctx, s.cfg.Endpoint, "/servers/"+srv.GetId()+"/console", nil, s.token, "the serial console")
	cancel()
	if err != nil {
		return fail(stderr, err)
	}

	restore, err := rawTerminal(in)
	if err != nil {
		conn.Close()
		return fail(stderr, fmt.Errorf("could not put the terminal in raw mode: %w", err))
	}
	left, relayErr := relayConsole(conn, in, stdout)
	restore()
	return consoleEnd(left, relayErr, stderr)
}

// consoleEnd reports how the console session ended and returns the exit status.
func consoleEnd(left bool, err error, stderr io.Writer) int {
	if left {
		fmt.Fprintln(stderr, "phron: left the console")
		return 0
	}
	if err != nil {
		return fail(stderr, sessionError(err))
	}
	return 0
}

// sessionError is the reason a session ended with an error: the API's close
// reason when it gave one, as ssh-proxy words it.
func sessionError(err error) error {
	var ce *tunnel.CloseError
	if errors.As(err, &ce) {
		return fmt.Errorf("%s (code %d)", ce.Reason, ce.Code)
	}
	return fmt.Errorf("the session broke: %w", err)
}

// relayConsole carries the console: the bytes read from in go to conn, and the
// bytes of conn go to out, until the leave key is typed or either side ends.
// It reports whether the key was typed; otherwise err is why conn ended (nil
// for a normal end).
func relayConsole(conn io.ReadWriteCloser, in io.Reader, out io.Writer) (left bool, err error) {
	remote := make(chan error, 1)
	go func() {
		_, err := io.Copy(out, conn)
		remote <- err
	}()

	// typed is true when the leave key was typed, false when input ended or
	// could not be sent.
	typed := make(chan bool, 1)
	go func() {
		buf := make([]byte, 1024)
		for {
			n, rerr := in.Read(buf)
			chunk := buf[:n]
			if i := bytes.IndexByte(chunk, consoleLeaveKey); i >= 0 {
				if i > 0 {
					_, _ = conn.Write(chunk[:i])
				}
				typed <- true
				return
			}
			if n > 0 {
				if _, werr := conn.Write(chunk); werr != nil {
					typed <- false
					return
				}
			}
			if rerr != nil {
				typed <- false
				return
			}
		}
	}()

	select {
	case err := <-remote:
		_ = conn.Close()
		return false, err
	case key := <-typed:
		_ = conn.Close()
		return key, nil
	}
}

// rawTerminal puts the terminal behind in into raw mode and returns the function
// that restores it. A signal that would end the process restores it first, so
// an interrupted session does not leave the terminal raw.
func rawTerminal(in *os.File) (restore func(), err error) {
	fd := int(in.Fd())
	old, err := term.MakeRaw(fd)
	if err != nil {
		return nil, err
	}
	var once sync.Once
	restore = func() { once.Do(func() { _ = term.Restore(fd, old) }) }
	sigs := make(chan os.Signal, 1)
	signal.Notify(sigs, os.Interrupt, syscall.SIGTERM, syscall.SIGHUP)
	go func() {
		<-sigs
		restore()
		os.Exit(1)
	}()
	return restore, nil
}

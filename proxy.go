package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"os"
	"regexp"
	"sync"
	"time"

	"github.com/phron-net/phron-cli/tunnel"
)

var serverIDPattern = regexp.MustCompile(`^[0-9a-fA-F-]{36}$`)

// runSSHProxy is the ssh-proxy command; it returns the process exit code.
func runSSHProxy(args []string, stdin io.Reader, stdout, stderr io.Writer) int {
	fs := flag.NewFlagSet("ssh-proxy", flag.ContinueOnError)
	fs.SetOutput(stderr)
	server := fs.String("server", "", "the Server's id")
	port := fs.Int("port", 22, "the Server's port (the tunnel allows 22)")
	sandbox := fs.String("sandbox", "", "the Sandbox's id, instead of --server")
	if err := fs.Parse(args); err != nil {
		return 2
	}
	target := *server
	if *sandbox != "" {
		if *server != "" {
			fmt.Fprintln(stderr, "phron: name one of --server and --sandbox")
			return 2
		}
		target = *sandbox
	}
	if !serverIDPattern.MatchString(target) {
		fmt.Fprintln(stderr, "phron: --server or --sandbox must be an id (a UUID)")
		return 2
	}
	cfg, err := tunnel.ConfigFromEnv()
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return 2
	}
	tunnel.UserAgent = "phron-cli/" + version
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	token, err := tunnel.FetchToken(ctx, cfg)
	if err != nil {
		cancel()
		fmt.Fprintln(stderr, "phron:", err)
		return 1
	}
	var conn net.Conn
	if *sandbox != "" {
		conn, err = tunnel.Open(ctx, cfg.Endpoint, "/sandboxes/"+*sandbox+"/ssh", nil, token.AccessToken, "SSH to a Sandbox")
		if err == nil {
			conn = sandboxConn{Conn: conn, id: *sandbox}
		}
	} else {
		conn, err = tunnel.Dial(ctx, cfg.Endpoint, *server, *port, token.AccessToken)
	}
	cancel()
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return 1
	}
	defer conn.Close()
	return relay(conn, stdin, stdout, stderr)
}

// relay copies stdin to the tunnel and the tunnel to stdout until either ends.
// The exit code is 0 for a normal end and 1 when the tunnel closed with a
// refusal or an error (the reason goes to stderr).
func relay(conn io.ReadWriteCloser, stdin io.Reader, stdout, stderr io.Writer) int {
	var once sync.Once
	stop := make(chan struct{})
	finish := func() { once.Do(func() { close(stop) }) }

	// stdin to the tunnel. When stdin ends, SSH is done: close and wait a
	// moment for the server's answering close.
	go func() {
		_, _ = io.Copy(conn, stdin)
		select {
		case <-time.After(2 * time.Second):
		case <-stop:
		}
		finish()
	}()

	code := 0
	done := make(chan struct{})
	go func() {
		defer close(done)
		_, err := io.Copy(stdout, conn)
		var ce *tunnel.CloseError
		switch {
		case err == nil, errors.Is(err, os.ErrClosed):
		case errors.As(err, &ce):
			fmt.Fprintf(stderr, "phron: %s (code %d)\n", ce.Reason, ce.Code)
			code = 1
		default:
			fmt.Fprintln(stderr, "phron: the tunnel broke:", err)
			code = 1
		}
	}()

	select {
	case <-done:
	case <-stop:
	}
	finish()
	return code
}

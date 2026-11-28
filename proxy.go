package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"sync"
	"sync/atomic"
	"time"
)

// pingEvery keeps a quiet tunnel alive through a proxy that drops an idle
// WebSocket (100 seconds at the edge in front of the API).
const pingEvery = 25 * time.Second

var serverIDPattern = regexp.MustCompile(`^[0-9a-fA-F-]{36}$`)

// runSSHProxy is the ssh-proxy command; it returns the process exit code.
func runSSHProxy(args []string, stdin io.Reader, stdout, stderr io.Writer) int {
	fs := flag.NewFlagSet("ssh-proxy", flag.ContinueOnError)
	fs.SetOutput(stderr)
	server := fs.String("server", "", "the Server's id")
	port := fs.Int("port", 22, "the Server's port (the tunnel allows 22)")
	if err := fs.Parse(args); err != nil {
		return 2
	}
	if !serverIDPattern.MatchString(*server) {
		fmt.Fprintln(stderr, "phron: --server must be the Server's id (a UUID)")
		return 2
	}
	cfg, err := configFromEnv()
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return 2
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	token, err := fetchToken(ctx, cfg)
	cancel()
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return 1
	}
	conn, br, err := openTunnel(cfg.endpoint, *server, *port, token)
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return 1
	}
	defer conn.Close()
	return relay(conn, br, stdin, stdout, stderr)
}

// openTunnel dials the API, upgrades to a WebSocket and returns the connection
// with its buffered reader (which may already hold the first frames).
func openTunnel(endpoint, serverID string, port int, token string) (net.Conn, *bufio.Reader, error) {
	u, err := url.Parse(endpoint)
	if err != nil || u.Host == "" {
		return nil, nil, fmt.Errorf("PHRON_ENDPOINT %q is not a URL", endpoint)
	}
	host := u.Host
	var conn net.Conn
	dialer := &net.Dialer{Timeout: 30 * time.Second}
	switch u.Scheme {
	case "https":
		if u.Port() == "" {
			host = net.JoinHostPort(u.Hostname(), "443")
		}
		conn, err = tls.DialWithDialer(dialer, "tcp", host, &tls.Config{ServerName: u.Hostname(), MinVersion: tls.VersionTLS12})
	case "http":
		if u.Port() == "" {
			host = net.JoinHostPort(u.Hostname(), "80")
		}
		conn, err = dialer.Dial("tcp", host)
	default:
		return nil, nil, fmt.Errorf("PHRON_ENDPOINT %q must start with https://", endpoint)
	}
	if err != nil {
		return nil, nil, fmt.Errorf("could not reach the API: %w", err)
	}
	key, err := newClientKey()
	if err != nil {
		conn.Close()
		return nil, nil, err
	}
	req := &http.Request{
		Method: http.MethodGet,
		URL:    &url.URL{Path: "/servers/" + serverID + "/tunnel", RawQuery: "port=" + strconv.Itoa(port)},
		Host:   u.Host,
		Header: http.Header{
			"Upgrade":               {"websocket"},
			"Connection":            {"Upgrade"},
			"Sec-Websocket-Key":     {key},
			"Sec-Websocket-Version": {"13"},
			"Authorization":         {"Bearer " + token},
			"User-Agent":            {"phron-cli/" + version},
		},
	}
	_ = conn.SetDeadline(time.Now().Add(60 * time.Second))
	if err := req.Write(conn); err != nil {
		conn.Close()
		return nil, nil, fmt.Errorf("could not send the request: %w", err)
	}
	br := bufio.NewReader(conn)
	resp, err := http.ReadResponse(br, req)
	if err != nil {
		conn.Close()
		return nil, nil, fmt.Errorf("the API did not answer: %w", err)
	}
	if resp.StatusCode != http.StatusSwitchingProtocols {
		defer conn.Close()
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<12))
		return nil, nil, refusal(resp.StatusCode, string(body))
	}
	if resp.Header.Get("Sec-Websocket-Accept") != acceptKey(key) {
		conn.Close()
		return nil, nil, errors.New("the API's WebSocket answer was not valid")
	}
	_ = conn.SetDeadline(time.Time{})
	return conn, br, nil
}

// refusal words an HTTP answer to the handshake.
func refusal(status int, body string) error {
	switch status {
	case http.StatusUnauthorized:
		return errors.New("the API refused the sign-in (401); check the client ID, secret and project id")
	case http.StatusForbidden:
		return errors.New("the API refused this API client (403); its Role may not open a tunnel to a Server, or the token carries no Organization")
	case http.StatusTooManyRequests:
		return errors.New("too many tunnels are open (429); close one and try again")
	case http.StatusNotFound:
		return errors.New("the API has no tunnel at this address (404)")
	}
	if len(body) > 200 {
		body = body[:200]
	}
	return fmt.Errorf("the API refused the tunnel (%d): %s", status, body)
}

// relay copies stdin to the tunnel and the tunnel to stdout until either ends.
// The exit code is 0 for a normal end and 1 when the tunnel closed with a
// refusal or an error (the reason goes to stderr).
func relay(conn net.Conn, br *bufio.Reader, stdin io.Reader, stdout, stderr io.Writer) int {
	fw := &frameWriter{w: conn}
	var once sync.Once
	stop := make(chan struct{})
	finish := func() { once.Do(func() { close(stop) }) }

	// stdin to the tunnel. When stdin ends, SSH is done: say so and wait a
	// moment for the server's answering close.
	go func() {
		buf := make([]byte, 16*1024)
		for {
			n, err := stdin.Read(buf)
			if n > 0 {
				if werr := fw.write(opBinary, buf[:n]); werr != nil {
					finish()
					return
				}
			}
			if err != nil {
				_ = fw.write(opClose, closePayload(1000, ""))
				select {
				case <-time.After(2 * time.Second):
				case <-stop:
				}
				finish()
				return
			}
		}
	}()

	// A ping now and then, so a quiet session is never idle at the edge.
	go func() {
		t := time.NewTicker(pingEvery)
		defer t.Stop()
		for {
			select {
			case <-t.C:
				if err := fw.write(opPing, nil); err != nil {
					finish()
					return
				}
			case <-stop:
				return
			}
		}
	}()

	var code atomic.Int32
	done := make(chan struct{})
	go func() {
		defer close(done)
		for {
			f, err := readFrame(br)
			if err != nil {
				if !errors.Is(err, io.EOF) && !errors.Is(err, net.ErrClosed) {
					fmt.Fprintln(stderr, "phron: the tunnel broke:", err)
					code.Store(1)
				}
				return
			}
			switch f.opcode {
			case opText, opBinary, opContinuation:
				if _, werr := stdout.Write(f.payload); werr != nil {
					return
				}
			case opPing:
				_ = fw.write(opPong, f.payload)
			case opClose:
				status, reason := parseClose(f.payload)
				_ = fw.write(opClose, f.payload[:min(len(f.payload), 2)])
				if status != 1000 && status != 1005 {
					fmt.Fprintf(stderr, "phron: %s (code %d)\n", reason, status)
					code.Store(1)
				}
				return
			}
		}
	}()

	select {
	case <-done:
	case <-stop:
	}
	finish()
	return int(code.Load())
}

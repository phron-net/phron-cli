package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"os/exec"
	"strconv"
	"sync"
	"time"
)

// runVNC is `phron server vnc`: the Server's screen relayed to a listener on
// the loopback address, with a VNC viewer launched on it unless --proxy-only.
// It returns the exit status.
func runVNC(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("server vnc", "phron server vnc <server> [--proxy-only] [--port N]", stderr)
	proxyOnly := fs.Bool("proxy-only", false, "listen and print the address for a VNC viewer of your choice, instead of launching one")
	port := fs.Int("port", 0, "the loopback port to listen on (0 picks a free one)")
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if *port < 0 || *port > 65535 {
		return usageFail(stderr, "--port must be between 0 and 65535")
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

	path := "/servers/" + srv.GetId() + "/vnc"
	// The first session opens before anything is printed or launched: a refusal (a Viewer client, say) is an error
	// here, not an address that a viewer then fails to reach.
	open, release, err := firstScreen(func() (net.Conn, error) {
		ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		defer cancel()
		return openSession(ctx, s.cfg, path, "the screen")
	})
	if err != nil {
		return fail(stderr, err)
	}
	defer release()

	ln, err := listenLoopback(*port)
	if err != nil {
		return fail(stderr, err)
	}
	addr := ln.Addr().(*net.TCPAddr)

	if *proxyOnly {
		fmt.Fprintln(stdout, addr.String())
		fmt.Fprintf(stderr, "phron: relaying the screen of %s; connect a VNC viewer to %s. Ctrl+C stops it.\n", label(srv), addr)
		if err := serveScreen(ln, open, stderr); err != nil {
			return fail(stderr, err)
		}
		return 0
	}

	viewer, viewerArgs, err := vncViewer(addr.Port)
	if err != nil {
		ln.Close()
		return fail(stderr, err)
	}
	cmd := exec.Command(viewer, viewerArgs...)
	cmd.Stderr = stderr
	cmd.Stdout = stderr
	if err := cmd.Start(); err != nil {
		ln.Close()
		return fail(stderr, fmt.Errorf("could not start %s: %w", viewer, err))
	}
	fmt.Fprintf(stderr, "phron: relaying the screen of %s to %s, with %s\n", label(srv), addr, viewer)

	// The viewer's exit ends the relay.
	exited := make(chan error, 1)
	go func() {
		err := cmd.Wait()
		ln.Close()
		exited <- err
	}()
	if err := serveScreen(ln, open, stderr); err != nil {
		_ = cmd.Process.Kill()
		<-exited
		return fail(stderr, err)
	}
	var ee *exec.ExitError
	if err := <-exited; errors.As(err, &ee) {
		return ee.ExitCode()
	}
	return 0
}

// firstScreen opens the first screen session that open makes. The session is handed to the first local connection
// that serveScreen accepts (open is called again for each later one). release closes it if no connection took it.
func firstScreen(open func() (net.Conn, error)) (func() (net.Conn, error), func(), error) {
	first, err := open()
	if err != nil {
		return nil, nil, err
	}
	var mu sync.Mutex
	pending := first
	handoff := func() (net.Conn, error) {
		mu.Lock()
		c := pending
		pending = nil
		mu.Unlock()
		if c != nil {
			return c, nil
		}
		return open()
	}
	release := func() {
		mu.Lock()
		defer mu.Unlock()
		if pending != nil {
			_ = pending.Close()
			pending = nil
		}
	}
	return handoff, release, nil
}

// listenLoopback listens on the loopback address only, on port (0 picks a free one).
func listenLoopback(port int) (net.Listener, error) {
	return net.Listen("tcp", net.JoinHostPort("127.0.0.1", strconv.Itoa(port)))
}

// vncViewer finds a VNC viewer on the PATH and the arguments that point it at
// the loopback port: remote-viewer takes a vnc:// URL, and vncviewer (TigerVNC,
// RealVNC) takes host::port for an absolute port.
func vncViewer(port int) (string, []string, error) {
	viewers := []struct {
		name string
		args []string
	}{
		{"remote-viewer", []string{"vnc://127.0.0.1:" + strconv.Itoa(port)}},
		{"vncviewer", []string{"127.0.0.1::" + strconv.Itoa(port)}},
	}
	for _, v := range viewers {
		if path, err := exec.LookPath(v.name); err == nil {
			return path, v.args, nil
		}
	}
	return "", nil, errors.New("no VNC viewer is on the PATH (remote-viewer or vncviewer); install one, or use --proxy-only and connect your viewer to the address it prints")
}

// serveScreen accepts connections on ln and relays each to a screen session
// that open makes. It returns nil when ln is closed.
func serveScreen(ln net.Listener, open func() (net.Conn, error), stderr io.Writer) error {
	for {
		c, err := ln.Accept()
		if err != nil {
			if errors.Is(err, net.ErrClosed) {
				return nil
			}
			return err
		}
		go relayScreen(c, open, stderr)
	}
}

// relayScreen carries one local connection to one screen session until either
// side ends, then closes both. A session that ends with a reason is reported.
func relayScreen(local net.Conn, open func() (net.Conn, error), stderr io.Writer) {
	defer local.Close()
	remote, err := open()
	if err != nil {
		fmt.Fprintln(stderr, "phron:", err)
		return
	}
	defer remote.Close()

	viewerDone := make(chan struct{})
	go func() {
		_, _ = io.Copy(remote, local)
		close(viewerDone)
	}()
	serverDone := make(chan error, 1)
	go func() {
		_, err := io.Copy(local, remote)
		serverDone <- err
	}()
	select {
	case err := <-serverDone:
		if err != nil {
			fmt.Fprintln(stderr, "phron:", sessionError(err))
		}
	case <-viewerDone:
	}
}

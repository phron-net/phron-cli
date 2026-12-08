package main

import (
	"context"
	"fmt"
	"io"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

// runPower is `phron server start|stop|restart`; it returns the exit code.
func runPower(verb string, args []string, stdout, stderr io.Writer) int {
	usage := "phron server " + verb + " <server> [--output text|json]"
	if verb != "start" {
		usage = "phron server " + verb + " <server> [--force] [--output text|json]"
	}
	fs := newFlagSet("server "+verb, usage, stderr)
	force := new(bool)
	if verb != "start" {
		force = fs.Bool("force", false, "power off at once instead of asking the guest to shut down; "+
			"for restart, a hard reboot (power off, then start)")
	}
	output := fs.String("output", "text", "text, or json for the Server as the API describes it")
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if *output != "text" && *output != "json" {
		return usageFail(stderr, fmt.Sprintf("--output must be text or json, not %q", *output))
	}

	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	srv, err := s.findServer(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	done, err := powerServer(ctx, s.servers, verb, srv, *force)
	if err != nil {
		return fail(stderr, err)
	}
	if *output == "json" {
		b, err := protojson.MarshalOptions{Multiline: true, Indent: "  "}.Marshal(done)
		if err != nil {
			return fail(stderr, err)
		}
		fmt.Fprintln(stdout, string(b))
		return 0
	}
	status := stateWord(done.GetState())
	if p := done.GetPower(); p != phronv1.ServerPower_SERVER_POWER_UNSPECIFIED {
		status += ", power " + powerWord(p)
	}
	fmt.Fprintf(stdout, "%s: %s\n", label(done), status)
	return 0
}

// powerServer makes the calls of one power command, in order, and returns the
// Server they leave:
//
//	start            StartServer
//	stop             StopServer; with force, the power is cut at once
//	restart          RebootServer, a soft reboot: the guest restarts
//	restart --force  StopServer with force, then StartServer. The API has no
//	                 hard reboot call, so this is two calls. A Server that is not
//	                 running is refused first: the stop would do nothing and the
//	                 start would turn it on.
func powerServer(ctx context.Context, svc phronv1connect.ServerServiceClient, verb string, srv *phronv1.Server, force bool) (*phronv1.Server, error) {
	id := srv.GetId()
	switch {
	case verb == "start":
		res, err := svc.StartServer(ctx, connect.NewRequest(&phronv1.StartServerRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		return res.Msg.GetServer(), nil
	case verb == "stop":
		res, err := svc.StopServer(ctx, connect.NewRequest(&phronv1.StopServerRequest{ServerId: id, Force: force}))
		if err != nil {
			return nil, apiError(err)
		}
		return res.Msg.GetServer(), nil
	case verb == "restart" && !force:
		res, err := svc.RebootServer(ctx, connect.NewRequest(&phronv1.RebootServerRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		return res.Msg.GetServer(), nil
	}
	if srv.GetState() != phronv1.ServerState_SERVER_STATE_RUNNING {
		return nil, fmt.Errorf("%s is %s: a hard restart needs a running Server", label(srv), stateWord(srv.GetState()))
	}
	if _, err := svc.StopServer(ctx, connect.NewRequest(&phronv1.StopServerRequest{ServerId: id, Force: true})); err != nil {
		return nil, apiError(err)
	}
	res, err := svc.StartServer(ctx, connect.NewRequest(&phronv1.StartServerRequest{ServerId: id}))
	if err != nil {
		return nil, fmt.Errorf("%s was powered off and is not running: starting it again failed: %w", label(srv), apiError(err))
	}
	return res.Msg.GetServer(), nil
}

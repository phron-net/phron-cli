package main

import (
	"context"
	"encoding/json"
	"fmt"
	"io"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

const reverseDNSUsage = "phron server reverse-dns <server> [<name> | --remove] [--output text|json]"

// reverseDNSResult is what `phron server reverse-dns` prints: the name Server.ipv6_reverse_dns states, empty for none.
type reverseDNSResult struct {
	Server     string `json:"server_id"`
	ReverseDNS string `json:"ipv6_reverse_dns"`
}

// runReverseDNS is `phron server reverse-dns <server> [<name> | --remove]`; it returns the exit code.
func runReverseDNS(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("server reverse-dns", reverseDNSUsage, stderr)
	remove := fs.Bool("remove", false, "remove the name: the IPv6 address then has no PTR record")
	output := fs.String("output", "text", "text, or json for a script")
	operands, err := collectOperands(fs, args)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if len(operands) < 1 || len(operands) > 2 {
		return usageFail(stderr, "usage: "+reverseDNSUsage)
	}
	if *remove && len(operands) == 2 {
		return usageFail(stderr, "--remove takes no name; usage: "+reverseDNSUsage)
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
	var name *string
	switch {
	case *remove:
		empty := ""
		name = &empty
	case len(operands) == 2:
		name = &operands[1]
	}
	res, err := reverseDNSCall(ctx, s.servers, srv, name)
	if err != nil {
		return fail(stderr, err)
	}
	if *output == "json" {
		b, err := json.MarshalIndent(res, "", "  ")
		if err != nil {
			return fail(stderr, err)
		}
		fmt.Fprintln(stdout, string(b))
		return 0
	}
	if res.ReverseDNS == "" {
		fmt.Fprintf(stdout, "%s: no IPv6 reverse DNS name (the address has no PTR record)\n", label(srv))
		return 0
	}
	fmt.Fprintf(stdout, "%s: IPv6 reverse DNS name %s\n", label(srv), res.ReverseDNS)
	if name != nil {
		fmt.Fprintln(stdout, "(a new name can take a few minutes to show everywhere, since resolvers cache answers)")
	}
	return 0
}

// reverseDNSCall makes the one API call of the command: SetServerIpv6ReverseDns when name is set ("" removes the name),
// GetServer to show the name when it is nil.
func reverseDNSCall(ctx context.Context, svc phronv1connect.ServerServiceClient, srv *phronv1.Server, name *string) (*reverseDNSResult, error) {
	var out *phronv1.Server
	if name == nil {
		res, err := svc.GetServer(ctx, connect.NewRequest(&phronv1.GetServerRequest{ServerId: srv.GetId()}))
		if err != nil {
			return nil, apiError(err)
		}
		out = res.Msg.GetServer()
	} else {
		res, err := svc.SetServerIpv6ReverseDns(ctx, connect.NewRequest(&phronv1.SetServerIpv6ReverseDnsRequest{ServerId: srv.GetId(), ReverseDns: *name}))
		if err != nil {
			return nil, apiError(err)
		}
		out = res.Msg.GetServer()
	}
	return &reverseDNSResult{Server: srv.GetId(), ReverseDNS: out.GetIpv6ReverseDns()}, nil
}

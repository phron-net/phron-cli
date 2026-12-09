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

const bmcUsage = "phron server bmc show|enable|rotate|disable <server> [--output text|json]"

// bmcResult is what `phron server bmc` prints: the BMC as Server.bmc states it,
// and the password when the call returned one (enable and rotate, once).
type bmcResult struct {
	Server   string `json:"server_id"`
	Enabled  bool   `json:"enabled"`
	Address  string `json:"address,omitempty"`
	Username string `json:"username,omitempty"`
	Password string `json:"password,omitempty"`
}

// runBMC is `phron server bmc <verb> <server>`; it returns the exit code.
func runBMC(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		return usageFail(stderr, "usage: "+bmcUsage)
	}
	verb := args[0]
	switch verb {
	case "show", "enable", "rotate", "disable":
	default:
		return usageFail(stderr, fmt.Sprintf("unknown bmc command %q; usage: %s", verb, bmcUsage))
	}
	fs := newFlagSet("server bmc "+verb, bmcUsage, stderr)
	output := fs.String("output", "text", "text, or json for a script")
	operands, err := parseOperands(fs, args[1:], 1)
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
	res, err := bmcCall(ctx, s.servers, verb, srv)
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
	if !res.Enabled {
		fmt.Fprintf(stdout, "%s: virtual BMC off\n", label(srv))
		return 0
	}
	fmt.Fprintf(stdout, "%s: virtual BMC on\naddress:  %s\nusername: %s\n", label(srv), res.Address, res.Username)
	switch {
	case res.Password != "":
		fmt.Fprintf(stdout, "password: %s\n(shown once: store it now; phron server bmc rotate issues a new one)\n", res.Password)
	case verb == "enable":
		fmt.Fprintln(stdout, "(the BMC was already on, so no password is shown; phron server bmc rotate issues a new one)")
	}
	return 0
}

// bmcCall makes the one API call of a bmc command:
//
//	show     GetServer, the BMC as Server.bmc states it
//	enable   EnableServerBmc; the password only when it turned the BMC on
//	rotate   RotateServerBmcCredential; a new password, the old one stops working
//	disable  DisableServerBmc
func bmcCall(ctx context.Context, svc phronv1connect.ServerServiceClient, verb string, srv *phronv1.Server) (*bmcResult, error) {
	id := srv.GetId()
	var (
		out      *phronv1.Server
		password string
	)
	switch verb {
	case "show":
		res, err := svc.GetServer(ctx, connect.NewRequest(&phronv1.GetServerRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		out = res.Msg.GetServer()
	case "enable":
		res, err := svc.EnableServerBmc(ctx, connect.NewRequest(&phronv1.EnableServerBmcRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		out, password = res.Msg.GetServer(), res.Msg.GetPassword()
	case "rotate":
		res, err := svc.RotateServerBmcCredential(ctx, connect.NewRequest(&phronv1.RotateServerBmcCredentialRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		out, password = res.Msg.GetServer(), res.Msg.GetPassword()
	case "disable":
		res, err := svc.DisableServerBmc(ctx, connect.NewRequest(&phronv1.DisableServerBmcRequest{ServerId: id}))
		if err != nil {
			return nil, apiError(err)
		}
		out = res.Msg.GetServer()
	default:
		return nil, fmt.Errorf("unknown bmc command %q", verb)
	}
	b := out.GetBmc()
	return &bmcResult{
		Server:   id,
		Enabled:  b.GetEnabled(),
		Address:  b.GetAddress(),
		Username: b.GetUsername(),
		Password: password,
	}, nil
}

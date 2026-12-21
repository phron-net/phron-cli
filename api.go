package main

import (
	"context"
	"fmt"
	"net"
	"net/http"
	"time"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"

	"github.com/phron-net/phron-cli/tunnel"
)

// apiTimeout bounds one command's sign-in and calls.
const apiTimeout = 2 * time.Minute

// apiSession is one command's sign-in to the API: the configuration it came
// from, an access token and the Server service client that sends the token.
type apiSession struct {
	cfg        tunnel.Config
	token      string
	servers    phronv1connect.ServerServiceClient
	workspaces phronv1connect.WorkspaceServiceClient
	sandboxes  phronv1connect.SandboxServiceClient
}

// signIn reads the configuration from the environment and signs in as the API
// client. The same variables as the Terraform provider and ssh-proxy.
func signIn(ctx context.Context) (*apiSession, error) {
	cfg, err := tunnel.ConfigFromEnv()
	if err != nil {
		return nil, err
	}
	tunnel.UserAgent = "phron-cli/" + version
	tok, err := tunnel.FetchToken(ctx, cfg)
	if err != nil {
		return nil, err
	}
	return &apiSession{
		cfg:        cfg,
		token:      tok.AccessToken,
		servers:    newServerClient(cfg.Endpoint, tok.AccessToken),
		workspaces: newWorkspaceClient(cfg.Endpoint, tok.AccessToken),
		sandboxes:  newSandboxClient(cfg.Endpoint, tok.AccessToken),
	}, nil
}

// newServerClient is the Connect client of the Server service at endpoint. It
// sends Connect JSON: the door denies a protobuf call to a Workspace-scoped
// procedure ("Send this call as application/json without compression").
func newServerClient(endpoint, token string) phronv1connect.ServerServiceClient {
	return phronv1connect.NewServerServiceClient(
		&http.Client{Timeout: apiTimeout},
		endpoint,
		connect.WithProtoJSON(),
		connect.WithInterceptors(bearer(token)),
	)
}

// newWorkspaceClient is the Connect client of the Workspace service at endpoint, in Connect JSON for the same reason
// as newServerClient: the door refuses protobuf calls to Workspace procedures.
func newWorkspaceClient(endpoint, token string) phronv1connect.WorkspaceServiceClient {
	return phronv1connect.NewWorkspaceServiceClient(
		&http.Client{Timeout: apiTimeout},
		endpoint,
		connect.WithProtoJSON(),
		connect.WithInterceptors(bearer(token)),
	)
}

// bearer sends the access token, and the CLI's user agent, with every call.
func bearer(token string) connect.Interceptor {
	return connect.UnaryInterceptorFunc(func(next connect.UnaryFunc) connect.UnaryFunc {
		return func(ctx context.Context, req connect.AnyRequest) (connect.AnyResponse, error) {
			req.Header().Set("Authorization", "Bearer "+token)
			req.Header().Set("User-Agent", "phron-cli/"+version)
			return next(ctx, req)
		}
	})
}

// findServer returns the Organization's Server that ref names: by id, or by
// name when exactly one Server has it.
func (s *apiSession) findServer(ctx context.Context, ref string) (*phronv1.Server, error) {
	res, err := s.servers.ListServers(ctx, connect.NewRequest(&phronv1.ListServersRequest{}))
	if err != nil {
		return nil, apiError(err)
	}
	return pickServer(res.Msg.GetServers(), ref)
}

// pickServer is the lookup of findServer over a list of Servers: an id matches
// first, then a name; a name two Servers share is an error, so the caller uses
// the id instead.
func pickServer(servers []*phronv1.Server, ref string) (*phronv1.Server, error) {
	var named []*phronv1.Server
	for _, srv := range servers {
		if srv.GetId() == ref {
			return srv, nil
		}
		if srv.GetName() == ref {
			named = append(named, srv)
		}
	}
	switch len(named) {
	case 0:
		return nil, fmt.Errorf("no Server with the id or the name %q in this Organization", ref)
	case 1:
		return named[0], nil
	default:
		return nil, fmt.Errorf("%d Servers are named %q; use the Server's id", len(named), ref)
	}
}

// openSession opens a WebSocket session of the API (path, a route such as
// /servers/<id>/console) with a sign-in of its own. A session can outlive the
// token it was opened with, so each one fetches a token.
func openSession(ctx context.Context, cfg tunnel.Config, path, what string) (net.Conn, error) {
	tok, err := tunnel.FetchToken(ctx, cfg)
	if err != nil {
		return nil, err
	}
	return tunnel.Open(ctx, cfg.Endpoint, path, nil, tok.AccessToken, what)
}

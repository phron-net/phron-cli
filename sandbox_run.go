package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"

	procpb "github.com/phron-net/phron-cli/internal/envd/process"
	procconnect "github.com/phron-net/phron-cli/internal/envd/process/processconnect"
)

// A Sandbox's own services (its process and filesystem Connect services, and its files route) are at the envd port
// of its address. Every call to them carries the Sandbox's access token in X-Access-Token, which the API gives out
// with ListSandboxPorts to a caller whose Role may act on the Sandbox.
const (
	sandboxDomain = "phronsandbox.com"
	envdPort      = 49983
)

// sandboxServicesURL is the base address of one Sandbox's own services. Tests point it at a local server.
var sandboxServicesURL = func(id string) string {
	return fmt.Sprintf("https://%d-%s.%s", envdPort, id, sandboxDomain)
}

// sandboxAccess is the address of one Sandbox's own services and the access token that opens them.
type sandboxAccess struct {
	base  string
	token string
}

// sandboxAccessFor reads the Sandbox's access token. A caller the API gives no token refuses here, before any command
// or file call is made.
func sandboxAccessFor(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (sandboxAccess, error) {
	res, err := c.ListSandboxPorts(ctx, connect.NewRequest(&phronv1.ListSandboxPortsRequest{SandboxId: id}))
	if err != nil {
		return sandboxAccess{}, apiError(err)
	}
	if res.Msg.GetAccessToken() == "" {
		return sandboxAccess{}, errors.New("your role may not act on this Sandbox, so it cannot run commands or read files in it")
	}
	return sandboxAccess{base: sandboxServicesURL(id), token: res.Msg.GetAccessToken()}, nil
}

// envdHeader sets one header on every call a Connect client makes, unary and streaming.
type envdHeader struct{ name, value string }

func (h envdHeader) WrapUnary(next connect.UnaryFunc) connect.UnaryFunc {
	return func(ctx context.Context, req connect.AnyRequest) (connect.AnyResponse, error) {
		req.Header().Set(h.name, h.value)
		return next(ctx, req)
	}
}

func (h envdHeader) WrapStreamingClient(next connect.StreamingClientFunc) connect.StreamingClientFunc {
	return func(ctx context.Context, spec connect.Spec) connect.StreamingClientConn {
		conn := next(ctx, spec)
		conn.RequestHeader().Set(h.name, h.value)
		return conn
	}
}

func (h envdHeader) WrapStreamingHandler(next connect.StreamingHandlerFunc) connect.StreamingHandlerFunc {
	return next
}

// envdClientOptions is what every envd client sends: the Sandbox's access token.
func envdClientOptions(access sandboxAccess) []connect.ClientOption {
	return []connect.ClientOption{connect.WithInterceptors(envdHeader{name: "X-Access-Token", value: access.token})}
}

// splitAtDashDash splits args at the first "--": what stands before it is the command's own flags and operands, and
// what follows is the command to run in the Sandbox. found is false when there is no "--".
func splitAtDashDash(args []string) (head, tail []string, found bool) {
	for i, a := range args {
		if a == "--" {
			return args[:i], args[i+1:], true
		}
	}
	return args, nil, false
}

// parseEnvPairs reads --env values, each NAME=VALUE.
func parseEnvPairs(pairs []string) (map[string]string, error) {
	out := map[string]string{}
	for _, p := range pairs {
		name, value, ok := strings.Cut(p, "=")
		if !ok || name == "" {
			return nil, fmt.Errorf("--env %q is not NAME=VALUE", p)
		}
		out[name] = value
	}
	return out, nil
}

func runSandboxExec(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox exec", "phron sandbox exec ID [--cwd DIR] [--env NAME=VALUE ...] -- COMMAND [ARG ...]", stderr)
	cwd := fs.String("cwd", "", "the directory the command starts in; the Sandbox's default when left out")
	var envs stringList
	fs.Var(&envs, "env", "a variable for the command, NAME=VALUE; repeat for more")
	head, command, found := splitAtDashDash(args)
	operands, err := parseOperands(fs, head, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if !found || len(command) == 0 {
		return usageFail(stderr, "exec needs -- and the command after it, as in: phron sandbox exec ID -- ls -la")
	}
	envMap, err := parseEnvPairs(envs)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	cfg := &procpb.ProcessConfig{Cmd: command[0], Args: command[1:], Envs: envMap}
	if givenFlags(fs)["cwd"] {
		cfg.Cwd = proto.String(*cwd)
	}

	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	c, err := sandboxSession(ctx)
	if err != nil {
		cancel()
		return fail(stderr, err)
	}
	access, err := sandboxAccessFor(ctx, c, operands[0])
	cancel()
	if err != nil {
		return fail(stderr, err)
	}

	// The command may run for longer than an API call, so its stream has no deadline. Its stdin is the null device: the
	// command reads nothing from the terminal.
	procs := procconnect.NewProcessClient(&http.Client{}, access.base, envdClientOptions(access)...)
	stream, err := procs.Start(context.Background(), connect.NewRequest(&procpb.StartRequest{
		Process: cfg,
		Stdin:   proto.Bool(false),
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	defer stream.Close()
	return streamProcess(stdout, stderr, stream)
}

// streamProcess prints a command's output as it arrives and returns the command's exit status. A command that ends
// without an exit status, or is killed, is a failure of 1.
func streamProcess(stdout, stderr io.Writer, stream *connect.ServerStreamForClient[procpb.StartResponse]) int {
	var (
		exitCode int32
		exited   bool
		status   string
	)
	for stream.Receive() {
		ev := stream.Msg().GetEvent()
		if d := ev.GetData(); d != nil {
			_, _ = stdout.Write(d.GetStdout())
			_, _ = stdout.Write(d.GetPty())
			_, _ = stderr.Write(d.GetStderr())
		}
		if e := ev.GetEnd(); e != nil {
			exitCode, exited, status = e.GetExitCode(), e.GetExited(), e.GetStatus()
		}
	}
	if err := stream.Err(); err != nil {
		return fail(stderr, apiError(err))
	}
	if !exited {
		if status == "" {
			status = "the stream ended before the command did"
		}
		return fail(stderr, fmt.Errorf("the command did not exit: %s", status))
	}
	if exitCode < 0 || exitCode > 255 {
		return 1
	}
	return int(exitCode)
}

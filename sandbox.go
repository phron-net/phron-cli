package main

import (
	"context"
	"flag"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"text/tabwriter"
	"time"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

const sandboxUsage = `phron sandbox: create, list, read, pause, resume, fork and delete Sandboxes, connect with SSH, run commands and work with files in them, make Sandbox Templates, and manage the Workspace secrets they use

Usage:
  phron sandbox list [--workspace ID] [--include-deleted] [--output text|json]
  phron sandbox get ID [--output text|json]
  phron sandbox create NAME --template ID --location ID [--workspace ID]
                       [--vcpus N --memory-gib N] [--idle-timeout SECONDS] [--max-lifetime SECONDS]
                       [--paused-retention SECONDS] [--template-version N] [--output text|json]
  phron sandbox pause ID [--output text|json]
  phron sandbox resume ID [--output text|json]
  phron sandbox fork ID [--count N] [--output text|json]
  phron sandbox delete ID [--output text|json]
  phron sandbox timeouts ID [--idle-timeout SECONDS] [--max-lifetime SECONDS] [--paused-retention SECONDS] [--output text|json]
  phron sandbox ports ID [--output text|json]
  phron sandbox port-access ID PORT private|public [--output text|json]
  phron sandbox rotate-token ID [--output text|json]
  phron sandbox logs ID [--stream stdout|stderr|platform] [--output text|json]
  phron sandbox quota [--workspace ID] [--output text|json]
  phron sandbox metrics ID [--since DURATION] [--output text|json]
  phron sandbox stable-name ID NAME --auth bearer-token|api-key [--rotate-token] [--output text|json]
  phron sandbox egress ID --default allow|deny [--rule ACTION=DESTINATION[,PORT[-PORT]] ...] [--output text|json]
  phron sandbox secret list [--workspace ID] [--include-deleted] [--output text|json]
  phron sandbox secret create NAME --header NAME --domain DOMAIN [--domain DOMAIN ...] --value-file PATH [--workspace ID] [--output text|json]
  phron sandbox secret delete ID [--output text|json]
  phron sandbox ssh [ssh options] [user@]ID [-- ssh options] [command]
  phron sandbox scp [scp options] [[user@]ID:]path ... [[user@]ID:]path
  phron sandbox exec ID [--cwd DIR] [--env NAME=VALUE ...] -- COMMAND [ARG ...]
  phron sandbox files ls ID PATH [--depth N] [--output text|json]
  phron sandbox files stat ID PATH [--output text|json]
  phron sandbox files cat ID PATH
  phron sandbox files upload ID LOCAL REMOTE
  phron sandbox files download ID REMOTE LOCAL
  phron sandbox files mkdir ID PATH
  phron sandbox files mv ID FROM TO
  phron sandbox files rm ID PATH
  phron sandbox files watch ID PATH [--recursive] [--output text|json]
  phron sandbox template list [--workspace ID] [--include-deleted] [--output text|json]
  phron sandbox template get ID [--output text|json]
  phron sandbox template create NAME --image REF --vcpus N --memory-gib N [--class code|computer]
                       [--idle-timeout SECONDS] [--egress allow|deny] [--workspace ID] [--registry-user USER --registry-password-file PATH] [--output text|json]
  phron sandbox template build NAME --dockerfile PATH --vcpus N --memory-gib N [--class code|computer]
                       [--idle-timeout SECONDS] [--egress allow|deny] [--workspace ID] [--output text|json]
  phron sandbox template publish ID (--image REF [--registry-user USER --registry-password-file PATH] | --dockerfile PATH) [--output text|json]
  phron sandbox template versions ID [--output text|json]
  phron sandbox template build-log VERSION_ID [--output text|json]
  phron sandbox template delete ID [--output text|json]

A Sandbox is an isolated Linux environment that starts from a Sandbox Template, pauses with its
memory and processes kept, and is billed by the second while it runs. ID is a Sandbox's id;
"phron sandbox list" shows them. A Workspace is the one the command names with --workspace, or
your Organization's default Workspace when it is left out.

create starts a Sandbox in the state CREATING and returns at once; read it again with get until it
is running. Each run sends a fresh request id, so a create that timed out may still have made the
Sandbox: read the list before running it again.
pause keeps the Sandbox's state and ends its connections; resume brings it back as it was. fork makes --count copies (1 to 20, default 1) of a Sandbox.
delete removes a Sandbox and its state for good; billing for it stops when it is gone.
timeouts changes the idle timeout, the lifetime (0 removes it) and how long a paused Sandbox is
kept (0 keeps it until it is deleted); a flag left out keeps the Sandbox's value.
ports lists the ports set public or private with port-access, and prints the Sandbox's access
token for its private ports. rotate-token replaces the token: the old one stops working at once.
logs prints the log lines of one stream, or of all; quota prints a Workspace's Sandbox limits and
what it uses of them.
metrics prints one line per minute of CPU, memory and network use, for the last hour unless --since
names another span (at most 168h).
stable-name gives a Sandbox its name at https://NAME.phronsandbox.com, which answers on port 8080;
the name is set once. --auth says how a request is checked: the name's own bearer token or a Phron
API Key. --rotate-token replaces the token.
egress replaces the Sandbox's egress policy as a whole: what its outgoing connections may reach.
Rules are read in the order given and the first that matches decides; --default decides the rest.
A DESTINATION is a domain (api.example.com, *.example.com), an address block (192.0.2.0/24) or any.
secret create stores a Workspace secret whose value is sent as a header to the listed domains
over HTTPS; the value is read from the file PATH ("-" reads standard input) and is never printed
or returned. It must not be put on the command line.

exec runs a command in a Sandbox and prints its output as it comes; the command's stdin is empty,
and the command's exit status is the command's own (1 when it was killed). It starts in the
Sandbox's home directory unless --cwd names another. The command starts in the Sandbox, so
stopping this command does not stop it.
files works on the Sandbox's own files: ls lists a directory (--depth N for the levels below it),
stat prints one entry, cat writes a file to standard output, upload sends a local file (or "-" for
standard input) to REMOTE, download writes REMOTE to LOCAL (or to standard output for "-"), mkdir,
mv and rm change the tree and print nothing when they succeed, and watch prints each change under a
path until it is interrupted (--recursive for the entries below it). A file's path is inside the
Sandbox, and a relative path starts in the Sandbox's home directory.
exec and files need a role that may act on the Sandbox: a read-only role is refused.

template works on Sandbox Templates, the images Sandboxes start from. create makes a template from
an OCI image; build makes one from a Dockerfile (at most 64 KiB, with no build context: COPY and ADD
of your files fail the build). --vcpus and --memory-gib give the size of the Sandboxes that start
from it, and --class code (the default, a user-space kernel) or computer (a virtual machine with its
own kernel) its isolation. --egress is what their outgoing connections do by default (allow when
left out). A private image takes --registry-user and --registry-password-file, the
file holding the password ("-" reads standard input); the password is never on the command line.
publish adds a version to one of your templates; new Sandboxes start from the newest published
version unless they name another. versions lists a template's versions, and build-log prints a
version's build log to standard output: its state goes to standard error. delete removes a
template: no Sandbox can start from it afterwards, and the Sandboxes that run from it are not changed.

ssh and scp run your system's ssh and scp over the API, with the Sandbox's host key read from the API
and checked. With no login named, the Sandbox picks its default account ("user" where the image lets
it). Port and agent forwarding are not offered. For rsync: rsync -e "phron sandbox ssh" SRC ID:PATH
An open connection counts as use: a Sandbox with a forgotten SSH session keeps running, and is billed,
for up to 12 hours. A Sandbox has 4 places for terminals and SSH connections together; each ssh, scp or
rsync takes one. A paused Sandbox is not woken: resume it first. An open connection ends within a
minute when your access ends (your role changes, or the API client is deleted); a new client secret
does not end it, so delete a client whose secret leaked.

--output json prints the API's own JSON for a script; text prints the fields one per line (a list
prints a table). The API client and the endpoint come from the environment (see "phron help").
Exit status: 0 on success, 1 on a refusal or an error, 2 on a usage error.
`

// newSandboxClient is the Connect client of the Sandbox service at endpoint. It sends Connect JSON, as the Server and
// Workspace clients do: the door refuses a protobuf call to a Workspace-scoped procedure.
func newSandboxClient(endpoint, token string) phronv1connect.SandboxServiceClient {
	return phronv1connect.NewSandboxServiceClient(
		&http.Client{Timeout: apiTimeout},
		endpoint,
		connect.WithProtoJSON(),
		connect.WithInterceptors(bearer(token)),
	)
}

// runSandbox is the sandbox command; it returns the process exit code.
func runSandbox(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, sandboxUsage)
		return 2
	}
	rest := args[1:]
	switch args[0] {
	case "list":
		return runSandboxList(rest, stdout, stderr)
	case "get":
		return sandboxOne(rest, stdout, stderr, "get", func(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (*phronv1.Sandbox, error) {
			res, err := c.GetSandbox(ctx, connect.NewRequest(&phronv1.GetSandboxRequest{SandboxId: id}))
			if err != nil {
				return nil, err
			}
			return res.Msg.GetSandbox(), nil
		})
	case "create":
		return runSandboxCreate(rest, stdout, stderr)
	case "pause":
		return sandboxOne(rest, stdout, stderr, "pause", func(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (*phronv1.Sandbox, error) {
			res, err := c.PauseSandbox(ctx, connect.NewRequest(&phronv1.PauseSandboxRequest{SandboxId: id}))
			if err != nil {
				return nil, err
			}
			return res.Msg.GetSandbox(), nil
		})
	case "resume":
		return runSandboxResume(rest, stdout, stderr)
	case "fork":
		return runSandboxFork(rest, stdout, stderr)
	case "delete":
		return sandboxOne(rest, stdout, stderr, "delete", func(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (*phronv1.Sandbox, error) {
			res, err := c.DeleteSandbox(ctx, connect.NewRequest(&phronv1.DeleteSandboxRequest{SandboxId: id}))
			if err != nil {
				return nil, err
			}
			return res.Msg.GetSandbox(), nil
		})
	case "timeouts":
		return runSandboxTimeouts(rest, stdout, stderr)
	case "ports":
		return runSandboxPorts(rest, stdout, stderr)
	case "port-access":
		return runSandboxPortAccess(rest, stdout, stderr)
	case "rotate-token":
		return runSandboxRotateToken(rest, stdout, stderr)
	case "logs":
		return runSandboxLogs(rest, stdout, stderr)
	case "quota":
		return runSandboxQuota(rest, stdout, stderr)
	case "secret":
		return runSandboxSecret(rest, stdout, stderr)
	case "ssh":
		return runSandboxSSH(rest, stderr)
	case "scp":
		return runSandboxSCP(rest, stderr)
	case "metrics":
		return runSandboxMetrics(rest, stdout, stderr)
	case "stable-name":
		return runSandboxStableName(rest, stdout, stderr)
	case "egress":
		return runSandboxEgress(rest, stdout, stderr)
	case "exec":
		return runSandboxExec(rest, stdout, stderr)
	case "files":
		return runSandboxFiles(rest, stdout, stderr)
	case "template":
		return runSandboxTemplate(rest, stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, sandboxUsage)
		return 0
	}
	fmt.Fprintf(stderr, "phron sandbox: unknown command %q\n\n%s", args[0], sandboxUsage)
	return 2
}

// sandboxSession signs in for one sandbox command and returns its client.
func sandboxSession(ctx context.Context) (phronv1connect.SandboxServiceClient, error) {
	s, err := signIn(ctx)
	if err != nil {
		return nil, err
	}
	return s.sandboxes, nil
}

// sandboxOne is the shape of get, pause and delete: one Sandbox id, one call that answers the Sandbox.
func sandboxOne(args []string, stdout, stderr io.Writer, verb string,
	call func(context.Context, phronv1connect.SandboxServiceClient, string) (*phronv1.Sandbox, error),
) int {
	fs := newFlagSet("sandbox "+verb, "phron sandbox "+verb+" ID [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	sb, err := call(ctx, c, operands[0])
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSandbox(stdout, stderr, *output, sb)
}

func runSandboxList(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox list", "phron sandbox list [--workspace ID] [--include-deleted] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "only this Workspace's Sandboxes; every Workspace when left out")
	deleted := fs.Bool("include-deleted", false, "also the Sandboxes in state deleted")
	output := outputFlag(fs)
	if _, err := parseOperands(fs, args, 0); err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	// The list comes one page at a time; the command reads every page.
	var all []*phronv1.Sandbox
	token := ""
	for {
		res, err := c.ListSandboxes(ctx, connect.NewRequest(&phronv1.ListSandboxesRequest{
			IncludeDeleted: *deleted, WorkspaceId: *workspace, PageSize: 200, PageToken: token,
		}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		all = append(all, res.Msg.GetSandboxes()...)
		token = res.Msg.GetNextPageToken()
		if token == "" {
			break
		}
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.ListSandboxesResponse{Sandboxes: all})
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tNAME\tSTATE\tTEMPLATE\tVERSION\tLOCATION\tVCPUS\tMEMORY_GIB\tWORKSPACE")
	for _, sb := range all {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%d\t%s\t%d\t%d\t%s\n", sb.GetId(), sb.GetName(), sandboxState(sb.GetState()),
			sb.GetTemplateName(), sb.GetTemplateVersion(), sb.GetLocation(),
			sb.GetSize().GetVcpus(), sb.GetSize().GetMemoryGib(), sb.GetWorkspaceId())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runSandboxCreate(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox create", "phron sandbox create NAME --template ID --location ID [flags]", stderr)
	template := fs.String("template", "", "the Sandbox Template to start from (its id); required")
	location := fs.String("location", "", "the Location to run in (its id, as the API lists the Locations); required")
	workspace := fs.String("workspace", "", "the Workspace the Sandbox belongs to; the default Workspace when left out")
	vcpus := fs.Int("vcpus", 0, "virtual CPUs; with --memory-gib, instead of the template's size")
	memory := fs.Int("memory-gib", 0, "memory in GiB; with --vcpus, instead of the template's size")
	idle := fs.Int("idle-timeout", 0, "seconds without activity after which the Sandbox is paused; the template's when left out")
	lifetime := fs.Int("max-lifetime", 0, "the longest lifetime in seconds, 60 to 31536000; none when left out")
	retention := fs.Int("paused-retention", 0, "seconds a paused Sandbox is kept, 3600 to 31536000, or 0 for until it is deleted; 30 days when left out")
	version := fs.Int("template-version", 0, "the template version to start from; the newest published when left out")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *template == "" || *location == "" {
		return usageFail(stderr, "create needs --template and --location")
	}
	given := givenFlags(fs)
	if given["vcpus"] != given["memory-gib"] {
		return usageFail(stderr, "--vcpus and --memory-gib are given together, or neither")
	}
	req := &phronv1.CreateSandboxRequest{Name: operands[0], TemplateId: *template, Location: *location, WorkspaceId: *workspace}
	if given["vcpus"] {
		req.Size = &phronv1.SandboxSize{Vcpus: int32(*vcpus), MemoryGib: int32(*memory)}
	}
	if given["idle-timeout"] {
		v := int32(*idle)
		req.IdleTimeoutSeconds = &v
	}
	if given["max-lifetime"] {
		v := int32(*lifetime)
		req.MaxLifetimeSeconds = &v
	}
	if given["paused-retention"] {
		v := int32(*retention)
		req.PausedRetentionSeconds = &v
	}
	if given["template-version"] {
		v := int32(*version)
		req.TemplateVersion = &v
	}
	requestID, err := newUUID()
	if err != nil {
		return fail(stderr, err)
	}
	req.RequestId = requestID
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.CreateSandbox(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSandbox(stdout, stderr, *output, res.Msg.GetSandbox())
}

func runSandboxResume(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox resume", "phron sandbox resume ID [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	req := &phronv1.ResumeSandboxRequest{SandboxId: operands[0]}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.ResumeSandbox(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSandbox(stdout, stderr, *output, res.Msg.GetSandbox())
}

func runSandboxFork(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox fork", "phron sandbox fork ID [--count N] [--output text|json]", stderr)
	count := fs.Int("count", 1, "the number of copies, 1 to 20")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *count < 1 || *count > 20 {
		return usageFail(stderr, "--count is 1 to 20")
	}
	requestID, err := newUUID()
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.ForkSandbox(ctx, connect.NewRequest(&phronv1.ForkSandboxRequest{SandboxId: operands[0], Count: int32(*count), RequestId: requestID}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	for _, sb := range res.Msg.GetSandboxes() {
		fmt.Fprintf(stdout, "%s\t%s\n", sb.GetId(), sandboxState(sb.GetState()))
	}
	return 0
}

func runSandboxTimeouts(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox timeouts", "phron sandbox timeouts ID [--idle-timeout SECONDS] [--max-lifetime SECONDS] [--paused-retention SECONDS] [--output text|json]", stderr)
	idle := fs.Int("idle-timeout", 0, "seconds without activity after which the Sandbox is paused")
	lifetime := fs.Int("max-lifetime", 0, "the longest lifetime in seconds; 0 removes it")
	retention := fs.Int("paused-retention", 0, "seconds a paused Sandbox is kept; 0 keeps it until it is deleted")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	given := givenFlags(fs)
	if !given["idle-timeout"] && !given["max-lifetime"] && !given["paused-retention"] {
		return usageFail(stderr, "timeouts needs --idle-timeout, --max-lifetime, --paused-retention or a combination")
	}
	req := &phronv1.SetSandboxTimeoutsRequest{SandboxId: operands[0]}
	if given["idle-timeout"] {
		v := int32(*idle)
		req.IdleTimeoutSeconds = &v
	}
	if given["max-lifetime"] {
		v := int32(*lifetime)
		req.MaxLifetimeSeconds = &v
	}
	if given["paused-retention"] {
		v := int32(*retention)
		req.PausedRetentionSeconds = &v
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.SetSandboxTimeouts(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSandbox(stdout, stderr, *output, res.Msg.GetSandbox())
}

func runSandboxPorts(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox ports", "phron sandbox ports ID [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.ListSandboxPorts(ctx, connect.NewRequest(&phronv1.ListSandboxPortsRequest{SandboxId: operands[0]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "PORT\tACCESS\tURL")
	for _, p := range res.Msg.GetPorts() {
		fmt.Fprintf(tw, "%d\t%s\t%s\n", p.GetPort(), portAccessWord(p.GetAccess()), p.GetUrl())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	if tok := res.Msg.GetAccessToken(); tok != "" {
		fmt.Fprintf(stdout, "access token (send it as X-Access-Token): %s\n", tok)
	}
	return 0
}

func runSandboxPortAccess(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox port-access", "phron sandbox port-access ID PORT private|public [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 3)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	var port int32
	if _, err := fmt.Sscanf(operands[1], "%d", &port); err != nil || port < 1 || port > 65535 {
		return usageFail(stderr, fmt.Sprintf("PORT is a number from 1 to 65535, not %q", operands[1]))
	}
	var access phronv1.PortAccess
	switch operands[2] {
	case "private":
		access = phronv1.PortAccess_PORT_ACCESS_PRIVATE
	case "public":
		access = phronv1.PortAccess_PORT_ACCESS_PUBLIC
	default:
		return usageFail(stderr, "the access is private or public")
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.SetSandboxPortAccess(ctx, connect.NewRequest(&phronv1.SetSandboxPortAccessRequest{SandboxId: operands[0], Port: port, Access: access}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	p := res.Msg.GetPort()
	fmt.Fprintf(stdout, "port: %d\naccess: %s\nurl: %s\n", p.GetPort(), portAccessWord(p.GetAccess()), p.GetUrl())
	return 0
}

func runSandboxRotateToken(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox rotate-token", "phron sandbox rotate-token ID [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.RotateSandboxAccessToken(ctx, connect.NewRequest(&phronv1.RotateSandboxAccessTokenRequest{SandboxId: operands[0]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	fmt.Fprintf(stdout, "access_token: %s\n", res.Msg.GetAccessToken())
	return 0
}

func runSandboxLogs(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox logs", "phron sandbox logs ID [--stream stdout|stderr|platform] [--output text|json]", stderr)
	stream := fs.String("stream", "", "stdout, stderr or platform; every stream when left out")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	req := &phronv1.GetSandboxLogsRequest{SandboxId: operands[0], PageSize: 1000}
	switch *stream {
	case "":
	case "stdout":
		req.Stream = phronv1.LogStream_LOG_STREAM_STDOUT
	case "stderr":
		req.Stream = phronv1.LogStream_LOG_STREAM_STDERR
	case "platform":
		req.Stream = phronv1.LogStream_LOG_STREAM_PLATFORM
	default:
		return usageFail(stderr, "--stream is stdout, stderr or platform")
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	var lines []*phronv1.SandboxLogLine
	for {
		res, err := c.GetSandboxLogs(ctx, connect.NewRequest(req))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		lines = append(lines, res.Msg.GetLines()...)
		if res.Msg.GetNextPageToken() == "" {
			break
		}
		req.PageToken = res.Msg.GetNextPageToken()
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.GetSandboxLogsResponse{Lines: lines})
	}
	for _, l := range lines {
		fmt.Fprintf(stdout, "%s %s %s\n", l.GetTime().AsTime().UTC().Format(time.RFC3339), strings.ToLower(strings.TrimPrefix(l.GetStream().String(), "LOG_STREAM_")), l.GetText())
	}
	return 0
}

func runSandboxQuota(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox quota", "phron sandbox quota [--workspace ID] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "the Workspace; the default Workspace when left out")
	output := outputFlag(fs)
	if _, err := parseOperands(fs, args, 0); err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.GetSandboxQuota(ctx, connect.NewRequest(&phronv1.GetSandboxQuotaRequest{WorkspaceId: *workspace}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	q := res.Msg.GetQuota()
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintf(tw, "workspace_id\t%s\nstanding\t%s\n", q.GetWorkspaceId(), strings.ToLower(strings.TrimPrefix(q.GetStanding().String(), "SANDBOX_STANDING_")))
	fmt.Fprintln(tw, "LIMIT\tUSED\tMAXIMUM")
	fmt.Fprintf(tw, "running vCPUs\t%d\t%d\n", q.GetRunningVcpusUsed(), q.GetRunningVcpusLimit())
	fmt.Fprintf(tw, "running memory GiB\t%d\t%d\n", q.GetRunningMemoryGibUsed(), q.GetRunningMemoryGibLimit())
	fmt.Fprintf(tw, "Sandboxes\t%d\t%d\n", q.GetSandboxCountUsed(), q.GetSandboxCountLimit())
	fmt.Fprintf(tw, "creates in the last hour\t%d\t%d\n", q.GetCreatesLastHour(), q.GetCreatesPerHourLimit())
	fmt.Fprintf(tw, "resumes in the last hour\t%d\t%d\n", q.GetResumesLastHour(), q.GetResumesPerHourLimit())
	fmt.Fprintf(tw, "forks in the last hour\t%d\t%d\n", q.GetForksLastHour(), q.GetForksPerHourLimit())
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

// stringList is a repeatable string flag.
type stringList []string

func (l *stringList) String() string     { return strings.Join(*l, ",") }
func (l *stringList) Set(v string) error { *l = append(*l, v); return nil }

func runSandboxSecret(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, sandboxUsage)
		return 2
	}
	switch args[0] {
	case "list":
		return runSecretList(args[1:], stdout, stderr)
	case "create":
		return runSecretCreate(args[1:], stdout, stderr)
	case "delete":
		return runSecretDelete(args[1:], stdout, stderr)
	}
	fmt.Fprintf(stderr, "phron sandbox secret: unknown command %q\n\n%s", args[0], sandboxUsage)
	return 2
}

func runSecretList(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox secret list", "phron sandbox secret list [--workspace ID] [--include-deleted] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "the Workspace; the default Workspace when left out")
	deleted := fs.Bool("include-deleted", false, "also the deleted secrets")
	output := outputFlag(fs)
	if _, err := parseOperands(fs, args, 0); err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	var all []*phronv1.WorkspaceSecret
	token := ""
	for {
		res, err := c.ListWorkspaceSecrets(ctx, connect.NewRequest(&phronv1.ListWorkspaceSecretsRequest{
			WorkspaceId: *workspace, IncludeDeleted: *deleted, PageSize: 200, PageToken: token,
		}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		all = append(all, res.Msg.GetSecrets()...)
		token = res.Msg.GetNextPageToken()
		if token == "" {
			break
		}
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.ListWorkspaceSecretsResponse{Secrets: all})
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tNAME\tHEADER\tDOMAINS\tWORKSPACE")
	for _, s := range all {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%s\n", s.GetId(), s.GetName(), s.GetHeaderName(), strings.Join(s.GetDomains(), ","), s.GetWorkspaceId())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runSecretCreate(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox secret create", "phron sandbox secret create NAME --header NAME --domain DOMAIN [--domain DOMAIN ...] --value-file PATH [--workspace ID] [--output text|json]", stderr)
	header := fs.String("header", "", "the header the value is sent in, such as Authorization; required")
	var domains stringList
	fs.Var(&domains, "domain", "a domain the value is sent to, or a wildcard such as *.example.com; repeat for up to 20; at least one")
	valueFile := fs.String("value-file", "", "a file holding the whole header value, such as \"Bearer <token>\"; - reads standard input; required")
	workspace := fs.String("workspace", "", "the Workspace; the default Workspace when left out")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *header == "" || len(domains) == 0 || *valueFile == "" {
		return usageFail(stderr, "secret create needs --header, at least one --domain and --value-file")
	}
	var raw []byte
	if *valueFile == "-" {
		raw, err = io.ReadAll(os.Stdin)
	} else {
		raw, err = os.ReadFile(*valueFile)
	}
	if err != nil {
		return fail(stderr, err)
	}
	// A file ends in a newline the value does not carry.
	value := strings.TrimRight(string(raw), "\r\n")
	if value == "" {
		return usageFail(stderr, "the value file is empty")
	}
	requestID, err := newUUID()
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.CreateWorkspaceSecret(ctx, connect.NewRequest(&phronv1.CreateWorkspaceSecretRequest{
		WorkspaceId: *workspace, Name: operands[0], HeaderName: *header, Value: value, Domains: domains, RequestId: requestID,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSecret(stdout, stderr, *output, res.Msg.GetSecret())
}

func runSecretDelete(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox secret delete", "phron sandbox secret delete ID [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.DeleteWorkspaceSecret(ctx, connect.NewRequest(&phronv1.DeleteWorkspaceSecretRequest{SecretId: operands[0]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSecret(stdout, stderr, *output, res.Msg.GetSecret())
}

func printSecret(stdout, stderr io.Writer, output string, s *phronv1.WorkspaceSecret) int {
	if output == "json" {
		return printProto(stdout, stderr, s)
	}
	fmt.Fprintf(stdout, "id: %s\nname: %s\nworkspace_id: %s\nheader: %s\ndomains: %s\n", s.GetId(), s.GetName(), s.GetWorkspaceId(), s.GetHeaderName(), strings.Join(s.GetDomains(), ","))
	return 0
}

// printSandbox prints one Sandbox: the API's JSON, or its fields one per line.
func printSandbox(stdout, stderr io.Writer, output string, sb *phronv1.Sandbox) int {
	if output == "json" {
		return printProto(stdout, stderr, sb)
	}
	fmt.Fprintf(stdout, "id: %s\nname: %s\nstate: %s\nstate_reason: %s\nworkspace_id: %s\nlocation: %s\ntemplate: %s (version %d)\nclass: %s\nvcpus: %d\nmemory_gib: %d\nidle_timeout_seconds: %d\npaused_retention_seconds: %d\ncreated_at: %s\n",
		sb.GetId(), sb.GetName(), sandboxState(sb.GetState()), strings.ToLower(strings.TrimPrefix(sb.GetStateReason().String(), "SANDBOX_STATE_REASON_")),
		sb.GetWorkspaceId(), sb.GetLocation(), sb.GetTemplateName(), sb.GetTemplateVersion(),
		strings.ToLower(strings.TrimPrefix(sb.GetClass().String(), "SANDBOX_CLASS_")),
		sb.GetSize().GetVcpus(), sb.GetSize().GetMemoryGib(), sb.GetIdleTimeoutSeconds(), sb.GetPausedRetentionSeconds(),
		sb.GetCreatedAt().AsTime().UTC().Format(time.RFC3339))
	if sb.MaxLifetimeSeconds != nil {
		fmt.Fprintf(stdout, "max_lifetime_seconds: %d\n", sb.GetMaxLifetimeSeconds())
	}
	if p := sb.GetEgressPolicy(); p != nil {
		fmt.Fprintf(stdout, "egress: %s, %d rules\n", egressActionWord(p.GetDefaultAction()), len(p.GetRules()))
	}
	if sn := sb.GetStableName(); sn != nil {
		fmt.Fprintf(stdout, "stable_name: %s\n", sn.GetUrl())
	}
	return 0
}

// sandboxState is a Sandbox state as a word: "running", "paused".
func sandboxState(s phronv1.SandboxState) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "SANDBOX_STATE_"))
}

func portAccessWord(a phronv1.PortAccess) string {
	return strings.ToLower(strings.TrimPrefix(a.String(), "PORT_ACCESS_"))
}

// givenFlags is the set of flags that appeared on the command line, whatever their value.
func givenFlags(fs *flag.FlagSet) map[string]bool {
	given := map[string]bool{}
	fs.Visit(func(f *flag.Flag) { given[f.Name] = true })
	return given
}

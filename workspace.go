package main

import (
	"context"
	"crypto/rand"
	"flag"
	"fmt"
	"io"
	"strings"
	"text/tabwriter"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

const workspaceUsage = `phron workspace: list, create, rename, delete, suspend, resume and limit the Workspaces of your Organization

Usage:
  phron workspace list [--external-ref REF] [--output text|json]
  phron workspace create NAME [--external-ref REF] [--output text|json]
  phron workspace rename ID [--name NAME] [--external-ref REF] [--output text|json]
  phron workspace delete ID [--output text|json]
  phron workspace suspend ID [--output text|json]
  phron workspace resume ID [--output text|json]
  phron workspace limits ID [--max-servers N] [--max-vcpus N] [--output text|json]

A Workspace holds the billable resources of the Organization (Servers, Private Networks,
load balancers, File Systems and Object Storage) and is paid by one billing account.
ID is a Workspace's id; "phron workspace list" shows them.

list shows every Workspace, or with --external-ref only those whose reference is exactly REF.
create makes a Workspace named NAME; --external-ref sets your own reference for it (for
example your customer's id in your billing system).
rename changes the name, the reference, or both. --external-ref "" clears the reference.
delete removes an empty Workspace. The default Workspace cannot be deleted, and a Workspace
that still holds a resource cannot either.
suspend cuts the Workspace off: its Servers answer nothing on the network (their disks and
addresses are kept), and it takes no new Server, load balancer, File System, Private Network or
Object Storage bucket. Deleting, shrinking, firewall changes and starting, stopping or rebooting
a Server still work. resume undoes it. Both answer the Workspace with its state.
limits sets the most Servers (--max-servers) and the most vCPUs (--max-vcpus) the Workspace may
hold; 0 is no limit. A flag left out keeps the Workspace's current limit.

--output json prints the API's own JSON for a script; text prints the fields one per line
(list prints a table). The API client and the endpoint come from the environment (see "phron help").
Exit status: 0 on success, 1 on a refusal or an error, 2 on a usage error.
`

// runWorkspace is the workspace command; it returns the process exit code.
func runWorkspace(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, workspaceUsage)
		return 2
	}
	switch args[0] {
	case "list":
		return runWorkspaceList(args[1:], stdout, stderr)
	case "create":
		return runWorkspaceCreate(args[1:], stdout, stderr)
	case "rename":
		return runWorkspaceRename(args[1:], stdout, stderr)
	case "delete":
		return runWorkspaceDelete(args[1:], stdout, stderr)
	case "suspend":
		return runWorkspaceSuspend(args[1:], true, stdout, stderr)
	case "resume":
		return runWorkspaceSuspend(args[1:], false, stdout, stderr)
	case "limits":
		return runWorkspaceLimits(args[1:], stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, workspaceUsage)
		return 0
	}
	fmt.Fprintf(stderr, "phron workspace: unknown command %q\n\n%s", args[0], workspaceUsage)
	return 2
}

// outputFlag adds --output to fs and returns its value; check it with checkOutput.
func outputFlag(fs *flag.FlagSet) *string {
	return fs.String("output", "text", "text, or json for the API's own JSON")
}

// checkOutput refuses an --output that is neither text nor json; ok is false when it refuses.
func checkOutput(stderr io.Writer, output string) (code int, ok bool) {
	if output != "text" && output != "json" {
		return usageFail(stderr, fmt.Sprintf("--output must be text or json, not %q", output)), false
	}
	return 0, true
}

func runWorkspaceList(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("workspace list", "phron workspace list [--external-ref REF] [--output text|json]", stderr)
	ref := fs.String("external-ref", "", "only the Workspaces whose reference is exactly this")
	output := outputFlag(fs)
	if _, err := parseOperands(fs, args, 0); err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.workspaces.ListWorkspaces(ctx, connect.NewRequest(&phronv1.ListWorkspacesRequest{ExternalRef: *ref}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tNAME\tSLUG\tEXTERNAL_REF\tSTATE\tIS_DEFAULT\tMAX_SERVERS\tMAX_VCPUS")
	for _, w := range res.Msg.GetWorkspaces() {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%s\t%t\t%d\t%d\n", w.GetId(), w.GetName(), w.GetSlug(), dashIfEmpty(w.GetExternalRef()),
			workspaceStateWord(w.GetState()), w.GetIsDefault(), w.GetMaxServers(), w.GetMaxVcpus())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runWorkspaceCreate(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("workspace create", "phron workspace create NAME [--external-ref REF] [--output text|json]", stderr)
	ref := fs.String("external-ref", "", "your own reference for the Workspace, 1 to 128 characters")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	requestID, err := newUUID()
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.workspaces.CreateWorkspace(ctx, connect.NewRequest(&phronv1.CreateWorkspaceRequest{
		Name:        operands[0],
		RequestId:   requestID,
		ExternalRef: *ref,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printWorkspace(stdout, stderr, *output, res.Msg.GetWorkspace())
}

func runWorkspaceRename(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("workspace rename", "phron workspace rename ID [--name NAME] [--external-ref REF] [--output text|json]", stderr)
	name := fs.String("name", "", "the new name, 1 to 63 characters")
	ref := fs.String("external-ref", "", "the new reference; \"\" clears it")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	// --external-ref "" clears the reference, so a reference is changed only when the flag is given.
	req := &phronv1.RenameWorkspaceRequest{WorkspaceId: operands[0], Name: *name}
	refGiven := false
	fs.Visit(func(f *flag.Flag) {
		if f.Name == "external-ref" {
			refGiven = true
		}
	})
	if refGiven {
		req.ExternalRef = ref
	}
	if req.GetName() == "" && !refGiven {
		return usageFail(stderr, "rename needs --name, --external-ref or both")
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.workspaces.RenameWorkspace(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printWorkspace(stdout, stderr, *output, res.Msg.GetWorkspace())
}

func runWorkspaceDelete(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("workspace delete", "phron workspace delete ID [--output text|json]", stderr)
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
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.workspaces.DeleteWorkspace(ctx, connect.NewRequest(&phronv1.DeleteWorkspaceRequest{WorkspaceId: operands[0]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	fmt.Fprintf(stdout, "deleted workspace %s\n", res.Msg.GetWorkspaceId())
	return 0
}

// runWorkspaceSuspend suspends the Workspace (suspend true) or resumes it, and prints the Workspace it answers with.
func runWorkspaceSuspend(args []string, suspend bool, stdout, stderr io.Writer) int {
	verb := "resume"
	if suspend {
		verb = "suspend"
	}
	fs := newFlagSet("workspace "+verb, "phron workspace "+verb+" ID [--output text|json]", stderr)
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
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	var w *phronv1.Workspace
	if suspend {
		res, err := s.workspaces.SuspendWorkspace(ctx, connect.NewRequest(&phronv1.SuspendWorkspaceRequest{WorkspaceId: operands[0]}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		w = res.Msg.GetWorkspace()
	} else {
		res, err := s.workspaces.ResumeWorkspace(ctx, connect.NewRequest(&phronv1.ResumeWorkspaceRequest{WorkspaceId: operands[0]}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		w = res.Msg.GetWorkspace()
	}
	return printWorkspace(stdout, stderr, *output, w)
}

// maxLimit is the most a limit can be: the API's uint32 range, as it accepts it.
const maxLimit = 2147483647

// runWorkspaceLimits sets the Workspace's most Servers and most vCPUs. SetWorkspaceLimits replaces both, so a flag
// that is left out keeps the value the Workspace has now, read from the list.
func runWorkspaceLimits(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("workspace limits", "phron workspace limits ID [--max-servers N] [--max-vcpus N] [--output text|json]", stderr)
	maxServers := fs.Uint("max-servers", 0, "the most Servers the Workspace may hold; 0 for no limit")
	maxVCPUs := fs.Uint("max-vcpus", 0, "the most vCPUs its Servers may hold together; 0 for no limit")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	given := map[string]bool{}
	fs.Visit(func(f *flag.Flag) { given[f.Name] = true })
	if !given["max-servers"] && !given["max-vcpus"] {
		return usageFail(stderr, "limits needs --max-servers, --max-vcpus or both")
	}
	if *maxServers > maxLimit || *maxVCPUs > maxLimit {
		return usageFail(stderr, fmt.Sprintf("a limit is 0 (no limit) or at most %d", maxLimit))
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	cur, err := findWorkspaceByID(ctx, s.workspaces, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	req := &phronv1.SetWorkspaceLimitsRequest{WorkspaceId: operands[0], MaxServers: cur.GetMaxServers(), MaxVcpus: cur.GetMaxVcpus()}
	if given["max-servers"] {
		req.MaxServers = uint32(*maxServers)
	}
	if given["max-vcpus"] {
		req.MaxVcpus = uint32(*maxVCPUs)
	}
	res, err := s.workspaces.SetWorkspaceLimits(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printWorkspace(stdout, stderr, *output, res.Msg.GetWorkspace())
}

// findWorkspaceByID returns the Workspace of the Organization with the id; an unknown id is an error.
func findWorkspaceByID(ctx context.Context, svc phronv1connect.WorkspaceServiceClient, id string) (*phronv1.Workspace, error) {
	res, err := svc.ListWorkspaces(ctx, connect.NewRequest(&phronv1.ListWorkspacesRequest{}))
	if err != nil {
		return nil, apiError(err)
	}
	for _, w := range res.Msg.GetWorkspaces() {
		if w.GetId() == id {
			return w, nil
		}
	}
	return nil, fmt.Errorf("no Workspace of your Organization has the id %q", id)
}

// printWorkspace prints one Workspace: the API's JSON, or its fields one per line, the same fields list prints.
func printWorkspace(stdout, stderr io.Writer, output string, w *phronv1.Workspace) int {
	if output == "json" {
		return printProto(stdout, stderr, w)
	}
	fmt.Fprintf(stdout, "id: %s\nname: %s\nslug: %s\nexternal_ref: %s\nstate: %s\nis_default: %t\nmax_servers: %d\nmax_vcpus: %d\n",
		w.GetId(), w.GetName(), w.GetSlug(), w.GetExternalRef(), workspaceStateWord(w.GetState()),
		w.GetIsDefault(), w.GetMaxServers(), w.GetMaxVcpus())
	return 0
}

// printProto writes a message as the API's JSON (protojson, the names the API uses), indented.
func printProto(stdout, stderr io.Writer, m proto.Message) int {
	b, err := protojson.MarshalOptions{Multiline: true, Indent: "  "}.Marshal(m)
	if err != nil {
		return fail(stderr, err)
	}
	fmt.Fprintln(stdout, string(b))
	return 0
}

// workspaceStateWord is a Workspace state as a word: "active", "suspended".
func workspaceStateWord(s phronv1.WorkspaceState) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "WORKSPACE_STATE_"))
}

// dashIfEmpty shows an unset reference as "-" in the table.
func dashIfEmpty(s string) string {
	if s == "" {
		return "-"
	}
	return s
}

// newUUID returns a random UUID (version 4) for a create's request_id.
func newUUID() (string, error) {
	b := make([]byte, 16)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	b[6] = (b[6] & 0x0f) | 0x40
	b[8] = (b[8] & 0x3f) | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:]), nil
}

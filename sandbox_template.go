package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"strings"
	"text/tabwriter"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

// maxDockerfileBytes is the largest Dockerfile the API takes, as its contract says.
const maxDockerfileBytes = 64 << 10

// runSandboxTemplate is the template command: the Workspace's Sandbox Templates, their versions and their builds.
func runSandboxTemplate(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, sandboxUsage)
		return 2
	}
	rest := args[1:]
	switch args[0] {
	case "list":
		return runTemplateList(rest, stdout, stderr)
	case "get":
		return templateOne(rest, stdout, stderr, "get", func(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (*phronv1.SandboxTemplate, error) {
			res, err := c.GetSandboxTemplate(ctx, connect.NewRequest(&phronv1.GetSandboxTemplateRequest{TemplateId: id}))
			if err != nil {
				return nil, err
			}
			return res.Msg.GetTemplate(), nil
		})
	case "create":
		return runTemplateCreate(rest, stdout, stderr)
	case "build":
		return runTemplateBuild(rest, stdout, stderr)
	case "publish":
		return runTemplatePublish(rest, stdout, stderr)
	case "versions":
		return runTemplateVersions(rest, stdout, stderr)
	case "build-log":
		return runTemplateBuildLog(rest, stdout, stderr)
	case "delete":
		return templateOne(rest, stdout, stderr, "delete", func(ctx context.Context, c phronv1connect.SandboxServiceClient, id string) (*phronv1.SandboxTemplate, error) {
			res, err := c.DeleteSandboxTemplate(ctx, connect.NewRequest(&phronv1.DeleteSandboxTemplateRequest{TemplateId: id}))
			if err != nil {
				return nil, err
			}
			return res.Msg.GetTemplate(), nil
		})
	}
	fmt.Fprintf(stderr, "phron sandbox template: unknown command %q\n\n%s", args[0], sandboxUsage)
	return 2
}

// templateOne is the shape of get and delete: one template id, one call that answers the template.
func templateOne(args []string, stdout, stderr io.Writer, verb string,
	call func(context.Context, phronv1connect.SandboxServiceClient, string) (*phronv1.SandboxTemplate, error),
) int {
	fs := newFlagSet("sandbox template "+verb, "phron sandbox template "+verb+" ID [--output text|json]", stderr)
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
	tpl, err := call(ctx, c, operands[0])
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printTemplate(stdout, stderr, *output, tpl)
}

// templateSizeFlags are the settings every new template takes: its class, the size and idle timeout its
// Sandboxes start with, and the Workspace that owns it.
type templateSizeFlags struct {
	class     string
	vcpus     int
	memoryGiB int
	idle      int
	egress    string
	workspace string
}

func addTemplateSizeFlags(fs *flag.FlagSet, f *templateSizeFlags) {
	fs.StringVar(&f.class, "class", "code", "code (a user-space kernel, the default) or computer (a virtual machine with its own kernel, not available yet)")
	fs.IntVar(&f.vcpus, "vcpus", 0, "virtual CPUs of the Sandboxes that start from the template; required")
	fs.IntVar(&f.memoryGiB, "memory-gib", 0, "memory in GiB of those Sandboxes; required")
	fs.IntVar(&f.idle, "idle-timeout", 0, "seconds without activity before those Sandboxes are paused; the API's default of 600 when left out")
	fs.StringVar(&f.egress, "egress", "", "allow or deny: what outgoing connections of those Sandboxes do by default; allow when left out")
	fs.StringVar(&f.workspace, "workspace", "", "the Workspace that owns the template; the default Workspace when left out")
}

// settings is the template's settings, or the usage error that says what is wrong with them.
func (f templateSizeFlags) settings(name string, given map[string]bool) (*phronv1.SandboxTemplateSettings, error) {
	class, ok := parseSandboxClass(f.class)
	if !ok {
		return nil, errors.New("--class must be code or computer")
	}
	if f.vcpus < 1 || f.memoryGiB < 1 {
		return nil, errors.New("--vcpus and --memory-gib are required: the size the Sandboxes that start from the template have")
	}
	s := &phronv1.SandboxTemplateSettings{
		Name:        name,
		Class:       class,
		DefaultSize: &phronv1.SandboxSize{Vcpus: int32(f.vcpus), MemoryGib: int32(f.memoryGiB)},
	}
	if given["idle-timeout"] {
		v := int32(f.idle)
		s.DefaultIdleTimeoutSeconds = &v
	}
	if given["egress"] {
		action, ok := parseEgressAction(f.egress)
		if !ok {
			return nil, errors.New("--egress is allow or deny")
		}
		s.DefaultEgressPolicy = &phronv1.SandboxEgressPolicy{DefaultAction: action}
	}
	return s, nil
}

// registryFlags are the pull credentials of a private image. The password is read from a file, never the command line.
type registryFlags struct {
	user         string
	passwordFile string
}

func addRegistryFlags(fs *flag.FlagSet, r *registryFlags) {
	fs.StringVar(&r.user, "registry-user", "", "the user that pulls a private image; with --registry-password-file")
	fs.StringVar(&r.passwordFile, "registry-password-file", "", "a file holding the pull password (\"-\" reads standard input); with --registry-user")
}

// credentials reads the pull credentials, or returns nil when the image needs none.
func (r registryFlags) credentials() (*phronv1.RegistryCredentials, error) {
	if r.user == "" && r.passwordFile == "" {
		return nil, nil
	}
	if r.user == "" || r.passwordFile == "" {
		return nil, errors.New("--registry-user and --registry-password-file are given together")
	}
	raw, err := readSecretFile(r.passwordFile)
	if err != nil {
		return nil, err
	}
	return &phronv1.RegistryCredentials{Username: r.user, Password: raw}, nil
}

// readSecretFile reads a whole value from a file, or from standard input for "-", without its final line break.
func readSecretFile(path string) (string, error) {
	var (
		raw []byte
		err error
	)
	if path == "-" {
		raw, err = io.ReadAll(os.Stdin)
	} else {
		raw, err = os.ReadFile(path)
	}
	if err != nil {
		return "", err
	}
	value := strings.TrimRight(string(raw), "\r\n")
	if value == "" {
		return "", fmt.Errorf("the file %s is empty", path)
	}
	return value, nil
}

// readDockerfile reads a Dockerfile, which the API takes at most 64 KiB of.
func readDockerfile(path string) (string, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return "", err
	}
	if len(raw) == 0 {
		return "", fmt.Errorf("the Dockerfile %s is empty", path)
	}
	if len(raw) > maxDockerfileBytes {
		return "", fmt.Errorf("the Dockerfile %s is over 64 KiB", path)
	}
	return string(raw), nil
}

func runTemplateCreate(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template create", "phron sandbox template create NAME --image REF --vcpus N --memory-gib N [flags]", stderr)
	image := fs.String("image", "", "the OCI image the template boots from, such as ghcr.io/example/agent:1.4; required")
	var reg registryFlags
	addRegistryFlags(fs, &reg)
	var size templateSizeFlags
	addTemplateSizeFlags(fs, &size)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *image == "" {
		return usageFail(stderr, "create needs --image")
	}
	settings, err := size.settings(operands[0], givenFlags(fs))
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	creds, err := reg.credentials()
	if err != nil {
		return usageFail(stderr, err.Error())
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
	res, err := c.CreateSandboxTemplate(ctx, connect.NewRequest(&phronv1.CreateSandboxTemplateRequest{
		Settings:    settings,
		Image:       &phronv1.SandboxTemplateImage{Image: *image, Credentials: creds},
		WorkspaceId: size.workspace,
		RequestId:   requestID,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printTemplateAndVersion(stdout, stderr, *output, res.Msg, res.Msg.GetTemplate(), res.Msg.GetVersion())
}

func runTemplateBuild(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template build", "phron sandbox template build NAME --dockerfile PATH --vcpus N --memory-gib N [flags]", stderr)
	dockerfile := fs.String("dockerfile", "", "the Dockerfile the image is built from, at most 64 KiB; required")
	var size templateSizeFlags
	addTemplateSizeFlags(fs, &size)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *dockerfile == "" {
		return usageFail(stderr, "build needs --dockerfile")
	}
	settings, err := size.settings(operands[0], givenFlags(fs))
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	text, err := readDockerfile(*dockerfile)
	if err != nil {
		return usageFail(stderr, err.Error())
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
	res, err := c.BuildSandboxTemplate(ctx, connect.NewRequest(&phronv1.BuildSandboxTemplateRequest{
		Settings:    settings,
		Dockerfile:  &phronv1.SandboxTemplateDockerfile{Dockerfile: text},
		WorkspaceId: size.workspace,
		RequestId:   requestID,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printTemplateAndVersion(stdout, stderr, *output, res.Msg, res.Msg.GetTemplate(), res.Msg.GetVersion())
}

func runTemplatePublish(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template publish", "phron sandbox template publish ID (--image REF | --dockerfile PATH) [flags]", stderr)
	image := fs.String("image", "", "the OCI image of the new version, such as ghcr.io/example/agent:1.5")
	dockerfile := fs.String("dockerfile", "", "the Dockerfile the new version is built from, at most 64 KiB")
	var reg registryFlags
	addRegistryFlags(fs, &reg)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if (*image == "") == (*dockerfile == "") {
		return usageFail(stderr, "publish needs one of --image and --dockerfile")
	}
	req := &phronv1.PublishSandboxTemplateVersionRequest{TemplateId: operands[0]}
	if *image != "" {
		creds, err := reg.credentials()
		if err != nil {
			return usageFail(stderr, err.Error())
		}
		req.Source = &phronv1.PublishSandboxTemplateVersionRequest_Image{Image: &phronv1.SandboxTemplateImage{Image: *image, Credentials: creds}}
	} else {
		if reg.user != "" || reg.passwordFile != "" {
			return usageFail(stderr, "--registry-user and --registry-password-file apply to --image only")
		}
		text, err := readDockerfile(*dockerfile)
		if err != nil {
			return usageFail(stderr, err.Error())
		}
		req.Source = &phronv1.PublishSandboxTemplateVersionRequest_Dockerfile{Dockerfile: &phronv1.SandboxTemplateDockerfile{Dockerfile: text}}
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
	res, err := c.PublishSandboxTemplateVersion(ctx, connect.NewRequest(req))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printVersion(stdout, stderr, *output, res.Msg, res.Msg.GetVersion())
}

func runTemplateList(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template list", "phron sandbox template list [--workspace ID] [--include-deleted] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "the Workspace whose own templates are listed, with the ready ones; the default Workspace when left out")
	deleted := fs.Bool("include-deleted", false, "also the deleted templates")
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
	var all []*phronv1.SandboxTemplate
	token := ""
	for {
		res, err := c.ListSandboxTemplates(ctx, connect.NewRequest(&phronv1.ListSandboxTemplatesRequest{
			IncludeDeleted: *deleted, WorkspaceId: *workspace, PageSize: 200, PageToken: token,
		}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		all = append(all, res.Msg.GetTemplates()...)
		token = res.Msg.GetNextPageToken()
		if token == "" {
			break
		}
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.ListSandboxTemplatesResponse{Templates: all})
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tNAME\tVISIBILITY\tCLASS\tVCPUS\tMEMORY_GIB\tPUBLISHED_VERSION\tWORKSPACE")
	for _, t := range all {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%d\t%d\t%d\t%s\n", t.GetId(), t.GetName(), templateVisibilityWord(t.GetVisibility()),
			templateClassWord(t.GetClass()), t.GetDefaultSize().GetVcpus(),
			t.GetDefaultSize().GetMemoryGib(), t.GetPublishedVersion(), dashIfEmpty(t.GetWorkspaceId()))
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runTemplateVersions(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template versions", "phron sandbox template versions ID [--output text|json]", stderr)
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
	var all []*phronv1.SandboxTemplateVersion
	token := ""
	for {
		res, err := c.ListSandboxTemplateVersions(ctx, connect.NewRequest(&phronv1.ListSandboxTemplateVersionsRequest{
			TemplateId: operands[0], PageSize: 200, PageToken: token,
		}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		all = append(all, res.Msg.GetVersions()...)
		token = res.Msg.GetNextPageToken()
		if token == "" {
			break
		}
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.ListSandboxTemplateVersionsResponse{Versions: all})
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tNUMBER\tSTATE\tIMAGE")
	for _, v := range all {
		fmt.Fprintf(tw, "%s\t%d\t%s\t%s\n", v.GetId(), v.GetNumber(), templateVersionStateWord(v.GetState()), dashIfEmpty(v.GetImage()))
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

// runTemplateBuildLog prints a version's build log to standard output, as it is, and its state to standard error. A log
// the API cut says so on standard error too.
func runTemplateBuildLog(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox template build-log", "phron sandbox template build-log VERSION_ID [--output text|json]", stderr)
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
	res, err := c.GetSandboxTemplateBuildLog(ctx, connect.NewRequest(&phronv1.GetSandboxTemplateBuildLogRequest{VersionId: operands[0]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	fmt.Fprintf(stderr, "state: %s\n", templateVersionStateWord(res.Msg.GetState()))
	if res.Msg.GetTruncated() {
		fmt.Fprintln(stderr, "the log is cut at 1 MiB; the first part is shown")
	}
	_, _ = io.WriteString(stdout, res.Msg.GetLog())
	return 0
}

// printTemplate prints one template: the API's JSON, or its fields one per line.
func printTemplate(stdout, stderr io.Writer, output string, t *phronv1.SandboxTemplate) int {
	if output == "json" {
		return printProto(stdout, stderr, t)
	}
	fmt.Fprintf(stdout, "id: %s\nname: %s\nvisibility: %s\nworkspace_id: %s\nclass: %s\ndefault_vcpus: %d\ndefault_memory_gib: %d\ndefault_idle_timeout_seconds: %d\npublished_version: %d\n",
		t.GetId(), t.GetName(), templateVisibilityWord(t.GetVisibility()), dashIfEmpty(t.GetWorkspaceId()), templateClassWord(t.GetClass()),
		t.GetDefaultSize().GetVcpus(), t.GetDefaultSize().GetMemoryGib(),
		t.GetDefaultIdleTimeoutSeconds(), t.GetPublishedVersion())
	return 0
}

// printVersion prints one version: the API's JSON of the response, or the version's fields one per line.
func printVersion(stdout, stderr io.Writer, output string, res proto.Message, v *phronv1.SandboxTemplateVersion) int {
	if output == "json" {
		return printProto(stdout, stderr, res)
	}
	fmt.Fprintf(stdout, "version_id: %s\nversion_number: %d\nversion_state: %s\nimage: %s\nimage_digest: %s\nbuild_id: %s\n",
		v.GetId(), v.GetNumber(), templateVersionStateWord(v.GetState()), dashIfEmpty(v.GetImage()), dashIfEmpty(v.GetImageDigest()), dashIfEmpty(v.GetBuildId()))
	if v.GetFailureMessage() != "" {
		fmt.Fprintf(stdout, "failure_message: %s\n", v.GetFailureMessage())
	}
	return 0
}

// printTemplateAndVersion prints what a create or a build answers: the template, then its first version.
func printTemplateAndVersion(stdout, stderr io.Writer, output string, res proto.Message, t *phronv1.SandboxTemplate, v *phronv1.SandboxTemplateVersion) int {
	if output == "json" {
		return printProto(stdout, stderr, res)
	}
	if code := printTemplate(stdout, stderr, "text", t); code != 0 {
		return code
	}
	return printVersion(stdout, stderr, "text", res, v)
}

// templateVisibilityWord is a template's visibility as a word: "ready" or "workspace".
func templateVisibilityWord(v phronv1.SandboxTemplateVisibility) string {
	return strings.ToLower(strings.TrimPrefix(v.String(), "SANDBOX_TEMPLATE_VISIBILITY_"))
}

// templateVersionStateWord is a version's state as a word: "building", "booting", "published", "failed".
func templateVersionStateWord(s phronv1.SandboxTemplateVersionState) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "SANDBOX_TEMPLATE_VERSION_STATE_"))
}

// templateClassWord is a class as a word: "code" or "computer".
func templateClassWord(c phronv1.SandboxClass) string {
	return strings.ToLower(strings.TrimPrefix(c.String(), "SANDBOX_CLASS_"))
}

// parseSandboxClass reads a class word; ok is false for any other.
func parseSandboxClass(s string) (phronv1.SandboxClass, bool) {
	switch s {
	case "code":
		return phronv1.SandboxClass_SANDBOX_CLASS_CODE, true
	case "computer":
		return phronv1.SandboxClass_SANDBOX_CLASS_COMPUTER, true
	}
	return 0, false
}

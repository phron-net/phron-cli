package main

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// The template calls of the Sandbox stub: each records its request and answers a fixed template and version, so the
// tests can read what the command sent and what it printed.

func fixtureTemplate() *phronv1.SandboxTemplate {
	return &phronv1.SandboxTemplate{
		Id:               "tpl-1",
		Name:             "agent-base",
		Visibility:       phronv1.SandboxTemplateVisibility_SANDBOX_TEMPLATE_VISIBILITY_WORKSPACE,
		WorkspaceId:      "ws-1",
		Class:            phronv1.SandboxClass_SANDBOX_CLASS_CODE,
		DefaultTier:      phronv1.SandboxTier_SANDBOX_TIER_STANDARD,
		DefaultSize:      &phronv1.SandboxSize{Vcpus: 2, MemoryGib: 4},
		PublishedVersion: 1,
	}
}

func fixtureVersion() *phronv1.SandboxTemplateVersion {
	return &phronv1.SandboxTemplateVersion{
		Id:          "ver-1",
		Number:      1,
		State:       phronv1.SandboxTemplateVersionState_SANDBOX_TEMPLATE_VERSION_STATE_PUBLISHED,
		Image:       "ghcr.io/example/agent:1.4",
		ImageDigest: "sha256:abc",
	}
}

func (s *stubSandboxes) CreateSandboxTemplate(_ context.Context, req *connect.Request[phronv1.CreateSandboxTemplateRequest]) (*connect.Response[phronv1.CreateSandboxTemplateResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.CreateSandboxTemplateResponse{Template: fixtureTemplate(), Version: fixtureVersion()}), nil
}

func (s *stubSandboxes) BuildSandboxTemplate(_ context.Context, req *connect.Request[phronv1.BuildSandboxTemplateRequest]) (*connect.Response[phronv1.BuildSandboxTemplateResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	v := fixtureVersion()
	v.Image, v.ImageDigest, v.BuildId = "", "", "build-1"
	v.State = phronv1.SandboxTemplateVersionState_SANDBOX_TEMPLATE_VERSION_STATE_BUILDING
	return connect.NewResponse(&phronv1.BuildSandboxTemplateResponse{Template: fixtureTemplate(), Version: v}), nil
}

func (s *stubSandboxes) PublishSandboxTemplateVersion(_ context.Context, req *connect.Request[phronv1.PublishSandboxTemplateVersionRequest]) (*connect.Response[phronv1.PublishSandboxTemplateVersionResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	v := fixtureVersion()
	v.Number = 2
	return connect.NewResponse(&phronv1.PublishSandboxTemplateVersionResponse{Version: v}), nil
}

func (s *stubSandboxes) GetSandboxTemplate(_ context.Context, req *connect.Request[phronv1.GetSandboxTemplateRequest]) (*connect.Response[phronv1.GetSandboxTemplateResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.GetSandboxTemplateResponse{Template: fixtureTemplate()}), nil
}

// ListSandboxTemplates answers two pages, so the command must read the second to print both templates.
func (s *stubSandboxes) ListSandboxTemplates(_ context.Context, req *connect.Request[phronv1.ListSandboxTemplatesRequest]) (*connect.Response[phronv1.ListSandboxTemplatesResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	first := fixtureTemplate()
	second := fixtureTemplate()
	second.Id, second.Name, second.Visibility, second.WorkspaceId = "tpl-ready", "phron-ready", phronv1.SandboxTemplateVisibility_SANDBOX_TEMPLATE_VISIBILITY_READY, ""
	if req.Msg.GetPageToken() == "" {
		return connect.NewResponse(&phronv1.ListSandboxTemplatesResponse{Templates: []*phronv1.SandboxTemplate{first}, NextPageToken: "p2"}), nil
	}
	return connect.NewResponse(&phronv1.ListSandboxTemplatesResponse{Templates: []*phronv1.SandboxTemplate{second}}), nil
}

func (s *stubSandboxes) ListSandboxTemplateVersions(_ context.Context, req *connect.Request[phronv1.ListSandboxTemplateVersionsRequest]) (*connect.Response[phronv1.ListSandboxTemplateVersionsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.ListSandboxTemplateVersionsResponse{Versions: []*phronv1.SandboxTemplateVersion{fixtureVersion()}}), nil
}

func (s *stubSandboxes) DeleteSandboxTemplate(_ context.Context, req *connect.Request[phronv1.DeleteSandboxTemplateRequest]) (*connect.Response[phronv1.DeleteSandboxTemplateResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.DeleteSandboxTemplateResponse{Template: fixtureTemplate()}), nil
}

func (s *stubSandboxes) GetSandboxTemplateBuildLog(_ context.Context, req *connect.Request[phronv1.GetSandboxTemplateBuildLogRequest]) (*connect.Response[phronv1.GetSandboxTemplateBuildLogResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.GetSandboxTemplateBuildLogResponse{
		State:     phronv1.SandboxTemplateVersionState_SANDBOX_TEMPLATE_VERSION_STATE_FAILED,
		Log:       "step 1/2: FROM debian:13\nstep 2/2: RUN false\n",
		Truncated: true,
	}), nil
}

// Create sends the settings the flags name, the registry password read from its file (never the command line) and a
// fresh request id; the output prints the template and its version, and never the password.
func TestTemplateCreateSendsTheSettingsAndTheCredentials(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)
	pw := filepath.Join(t.TempDir(), "pw")
	if err := os.WriteFile(pw, []byte("s3cret-pull\n"), 0o600); err != nil {
		t.Fatal(err)
	}

	code, out, errOut := runSB("template", "create", "agent-base", "--image", "ghcr.io/example/agent:1.4", "--vcpus", "2", "--memory-gib", "4",
		"--registry-user", "robot", "--registry-password-file", pw)
	if code != 0 {
		t.Fatalf("create exit %d: %s", code, errOut)
	}
	got := svc.last(t).(*phronv1.CreateSandboxTemplateRequest)
	s := got.GetSettings()
	if s.GetName() != "agent-base" || s.GetClass() != phronv1.SandboxClass_SANDBOX_CLASS_CODE ||
		s.GetDefaultTier() != phronv1.SandboxTier_SANDBOX_TIER_STANDARD || s.GetDefaultSize().GetVcpus() != 2 ||
		s.GetDefaultSize().GetMemoryGib() != 4 || s.DefaultIdleTimeoutSeconds != nil {
		t.Fatalf("create settings = %v", s)
	}
	if got.GetImage().GetImage() != "ghcr.io/example/agent:1.4" || got.GetImage().GetCredentials().GetUsername() != "robot" ||
		got.GetImage().GetCredentials().GetPassword() != "s3cret-pull" || len(got.GetRequestId()) != 36 {
		t.Fatalf("create image = %v", got.GetImage())
	}
	if !strings.Contains(out, "id: tpl-1") || !strings.Contains(out, "version_state: published") {
		t.Fatalf("create printed %q", out)
	}
	if strings.Contains(out+errOut, "s3cret-pull") {
		t.Fatalf("the command printed the pull password")
	}
}

func TestTemplateBuildReadsTheDockerfileAndTheSizeFlags(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)
	df := filepath.Join(t.TempDir(), "Dockerfile")
	if err := os.WriteFile(df, []byte("FROM debian:13\nRUN true\n"), 0o600); err != nil {
		t.Fatal(err)
	}

	code, out, errOut := runSB("template", "build", "agent-built", "--dockerfile", df, "--vcpus", "1", "--memory-gib", "2",
		"--class", "computer", "--tier", "dedicated", "--idle-timeout", "900")
	if code != 0 {
		t.Fatalf("build exit %d: %s", code, errOut)
	}
	got := svc.last(t).(*phronv1.BuildSandboxTemplateRequest)
	s := got.GetSettings()
	if got.GetDockerfile().GetDockerfile() != "FROM debian:13\nRUN true\n" || s.GetClass() != phronv1.SandboxClass_SANDBOX_CLASS_COMPUTER ||
		s.GetDefaultTier() != phronv1.SandboxTier_SANDBOX_TIER_DEDICATED || s.GetDefaultIdleTimeoutSeconds() != 900 {
		t.Fatalf("build request = %v", got)
	}
	if !strings.Contains(out, "build_id: build-1") {
		t.Fatalf("build printed %q", out)
	}
}

// Every refusal of the flags stops before any call to the API.
func TestTemplateRefusalsReachNoAPI(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)
	dir := t.TempDir()
	big := filepath.Join(dir, "big")
	if err := os.WriteFile(big, make([]byte, maxDockerfileBytes+1), 0o600); err != nil {
		t.Fatal(err)
	}
	df := filepath.Join(dir, "Dockerfile")
	if err := os.WriteFile(df, []byte("FROM debian:13\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	userOnly := []string{"template", "create", "x", "--image", "img:1", "--vcpus", "1", "--memory-gib", "1", "--registry-user", "robot"}

	usage := [][]string{
		{"template", "create", "x", "--vcpus", "1", "--memory-gib", "1"},                                          // no --image
		{"template", "create", "x", "--image", "img:1", "--memory-gib", "1"},                                      // no --vcpus
		{"template", "create", "x", "--image", "img:1", "--vcpus", "1", "--memory-gib", "1", "--class", "vm"},     // bad class
		{"template", "create", "x", "--image", "img:1", "--vcpus", "1", "--memory-gib", "1", "--tier", "premium"}, // bad tier
		userOnly, // --registry-user without its password file
		{"template", "build", "x", "--dockerfile", big, "--vcpus", "1", "--memory-gib", "1"},                          // over 64 KiB
		{"template", "build", "x", "--dockerfile", filepath.Join(dir, "absent"), "--vcpus", "1", "--memory-gib", "1"}, // no file
		{"template", "publish", "tpl-1"},                                                                                 // neither source
		{"template", "publish", "tpl-1", "--image", "img:2", "--dockerfile", df},                                         // both sources
		{"template", "publish", "tpl-1", "--dockerfile", df, "--registry-user", "robot", "--registry-password-file", df}, // registry flags with a Dockerfile
	}
	before := svc.count()
	for _, args := range usage {
		if code, _, _ := runSB(args...); code == 0 {
			t.Errorf("%v succeeded, want a refusal", args)
		}
	}
	if svc.count() != before {
		t.Fatalf("a refused template command reached the API %d times", svc.count()-before)
	}
}

// List reads both pages; publish sends its source as given; build-log prints the log on standard output and the state
// on standard error, and says when the log was cut.
func TestTemplateListPublishAndBuildLog(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)

	code, out, errOut := runSB("template", "list")
	if code != 0 || !strings.Contains(out, "tpl-1") || !strings.Contains(out, "tpl-ready") {
		t.Fatalf("list = %d %q %q: both pages must be read", code, out, errOut)
	}
	if !strings.Contains(out, "ready") || !strings.Contains(out, "workspace") {
		t.Fatalf("list did not show the visibility of both templates: %q", out)
	}

	if code, _, errOut := runSB("template", "publish", "tpl-1", "--image", "ghcr.io/example/agent:1.5"); code != 0 {
		t.Fatalf("publish --image exit %d: %s", code, errOut)
	}
	pub := svc.last(t).(*phronv1.PublishSandboxTemplateVersionRequest)
	if pub.GetTemplateId() != "tpl-1" || pub.GetImage().GetImage() != "ghcr.io/example/agent:1.5" || len(pub.GetRequestId()) != 36 {
		t.Fatalf("publish request = %v", pub)
	}

	df := filepath.Join(t.TempDir(), "Dockerfile")
	if err := os.WriteFile(df, []byte("FROM debian:13\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if code, _, errOut := runSB("template", "publish", "tpl-1", "--dockerfile", df); code != 0 {
		t.Fatalf("publish --dockerfile exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.PublishSandboxTemplateVersionRequest); got.GetDockerfile().GetDockerfile() != "FROM debian:13\n" {
		t.Fatalf("publish --dockerfile sent %v", got)
	}

	if code, out, _ := runSB("template", "versions", "tpl-1"); code != 0 || !strings.Contains(out, "ver-1") {
		t.Fatalf("versions = %d %q", code, out)
	}
	if code, out, _ := runSB("template", "get", "tpl-1"); code != 0 || !strings.Contains(out, "name: agent-base") {
		t.Fatalf("get = %d %q", code, out)
	}
	if code, out, _ := runSB("template", "delete", "tpl-1"); code != 0 || !strings.Contains(out, "id: tpl-1") {
		t.Fatalf("delete = %d %q", code, out)
	}
	if got := svc.last(t).(*phronv1.DeleteSandboxTemplateRequest); got.GetTemplateId() != "tpl-1" {
		t.Fatalf("delete request = %v", got)
	}

	code, out, errOut = runSB("template", "build-log", "ver-1")
	if code != 0 || out != "step 1/2: FROM debian:13\nstep 2/2: RUN false\n" {
		t.Fatalf("build-log stdout = %d %q", code, out)
	}
	if !strings.Contains(errOut, "state: failed") || !strings.Contains(errOut, "cut at 1 MiB") {
		t.Fatalf("build-log stderr = %q", errOut)
	}
}

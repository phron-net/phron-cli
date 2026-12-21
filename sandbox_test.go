package main

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

// stubSandboxes is the Sandbox service for a test: it records each request in order, answers the Sandboxes it holds
// and refuses what the real service refuses with the sentences a customer reads.
type stubSandboxes struct {
	phronv1connect.UnimplementedSandboxServiceHandler

	mu        sync.Mutex
	requests  []proto.Message
	sandboxes []*phronv1.Sandbox
	pages     bool // list in pages of one, to test that the command reads every page
	noToken   bool // the caller's Role may not act on the Sandbox: ListSandboxPorts gives no access token
}

func (s *stubSandboxes) record(req connect.AnyRequest, m proto.Message) error {
	if req.Header().Get("Authorization") != "Bearer tok" {
		return connect.NewError(connect.CodeUnauthenticated, errors.New("no bearer token"))
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.requests = append(s.requests, proto.Clone(m))
	return nil
}

func (s *stubSandboxes) last(t *testing.T) proto.Message {
	t.Helper()
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.requests) == 0 {
		t.Fatal("no request reached the API")
	}
	return s.requests[len(s.requests)-1]
}

func (s *stubSandboxes) count() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.requests)
}

func (s *stubSandboxes) find(id string) *phronv1.Sandbox {
	for _, sb := range s.sandboxes {
		if sb.GetId() == id {
			return sb
		}
	}
	return nil
}

var errNoSandbox = connect.NewError(connect.CodeNotFound, errors.New("no such Sandbox"))

func (s *stubSandboxes) ListSandboxes(_ context.Context, req *connect.Request[phronv1.ListSandboxesRequest]) (*connect.Response[phronv1.ListSandboxesResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.pages {
		return connect.NewResponse(&phronv1.ListSandboxesResponse{Sandboxes: s.sandboxes}), nil
	}
	i := 0
	if req.Msg.GetPageToken() != "" {
		for n, sb := range s.sandboxes {
			if sb.GetId() == req.Msg.GetPageToken() {
				i = n
			}
		}
	}
	res := &phronv1.ListSandboxesResponse{Sandboxes: s.sandboxes[i : i+1]}
	if i+1 < len(s.sandboxes) {
		res.NextPageToken = s.sandboxes[i+1].GetId()
	}
	return connect.NewResponse(res), nil
}

func (s *stubSandboxes) GetSandbox(_ context.Context, req *connect.Request[phronv1.GetSandboxRequest]) (*connect.Response[phronv1.GetSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	sb := s.find(req.Msg.GetSandboxId())
	if sb == nil {
		return nil, errNoSandbox
	}
	return connect.NewResponse(&phronv1.GetSandboxResponse{Sandbox: sb}), nil
}

func (s *stubSandboxes) CreateSandbox(_ context.Context, req *connect.Request[phronv1.CreateSandboxRequest]) (*connect.Response[phronv1.CreateSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	if req.Msg.GetName() == "over-quota" {
		return nil, connect.NewError(connect.CodeResourceExhausted, errors.New("the Workspace is at its limit of 4 running vCPUs"))
	}
	return connect.NewResponse(&phronv1.CreateSandboxResponse{Sandbox: &phronv1.Sandbox{
		Id: "sb-1", Name: req.Msg.GetName(), State: phronv1.SandboxState_SANDBOX_STATE_CREATING,
		Size: &phronv1.SandboxSize{Vcpus: 2, MemoryGib: 4},
	}}), nil
}

func (s *stubSandboxes) PauseSandbox(_ context.Context, req *connect.Request[phronv1.PauseSandboxRequest]) (*connect.Response[phronv1.PauseSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	sb := s.find(req.Msg.GetSandboxId())
	if sb == nil {
		return nil, errNoSandbox
	}
	if sb.GetState() == phronv1.SandboxState_SANDBOX_STATE_QUARANTINED {
		return nil, connect.NewError(connect.CodeFailedPrecondition, errors.New("the Sandbox is under review"))
	}
	return connect.NewResponse(&phronv1.PauseSandboxResponse{Sandbox: sb}), nil
}

func (s *stubSandboxes) ResumeSandbox(_ context.Context, req *connect.Request[phronv1.ResumeSandboxRequest]) (*connect.Response[phronv1.ResumeSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.ResumeSandboxResponse{Sandbox: &phronv1.Sandbox{Id: req.Msg.GetSandboxId(), State: phronv1.SandboxState_SANDBOX_STATE_RUNNING}}), nil
}

func (s *stubSandboxes) ForkSandbox(_ context.Context, req *connect.Request[phronv1.ForkSandboxRequest]) (*connect.Response[phronv1.ForkSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	var copies []*phronv1.Sandbox
	for i := int32(0); i < req.Msg.GetCount(); i++ {
		copies = append(copies, &phronv1.Sandbox{Id: "fork-" + string(rune('a'+i)), State: phronv1.SandboxState_SANDBOX_STATE_CREATING})
	}
	return connect.NewResponse(&phronv1.ForkSandboxResponse{Sandboxes: copies}), nil
}

func (s *stubSandboxes) DeleteSandbox(_ context.Context, req *connect.Request[phronv1.DeleteSandboxRequest]) (*connect.Response[phronv1.DeleteSandboxResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.DeleteSandboxResponse{Sandbox: &phronv1.Sandbox{Id: req.Msg.GetSandboxId(), State: phronv1.SandboxState_SANDBOX_STATE_DELETING}}), nil
}

func (s *stubSandboxes) SetSandboxTimeouts(_ context.Context, req *connect.Request[phronv1.SetSandboxTimeoutsRequest]) (*connect.Response[phronv1.SetSandboxTimeoutsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.SetSandboxTimeoutsResponse{Sandbox: &phronv1.Sandbox{Id: req.Msg.GetSandboxId()}}), nil
}

func (s *stubSandboxes) ListSandboxPorts(_ context.Context, req *connect.Request[phronv1.ListSandboxPortsRequest]) (*connect.Response[phronv1.ListSandboxPortsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	token := "token-123"
	if s.noToken {
		token = ""
	}
	return connect.NewResponse(&phronv1.ListSandboxPortsResponse{
		Ports:       []*phronv1.SandboxPort{{Port: 3000, Access: phronv1.PortAccess_PORT_ACCESS_PUBLIC, Url: "https://3000-sb-1.example.test"}},
		AccessToken: token,
	}), nil
}

func (s *stubSandboxes) SetSandboxPortAccess(_ context.Context, req *connect.Request[phronv1.SetSandboxPortAccessRequest]) (*connect.Response[phronv1.SetSandboxPortAccessResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.SetSandboxPortAccessResponse{Port: &phronv1.SandboxPort{Port: req.Msg.GetPort(), Access: req.Msg.GetAccess()}}), nil
}

func (s *stubSandboxes) RotateSandboxAccessToken(_ context.Context, req *connect.Request[phronv1.RotateSandboxAccessTokenRequest]) (*connect.Response[phronv1.RotateSandboxAccessTokenResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.RotateSandboxAccessTokenResponse{AccessToken: "fresh-token"}), nil
}

func (s *stubSandboxes) GetSandboxLogs(_ context.Context, req *connect.Request[phronv1.GetSandboxLogsRequest]) (*connect.Response[phronv1.GetSandboxLogsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	if req.Msg.GetPageToken() == "" {
		return connect.NewResponse(&phronv1.GetSandboxLogsResponse{
			Lines:         []*phronv1.SandboxLogLine{{Stream: phronv1.LogStream_LOG_STREAM_STDOUT, Text: "first"}},
			NextPageToken: "more",
		}), nil
	}
	return connect.NewResponse(&phronv1.GetSandboxLogsResponse{Lines: []*phronv1.SandboxLogLine{{Stream: phronv1.LogStream_LOG_STREAM_STDERR, Text: "second"}}}), nil
}

func (s *stubSandboxes) GetSandboxQuota(_ context.Context, req *connect.Request[phronv1.GetSandboxQuotaRequest]) (*connect.Response[phronv1.GetSandboxQuotaResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.GetSandboxQuotaResponse{Quota: &phronv1.SandboxQuota{
		WorkspaceId: "ws-1", Standing: phronv1.SandboxStanding_SANDBOX_STANDING_NEW, RunningVcpusLimit: 8, RunningVcpusUsed: 2,
	}}), nil
}

func (s *stubSandboxes) CreateWorkspaceSecret(_ context.Context, req *connect.Request[phronv1.CreateWorkspaceSecretRequest]) (*connect.Response[phronv1.CreateWorkspaceSecretResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.CreateWorkspaceSecretResponse{Secret: &phronv1.WorkspaceSecret{
		Id: "sec-1", Name: req.Msg.GetName(), HeaderName: req.Msg.GetHeaderName(), Domains: req.Msg.GetDomains(),
	}}), nil
}

func (s *stubSandboxes) ListWorkspaceSecrets(_ context.Context, req *connect.Request[phronv1.ListWorkspaceSecretsRequest]) (*connect.Response[phronv1.ListWorkspaceSecretsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.ListWorkspaceSecretsResponse{Secrets: []*phronv1.WorkspaceSecret{{Id: "sec-1", Name: "GH", HeaderName: "Authorization", Domains: []string{"api.github.com"}}}}), nil
}

func (s *stubSandboxes) DeleteWorkspaceSecret(_ context.Context, req *connect.Request[phronv1.DeleteWorkspaceSecretRequest]) (*connect.Response[phronv1.DeleteWorkspaceSecretResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.DeleteWorkspaceSecretResponse{Secret: &phronv1.WorkspaceSecret{Id: req.Msg.GetSecretId()}}), nil
}

// setupSandboxAPI starts a stub Sandbox service and its token endpoint, and points the environment at them.
func setupSandboxAPI(t *testing.T, svc *stubSandboxes) {
	t.Helper()
	mux := http.NewServeMux()
	path, handler := phronv1connect.NewSandboxServiceHandler(svc)
	mux.Handle(path, handler)
	mux.HandleFunc("/token", func(w http.ResponseWriter, r *http.Request) {
		_, _ = io.WriteString(w, `{"access_token":"tok","expires_in":300}`)
	})
	api := httptest.NewServer(mux)
	t.Cleanup(api.Close)
	t.Setenv("PHRON_CLIENT_ID", "test-client")
	t.Setenv("PHRON_CLIENT_SECRET", "test-secret")
	t.Setenv("PHRON_ENDPOINT", api.URL)
	t.Setenv("PHRON_TOKEN_URL", api.URL+"/token")
}

func runSB(args ...string) (int, string, string) {
	var stdout, stderr bytes.Buffer
	code := runSandbox(args, &stdout, &stderr)
	return code, stdout.String(), stderr.String()
}

// Each verb sends the request the API defines: the create with its fresh request id and only the settings that were
// given, the resume with an optional tier, the fork with its count, the timeouts with absent fields left absent.
func TestSandboxVerbsMapToTheAPI(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)

	code, out, errOut := runSB("create", "agent-1", "--template", "tpl-1", "--location", "loc-1", "--tier", "dedicated", "--vcpus", "2", "--memory-gib", "4", "--max-lifetime", "3600")
	if code != 0 {
		t.Fatalf("create exit %d: %s", code, errOut)
	}
	created := svc.last(t).(*phronv1.CreateSandboxRequest)
	if created.GetName() != "agent-1" || created.GetTemplateId() != "tpl-1" || created.GetLocation() != "loc-1" ||
		created.GetTier() != phronv1.SandboxTier_SANDBOX_TIER_DEDICATED || created.GetSize().GetVcpus() != 2 || created.GetSize().GetMemoryGib() != 4 ||
		created.GetMaxLifetimeSeconds() != 3600 || len(created.GetRequestId()) != 36 {
		t.Fatalf("create request = %v", created)
	}
	if created.IdleTimeoutSeconds != nil || created.PausedRetentionSeconds != nil || created.TemplateVersion != nil || created.WorkspaceId != "" {
		t.Fatalf("create sent settings that were not given: %v", created)
	}
	if !strings.Contains(out, "id: sb-1") || !strings.Contains(out, "state: creating") {
		t.Fatalf("create printed %q", out)
	}

	if code, _, errOut := runSB("resume", "sb-1"); code != 0 {
		t.Fatalf("resume exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.ResumeSandboxRequest); got.Tier != nil {
		t.Fatalf("resume without --tier sent tier %v", got.Tier)
	}
	if code, _, errOut := runSB("resume", "sb-1", "--tier", "lite"); code != 0 {
		t.Fatalf("resume --tier exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.ResumeSandboxRequest); got.Tier == nil || got.GetTier() != phronv1.SandboxTier_SANDBOX_TIER_LITE {
		t.Fatalf("resume --tier sent %v", got.Tier)
	}

	code, out, errOut = runSB("fork", "sb-1", "--count", "3")
	if code != 0 {
		t.Fatalf("fork exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.ForkSandboxRequest); got.GetCount() != 3 || got.GetSandboxId() != "sb-1" || len(got.GetRequestId()) != 36 {
		t.Fatalf("fork request = %v", got)
	}
	if strings.Count(out, "\n") != 3 {
		t.Fatalf("fork printed %q, want one line per copy", out)
	}

	if code, _, errOut := runSB("timeouts", "sb-1", "--max-lifetime", "0"); code != 0 {
		t.Fatalf("timeouts exit %d: %s", code, errOut)
	}
	// 0 removes the lifetime: it is sent, as 0, while the two flags that were left out stay absent.
	if got := svc.last(t).(*phronv1.SetSandboxTimeoutsRequest); got.MaxLifetimeSeconds == nil || got.GetMaxLifetimeSeconds() != 0 || got.IdleTimeoutSeconds != nil || got.PausedRetentionSeconds != nil {
		t.Fatalf("timeouts request = %v", got)
	}

	for _, verb := range []string{"pause", "delete"} {
		svc.sandboxes = []*phronv1.Sandbox{{Id: "sb-1"}}
		if code, _, errOut := runSB(verb, "sb-1"); code != 0 {
			t.Fatalf("%s exit %d: %s", verb, code, errOut)
		}
	}
	if got := svc.last(t).(*phronv1.DeleteSandboxRequest); got.GetSandboxId() != "sb-1" {
		t.Fatalf("delete request = %v", got)
	}
}

// A list reads every page, and prints a table or the API's JSON.
func TestSandboxListReadsEveryPage(t *testing.T) {
	svc := &stubSandboxes{pages: true, sandboxes: []*phronv1.Sandbox{
		{Id: "a", Name: "one", State: phronv1.SandboxState_SANDBOX_STATE_RUNNING},
		{Id: "b", Name: "two", State: phronv1.SandboxState_SANDBOX_STATE_PAUSED},
		{Id: "c", Name: "three", State: phronv1.SandboxState_SANDBOX_STATE_PAUSED},
	}}
	setupSandboxAPI(t, svc)
	code, out, errOut := runSB("list", "--workspace", "ws-9", "--include-deleted")
	if code != 0 {
		t.Fatalf("list exit %d: %s", code, errOut)
	}
	for _, want := range []string{"one", "two", "three", "running", "paused"} {
		if !strings.Contains(out, want) {
			t.Errorf("list output lacks %q: %s", want, out)
		}
	}
	if svc.count() != 3 {
		t.Fatalf("list made %d calls, want one per page (3)", svc.count())
	}
	if got := svc.last(t).(*phronv1.ListSandboxesRequest); got.GetWorkspaceId() != "ws-9" || !got.GetIncludeDeleted() {
		t.Fatalf("list request = %v", got)
	}
	if code, out, _ := runSB("list", "--output", "json"); code != 0 || !strings.Contains(out, `"sandboxes"`) {
		t.Fatalf("list --output json = %d %q", code, out)
	}
}

// A refusal is printed as the API words it, with exit status 1; nothing else is printed to standard output.
func TestSandboxRefusalsArePrintedAsTheAPIWordsThem(t *testing.T) {
	svc := &stubSandboxes{sandboxes: []*phronv1.Sandbox{{Id: "held", State: phronv1.SandboxState_SANDBOX_STATE_QUARANTINED}}}
	setupSandboxAPI(t, svc)

	for _, tc := range []struct {
		args []string
		want string
	}{
		{[]string{"create", "over-quota", "--template", "t", "--location", "l"}, "the Workspace is at its limit of 4 running vCPUs"},
		{[]string{"get", "missing"}, "no such Sandbox"},
		{[]string{"pause", "held"}, "the Sandbox is under review"},
		{[]string{"pause", "missing"}, "no such Sandbox"},
	} {
		code, out, errOut := runSB(tc.args...)
		if code != 1 || out != "" || !strings.Contains(errOut, tc.want) {
			t.Errorf("%v = exit %d, stdout %q, stderr %q; want exit 1, no stdout, %q", tc.args, code, out, errOut, tc.want)
		}
	}
}

// A usage error is exit 2 and reaches no API.
func TestSandboxUsageErrorsReachNoAPI(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)
	for _, args := range [][]string{
		{},
		{"nonsense"},
		{"create", "x"},
		{"create", "x", "--template", "t", "--location", "l", "--vcpus", "2"},
		{"create", "x", "--template", "t", "--location", "l", "--tier", "huge"},
		{"get"},
		{"get", "a", "b"},
		{"get", "a", "--output", "xml"},
		{"fork", "a", "--count", "21"},
		{"fork", "a", "--count", "0"},
		{"timeouts", "a"},
		{"port-access", "a", "99999", "public"},
		{"port-access", "a", "80", "open"},
		{"logs", "a", "--stream", "all"},
		{"secret", "create", "X", "--header", "H"},
		{"secret", "nonsense"},
	} {
		if code, _, _ := runSB(args...); code != 2 {
			t.Errorf("%v = exit %d, want 2", args, code)
		}
	}
	if svc.count() != 0 {
		t.Fatalf("a usage error reached the API %d times", svc.count())
	}
}

func TestSandboxPortsAndTokenAndLogsAndQuota(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)

	code, out, errOut := runSB("ports", "sb-1")
	if code != 0 || !strings.Contains(out, "3000") || !strings.Contains(out, "public") || !strings.Contains(out, "token-123") {
		t.Fatalf("ports = %d %q %q", code, out, errOut)
	}
	code, out, errOut = runSB("port-access", "sb-1", "8080", "public")
	if code != 0 || !strings.Contains(out, "access: public") {
		t.Fatalf("port-access = %d %q %q", code, out, errOut)
	}
	if got := svc.last(t).(*phronv1.SetSandboxPortAccessRequest); got.GetPort() != 8080 || got.GetAccess() != phronv1.PortAccess_PORT_ACCESS_PUBLIC {
		t.Fatalf("port-access request = %v", got)
	}
	code, out, _ = runSB("rotate-token", "sb-1")
	if code != 0 || !strings.Contains(out, "access_token: fresh-token") {
		t.Fatalf("rotate-token = %d %q", code, out)
	}
	code, out, _ = runSB("logs", "sb-1", "--stream", "stdout")
	if code != 0 || !strings.Contains(out, "first") || !strings.Contains(out, "second") {
		t.Fatalf("logs read %q; want both pages", out)
	}
	code, out, _ = runSB("quota", "--workspace", "ws-1")
	if code != 0 || !strings.Contains(out, "running vCPUs") || !strings.Contains(out, "new") {
		t.Fatalf("quota = %d %q", code, out)
	}
}

// A secret's value comes from a file, loses the file's trailing newline, and never appears in what the command prints.
func TestSandboxSecretCreateReadsTheValueFromAFile(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)
	path := filepath.Join(t.TempDir(), "value")
	if err := os.WriteFile(path, []byte("Bearer s3cret-value\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	code, out, errOut := runSB("secret", "create", "GITHUB_TOKEN", "--header", "Authorization", "--domain", "api.github.com", "--domain", "*.github.com", "--value-file", path)
	if code != 0 {
		t.Fatalf("secret create exit %d: %s", code, errOut)
	}
	got := svc.last(t).(*phronv1.CreateWorkspaceSecretRequest)
	if got.GetValue() != "Bearer s3cret-value" || got.GetName() != "GITHUB_TOKEN" || got.GetHeaderName() != "Authorization" ||
		len(got.GetDomains()) != 2 || len(got.GetRequestId()) != 36 {
		t.Fatalf("secret create request = %v", got)
	}
	if strings.Contains(out+errOut, "s3cret-value") {
		t.Fatalf("the command printed the secret value: %q %q", out, errOut)
	}
	if code, out, _ := runSB("secret", "list"); code != 0 || !strings.Contains(out, "api.github.com") {
		t.Fatalf("secret list = %d %q", code, out)
	}
	if code, _, _ := runSB("secret", "delete", "sec-1"); code != 0 {
		t.Fatalf("secret delete exit %d", code)
	}
	if got := svc.last(t).(*phronv1.DeleteWorkspaceSecretRequest); got.GetSecretId() != "sec-1" {
		t.Fatalf("secret delete request = %v", got)
	}

	// A missing or empty value file stops before any call.
	before := svc.count()
	if code, _, _ := runSB("secret", "create", "X", "--header", "H", "--domain", "d.example", "--value-file", filepath.Join(t.TempDir(), "absent")); code != 1 {
		t.Errorf("a missing value file = exit %d, want 1", code)
	}
	empty := filepath.Join(t.TempDir(), "empty")
	if err := os.WriteFile(empty, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if code, _, _ := runSB("secret", "create", "X", "--header", "H", "--domain", "d.example", "--value-file", empty); code != 2 {
		t.Errorf("an empty value file = exit %d, want 2", code)
	}
	if svc.count() != before {
		t.Errorf("a bad value file reached the API")
	}
}

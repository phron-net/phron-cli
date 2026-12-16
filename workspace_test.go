package main

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

// stubWorkspaces is the Workspace service for a test: it keeps the Workspaces it holds, records each request in order
// and refuses a name the Organization already has.
type stubWorkspaces struct {
	phronv1connect.UnimplementedWorkspaceServiceHandler

	mu         sync.Mutex
	workspaces []*phronv1.Workspace
	requests   []proto.Message

	// The cost reads: each month's lines and totals, the day lines of a Workspace range, and pageCap, the most
	// Workspaces a ListWorkspaceCosts page holds (0 for the requested size).
	costs    map[string][]*phronv1.WorkspaceMonthCost
	totals   map[string][]*phronv1.OrganizationCostTotal
	dayLines []*phronv1.WorkspaceCostLine
	pageCap  int
}

func (s *stubWorkspaces) record(req connect.AnyRequest, m proto.Message) error {
	if req.Header().Get("Authorization") != "Bearer tok" {
		return connect.NewError(connect.CodeUnauthenticated, errors.New("no bearer token"))
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.requests = append(s.requests, proto.Clone(m))
	return nil
}

// last returns the last request of type T the stub recorded.
func (s *stubWorkspaces) last(t *testing.T) proto.Message {
	t.Helper()
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.requests) == 0 {
		t.Fatal("no request reached the API")
	}
	return s.requests[len(s.requests)-1]
}

func (s *stubWorkspaces) find(id string) *phronv1.Workspace {
	for _, w := range s.workspaces {
		if w.GetId() == id {
			return w
		}
	}
	return nil
}

func (s *stubWorkspaces) ListWorkspaces(_ context.Context, req *connect.Request[phronv1.ListWorkspacesRequest]) (*connect.Response[phronv1.ListWorkspacesResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []*phronv1.Workspace
	for _, w := range s.workspaces {
		if req.Msg.GetExternalRef() == "" || w.GetExternalRef() == req.Msg.GetExternalRef() {
			out = append(out, proto.Clone(w).(*phronv1.Workspace))
		}
	}
	return connect.NewResponse(&phronv1.ListWorkspacesResponse{Workspaces: out}), nil
}

func (s *stubWorkspaces) CreateWorkspace(_ context.Context, req *connect.Request[phronv1.CreateWorkspaceRequest]) (*connect.Response[phronv1.CreateWorkspaceResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, w := range s.workspaces {
		if strings.EqualFold(w.GetName(), req.Msg.GetName()) {
			return nil, connect.NewError(connect.CodeAlreadyExists, errors.New("a Workspace with that name exists"))
		}
	}
	w := &phronv1.Workspace{
		Id:          "ws-" + req.Msg.GetName(),
		Name:        req.Msg.GetName(),
		Slug:        strings.ToLower(req.Msg.GetName()),
		ExternalRef: req.Msg.GetExternalRef(),
		State:       phronv1.WorkspaceState_WORKSPACE_STATE_ACTIVE,
	}
	s.workspaces = append(s.workspaces, w)
	return connect.NewResponse(&phronv1.CreateWorkspaceResponse{Workspace: proto.Clone(w).(*phronv1.Workspace)}), nil
}

func (s *stubWorkspaces) RenameWorkspace(_ context.Context, req *connect.Request[phronv1.RenameWorkspaceRequest]) (*connect.Response[phronv1.RenameWorkspaceResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	w := s.find(req.Msg.GetWorkspaceId())
	if w == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Workspace"))
	}
	if req.Msg.GetName() != "" {
		w.Name = req.Msg.GetName()
	}
	if req.Msg.ExternalRef != nil {
		w.ExternalRef = req.Msg.GetExternalRef()
	}
	return connect.NewResponse(&phronv1.RenameWorkspaceResponse{Workspace: proto.Clone(w).(*phronv1.Workspace)}), nil
}

func (s *stubWorkspaces) DeleteWorkspace(_ context.Context, req *connect.Request[phronv1.DeleteWorkspaceRequest]) (*connect.Response[phronv1.DeleteWorkspaceResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.find(req.Msg.GetWorkspaceId()) == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Workspace"))
	}
	return connect.NewResponse(&phronv1.DeleteWorkspaceResponse{WorkspaceId: req.Msg.GetWorkspaceId()}), nil
}

// setupWorkspaceAPI starts a stub Workspace service and its token endpoint, and points the environment at them.
func setupWorkspaceAPI(t *testing.T, svc *stubWorkspaces) {
	t.Helper()
	mux := http.NewServeMux()
	path, handler := phronv1connect.NewWorkspaceServiceHandler(svc)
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

// runWS runs the workspace command and returns its exit code, stdout and stderr.
func runWS(args ...string) (int, string, string) {
	var stdout, stderr bytes.Buffer
	code := runWorkspace(args, &stdout, &stderr)
	return code, stdout.String(), stderr.String()
}

// Each verb sends its request as the API defines it: the reference filter, the reference with a fresh request id,
// a rename that leaves an unset reference alone and clears it on an empty one, and the delete.
func TestWorkspaceVerbsMapToTheAPI(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-default", Name: "Default Workspace", IsDefault: true}}}
	setupWorkspaceAPI(t, svc)

	if code, _, errOut := runWS("create", "eu", "--external-ref", "cust-1"); code != 0 {
		t.Fatalf("create exit %d: %s", code, errOut)
	}
	created := svc.last(t).(*phronv1.CreateWorkspaceRequest)
	if created.GetName() != "eu" || created.GetExternalRef() != "cust-1" || len(created.GetRequestId()) != 36 {
		t.Fatalf("create request = %v", created)
	}

	if code, _, errOut := runWS("list", "--external-ref", "cust-1"); code != 0 {
		t.Fatalf("list exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.ListWorkspacesRequest).GetExternalRef(); got != "cust-1" {
		t.Fatalf("list filter = %q, want cust-1", got)
	}

	if code, _, errOut := runWS("rename", "ws-eu", "--name", "eu-west"); code != 0 {
		t.Fatalf("rename exit %d: %s", code, errOut)
	}
	renamed := svc.last(t).(*phronv1.RenameWorkspaceRequest)
	if renamed.GetName() != "eu-west" || renamed.ExternalRef != nil {
		t.Fatalf("rename of the name sent external_ref %v", renamed.ExternalRef)
	}

	if code, _, errOut := runWS("rename", "ws-eu", "--external-ref", ""); code != 0 {
		t.Fatalf("clear exit %d: %s", code, errOut)
	}
	cleared := svc.last(t).(*phronv1.RenameWorkspaceRequest)
	if cleared.ExternalRef == nil || cleared.GetExternalRef() != "" || cleared.GetName() != "" {
		t.Fatalf("clearing the reference sent %v", cleared)
	}

	if code, _, errOut := runWS("delete", "ws-eu"); code != 0 {
		t.Fatalf("delete exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.DeleteWorkspaceRequest).GetWorkspaceId(); got != "ws-eu" {
		t.Fatalf("delete id = %q", got)
	}
}

// The text output prints the same fields for create and rename; list prints a table with them.
func TestWorkspaceTextOutputNamesTheFields(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-default", Name: "Default Workspace", IsDefault: true}}}
	setupWorkspaceAPI(t, svc)

	code, out, errOut := runWS("create", "eu", "--external-ref", "cust-1")
	if code != 0 {
		t.Fatalf("create exit %d: %s", code, errOut)
	}
	for _, want := range []string{"id: ws-eu", "name: eu", "slug: eu", "external_ref: cust-1", "state: active", "is_default: false", "max_servers: 0", "max_vcpus: 0"} {
		if !strings.Contains(out, want+"\n") {
			t.Fatalf("create output lacks %q:\n%s", want, out)
		}
	}

	code, out, _ = runWS("list")
	if code != 0 {
		t.Fatalf("list exit %d", code)
	}
	if !strings.HasPrefix(out, "ID") || !strings.Contains(out, "ws-default") || !strings.Contains(out, "true") {
		t.Fatalf("list output:\n%s", out)
	}
}

// --output json prints the Workspace as the API describes it: protojson, which decodes back to the same Workspace.
func TestWorkspaceJSONOutputIsTheAPIsJSON(t *testing.T) {
	svc := &stubWorkspaces{}
	setupWorkspaceAPI(t, svc)

	code, out, errOut := runWS("create", "eu", "--output", "json")
	if code != 0 {
		t.Fatalf("create exit %d: %s", code, errOut)
	}
	var got phronv1.Workspace
	if err := protojson.Unmarshal([]byte(out), &got); err != nil {
		t.Fatalf("json: %v\n%s", err, out)
	}
	if got.GetName() != "eu" || got.GetId() != "ws-eu" {
		t.Fatalf("json Workspace = %v", &got)
	}
}

// A refusal is printed as the API words it, with exit status 1; a usage error exits 2 before any call.
func TestWorkspaceRefusalAndUsage(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-default", Name: "Default Workspace"}}}
	setupWorkspaceAPI(t, svc)

	code, _, errOut := runWS("create", "default workspace")
	if code != 1 || !strings.Contains(errOut, "a Workspace with that name exists") {
		t.Fatalf("duplicate name: exit %d, stderr %q", code, errOut)
	}
	for _, args := range [][]string{
		{},
		{"create"},
		{"rename", "ws-default"},
		{"delete"},
		{"list", "--output", "yaml"},
		{"fly"},
	} {
		if code, _, _ := runWS(args...); code != 2 {
			t.Fatalf("workspace %v: exit %d, want 2", args, code)
		}
	}
}

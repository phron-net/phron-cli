package main

import (
	"context"
	"errors"
	"strings"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// SuspendWorkspace, ResumeWorkspace and SetWorkspaceLimits on the stub: each records its request and changes the
// Workspace it holds, as the API does.

func (s *stubWorkspaces) SuspendWorkspace(_ context.Context, req *connect.Request[phronv1.SuspendWorkspaceRequest]) (*connect.Response[phronv1.SuspendWorkspaceResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	w := s.find(req.Msg.GetWorkspaceId())
	if w == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Workspace"))
	}
	w.State = phronv1.WorkspaceState_WORKSPACE_STATE_SUSPENDED
	return connect.NewResponse(&phronv1.SuspendWorkspaceResponse{Workspace: proto.Clone(w).(*phronv1.Workspace)}), nil
}

func (s *stubWorkspaces) ResumeWorkspace(_ context.Context, req *connect.Request[phronv1.ResumeWorkspaceRequest]) (*connect.Response[phronv1.ResumeWorkspaceResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	w := s.find(req.Msg.GetWorkspaceId())
	if w == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Workspace"))
	}
	w.State = phronv1.WorkspaceState_WORKSPACE_STATE_ACTIVE
	return connect.NewResponse(&phronv1.ResumeWorkspaceResponse{Workspace: proto.Clone(w).(*phronv1.Workspace)}), nil
}

func (s *stubWorkspaces) SetWorkspaceLimits(_ context.Context, req *connect.Request[phronv1.SetWorkspaceLimitsRequest]) (*connect.Response[phronv1.SetWorkspaceLimitsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	w := s.find(req.Msg.GetWorkspaceId())
	if w == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Workspace"))
	}
	w.MaxServers = req.Msg.GetMaxServers()
	w.MaxVcpus = req.Msg.GetMaxVcpus()
	return connect.NewResponse(&phronv1.SetWorkspaceLimitsResponse{Workspace: proto.Clone(w).(*phronv1.Workspace)}), nil
}

// Suspend and resume send the Workspace's id and answer the Workspace with its new state, as JSON or as text.
func TestWorkspaceSuspendAndResume(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-eu", Name: "eu", State: phronv1.WorkspaceState_WORKSPACE_STATE_ACTIVE}}}
	setupWorkspaceAPI(t, svc)

	code, out, errOut := runWS("suspend", "ws-eu", "--output", "json")
	if code != 0 {
		t.Fatalf("suspend exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.SuspendWorkspaceRequest).GetWorkspaceId(); got != "ws-eu" {
		t.Fatalf("suspend id = %q", got)
	}
	if !strings.Contains(out, "WORKSPACE_STATE_SUSPENDED") {
		t.Fatalf("suspend JSON lacks the state:\n%s", out)
	}
	var got phronv1.Workspace
	if err := protojson.Unmarshal([]byte(out), &got); err != nil || got.GetState() != phronv1.WorkspaceState_WORKSPACE_STATE_SUSPENDED {
		t.Fatalf("suspend JSON = %v, %v", &got, err)
	}

	code, out, errOut = runWS("resume", "ws-eu")
	if code != 0 {
		t.Fatalf("resume exit %d: %s", code, errOut)
	}
	if got := svc.last(t).(*phronv1.ResumeWorkspaceRequest).GetWorkspaceId(); got != "ws-eu" {
		t.Fatalf("resume id = %q", got)
	}
	if !strings.Contains(out, "state: active\n") {
		t.Fatalf("resume text lacks the state:\n%s", out)
	}
}

// limits sends both limits, and a flag that is left out keeps the Workspace's current value; 0 is no limit.
func TestWorkspaceLimitsKeepTheOtherLimit(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-eu", Name: "eu", MaxServers: 2, MaxVcpus: 16}}}
	setupWorkspaceAPI(t, svc)

	if code, _, errOut := runWS("limits", "ws-eu", "--max-servers", "5"); code != 0 {
		t.Fatalf("limits exit %d: %s", code, errOut)
	}
	set := svc.last(t).(*phronv1.SetWorkspaceLimitsRequest)
	if set.GetMaxServers() != 5 || set.GetMaxVcpus() != 16 {
		t.Fatalf("limits sent servers %d, vcpus %d; want 5 and the kept 16", set.GetMaxServers(), set.GetMaxVcpus())
	}

	code, out, errOut := runWS("limits", "ws-eu", "--max-vcpus", "0")
	if code != 0 {
		t.Fatalf("limits exit %d: %s", code, errOut)
	}
	set = svc.last(t).(*phronv1.SetWorkspaceLimitsRequest)
	if set.GetMaxServers() != 5 || set.GetMaxVcpus() != 0 {
		t.Fatalf("limits sent servers %d, vcpus %d; want the kept 5 and 0", set.GetMaxServers(), set.GetMaxVcpus())
	}
	if !strings.Contains(out, "max_servers: 5\n") || !strings.Contains(out, "max_vcpus: 0\n") {
		t.Fatalf("limits output:\n%s", out)
	}
}

// An unknown id is an error with exit status 1, and limits without a flag or with a bad value is a usage error.
func TestWorkspaceLimitsRefusalAndUsage(t *testing.T) {
	svc := &stubWorkspaces{workspaces: []*phronv1.Workspace{{Id: "ws-eu", Name: "eu"}}}
	setupWorkspaceAPI(t, svc)

	code, _, errOut := runWS("limits", "ws-nobody", "--max-servers", "1")
	if code != 1 || !strings.Contains(errOut, `no Workspace of your Organization has the id "ws-nobody"`) {
		t.Fatalf("unknown id: exit %d, stderr %q", code, errOut)
	}
	for _, args := range [][]string{
		{"limits", "ws-eu"},
		{"limits", "ws-eu", "--max-servers", "2147483648"},
		{"limits", "ws-eu", "--max-servers", "-1"},
		{"suspend"},
		{"resume", "ws-eu", "extra"},
	} {
		if code, _, _ := runWS(args...); code != 2 {
			t.Fatalf("workspace %v: exit %d, want 2", args, code)
		}
	}
}

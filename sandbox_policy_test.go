package main

import (
	"context"
	"strings"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/types/known/timestamppb"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

func (s *stubSandboxes) GetSandboxMetrics(_ context.Context, req *connect.Request[phronv1.GetSandboxMetricsRequest]) (*connect.Response[phronv1.GetSandboxMetricsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.GetSandboxMetricsResponse{Points: []*phronv1.SandboxMetricPoint{
		{Time: timestamppb.Now(), CpuPercent: 12.5, MemoryBytes: 1048576},
	}}), nil
}

func (s *stubSandboxes) SetSandboxStableName(_ context.Context, req *connect.Request[phronv1.SetSandboxStableNameRequest]) (*connect.Response[phronv1.SetSandboxStableNameResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.SetSandboxStableNameResponse{
		Sandbox:         &phronv1.Sandbox{StableName: &phronv1.SandboxStableName{Url: "https://my-agent.phronsandbox.com"}},
		StableNameToken: "name-token",
	}), nil
}

func (s *stubSandboxes) SetSandboxEgressPolicy(_ context.Context, req *connect.Request[phronv1.SetSandboxEgressPolicyRequest]) (*connect.Response[phronv1.SetSandboxEgressPolicyResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.SetSandboxEgressPolicyResponse{
		Sandbox: &phronv1.Sandbox{Id: req.Msg.GetSandboxId(), EgressPolicy: req.Msg.GetPolicy()},
	}), nil
}

func TestSandboxMetricsStableNameAndEgress(t *testing.T) {
	svc := &stubSandboxes{}
	setupSandboxAPI(t, svc)

	code, out, errOut := runSB("metrics", "sb-1", "--since", "30m")
	if code != 0 || !strings.Contains(out, "12.5") {
		t.Fatalf("metrics exit %d, %q, %q", code, out, errOut)
	}
	m := svc.last(t).(*phronv1.GetSandboxMetricsRequest)
	if got := m.GetEnd().AsTime().Sub(m.GetStart().AsTime()).Minutes(); got != 30 {
		t.Fatalf("metrics window = %v minutes", got)
	}

	code, out, errOut = runSB("stable-name", "sb-1", "my-agent", "--auth", "bearer-token")
	if code != 0 || !strings.Contains(out, "name-token") || !strings.Contains(out, "my-agent.phronsandbox.com") {
		t.Fatalf("stable-name exit %d, %q, %q", code, out, errOut)
	}

	code, out, errOut = runSB("egress", "sb-1", "--default", "deny", "--rule", "allow=api.example.com,443", "--rule", "deny=2001:db8::/32,1-1024", "--rule", "allow=any")
	if code != 0 || !strings.Contains(out, "egress: deny, 3 rules") {
		t.Fatalf("egress exit %d, %q, %q", code, out, errOut)
	}
	p := svc.last(t).(*phronv1.SetSandboxEgressPolicyRequest).GetPolicy()
	r := p.GetRules()
	if p.GetDefaultAction() != phronv1.EgressAction_EGRESS_ACTION_DENY || len(r) != 3 ||
		r[0].GetDomain() != "api.example.com" || r[0].GetPortFrom() != 443 || r[0].GetPortTo() != 443 ||
		r[1].GetCidr() != "2001:db8::/32" || r[1].GetPortTo() != 1024 ||
		r[2].Destination != nil || r[2].PortFrom != nil {
		t.Fatalf("egress policy = %v", p)
	}

	before := svc.count()
	for _, args := range [][]string{
		{"metrics", "sb-1", "--since", "-1h"},
		{"stable-name", "sb-1", "x"},
		{"stable-name", "sb-1", "x", "--auth", "api-key", "--rotate-token"},
		{"egress", "sb-1"},
		{"egress", "sb-1", "--default", "deny", "--rule", "allow=a.com,0"},
		{"egress", "sb-1", "--default", "deny", "--rule", "permit=a.com"},
	} {
		if code, _, _ := runSB(args...); code != 2 {
			t.Errorf("%v = exit %d, want 2", args, code)
		}
	}
	if svc.count() != before {
		t.Fatal("a usage error reached the API")
	}
}

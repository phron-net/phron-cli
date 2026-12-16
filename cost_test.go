package main

import (
	"bytes"
	"context"
	"errors"
	"strconv"
	"strings"
	"testing"
	"time"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/types/known/timestamppb"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// ListWorkspaceCosts on the stub: one page of the month's lines, pageCap Workspaces a page, the token the index of the
// next line. The rating instant is fixed, and the month is complete.
func (s *stubWorkspaces) ListWorkspaceCosts(_ context.Context, req *connect.Request[phronv1.ListWorkspaceCostsRequest]) (*connect.Response[phronv1.ListWorkspaceCostsResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	month := req.Msg.GetMonth()
	all := s.costs[month]
	start := 0
	if tok := req.Msg.GetPageToken(); tok != "" {
		n, err := strconv.Atoi(tok)
		if err != nil {
			return nil, connect.NewError(connect.CodeInvalidArgument, errors.New("a page_token not from this call"))
		}
		start = n
	}
	size := 1000
	if s.pageCap > 0 {
		size = s.pageCap
	}
	end := start + size
	res := &phronv1.ListWorkspaceCostsResponse{
		Month:         month,
		RatedThrough:  timestamppb.New(time.Date(2026, 12, 16, 9, 0, 0, 0, time.UTC)),
		MonthComplete: false,
		Totals:        s.totals[month],
	}
	if end < len(all) {
		res.NextPageToken = strconv.Itoa(end)
	} else {
		end = len(all)
	}
	if start > end {
		start = end
	}
	res.Workspaces = all[start:end]
	return connect.NewResponse(res), nil
}

// GetWorkspaceCost on the stub: the day lines whose date is in the range, both days included.
func (s *stubWorkspaces) GetWorkspaceCost(_ context.Context, req *connect.Request[phronv1.GetWorkspaceCostRequest]) (*connect.Response[phronv1.GetWorkspaceCostResponse], error) {
	if err := s.record(req, req.Msg); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	var lines []*phronv1.WorkspaceCostLine
	for _, l := range s.dayLines {
		if l.GetDate() >= req.Msg.GetFromDate() && l.GetDate() <= req.Msg.GetToDate() {
			lines = append(lines, l)
		}
	}
	return connect.NewResponse(&phronv1.GetWorkspaceCostResponse{
		WorkspaceId: req.Msg.GetWorkspaceId(),
		FromDate:    req.Msg.GetFromDate(),
		ToDate:      req.Msg.GetToDate(),
		Lines:       lines,
	}), nil
}

// runCostCmd runs the cost command and returns its exit code, stdout and stderr.
func runCostCmd(args ...string) (int, string, string) {
	var stdout, stderr bytes.Buffer
	code := runCost(args, &stdout, &stderr)
	return code, stdout.String(), stderr.String()
}

// costStub is a stub with October's and November's lines: two Workspaces in November (one deleted), with the
// Organization's totals.
func costStub(pageCap int) *stubWorkspaces {
	return &stubWorkspaces{
		pageCap: pageCap,
		costs: map[string][]*phronv1.WorkspaceMonthCost{
			"2026-11": {
				{
					WorkspaceId: "ws-default", Name: "Default Workspace", Currency: "EUR", Amount: "12.34", Discount: "0.00", PromotionalCredit: "0.00",
					Services: []*phronv1.WorkspaceServiceCost{
						{Service: phronv1.CostService_COST_SERVICE_SERVERS, Amount: "10.00", Discount: "0.00", PromotionalCredit: "0.00"},
						{Service: phronv1.CostService_COST_SERVICE_OBJECT_STORAGE, Amount: "2.34", Discount: "0.00", PromotionalCredit: "0.00", Provisional: true},
					},
				},
				{
					WorkspaceId: "ws-2", Name: "eu", ExternalRef: "cust-1", Deleted: true, Currency: "EUR", Amount: "5.00", Discount: "0.00", PromotionalCredit: "1.00",
					Services: []*phronv1.WorkspaceServiceCost{
						{Service: phronv1.CostService_COST_SERVICE_SERVERS, Amount: "5.00", Discount: "0.00", PromotionalCredit: "1.00"},
					},
				},
			},
		},
		totals: map[string][]*phronv1.OrganizationCostTotal{
			"2026-11": {{Currency: "EUR", Amount: "17.34", Discount: "0.00", PromotionalCredit: "1.00"}},
		},
	}
}

// cost month reads every page and, with --output json, answers the whole month in one message: the lines of every
// page, the totals, and no next_page_token.
func TestCostMonthReadsEveryPage(t *testing.T) {
	svc := costStub(1)
	setupWorkspaceAPI(t, svc)

	code, out, errOut := runCostCmd("month", "2026-11", "--output", "json")
	if code != 0 {
		t.Fatalf("cost month exit %d: %s", code, errOut)
	}
	pages := 0
	svc.mu.Lock()
	for _, r := range svc.requests {
		if _, ok := r.(*phronv1.ListWorkspaceCostsRequest); ok {
			pages++
		}
	}
	svc.mu.Unlock()
	if pages != 2 {
		t.Fatalf("requests for the month = %d, want 2 (one Workspace line a page)", pages)
	}
	var got phronv1.ListWorkspaceCostsResponse
	if err := protojson.Unmarshal([]byte(out), &got); err != nil {
		t.Fatalf("json: %v\n%s", err, out)
	}
	if len(got.GetWorkspaces()) != 2 || got.GetNextPageToken() != "" || got.GetMonth() != "2026-11" {
		t.Fatalf("month JSON = %v", &got)
	}
	if got.GetTotals()[0].GetAmount() != "17.34" || got.GetWorkspaces()[1].GetExternalRef() != "cust-1" {
		t.Fatalf("month JSON lost a total or a reference: %v", &got)
	}
}

// The text output prints the rating instant, the completeness, the totals, and one line per Workspace and Service.
func TestCostMonthTextOutput(t *testing.T) {
	setupWorkspaceAPI(t, costStub(0))

	code, out, errOut := runCostCmd("month", "2026-11")
	if code != 0 {
		t.Fatalf("cost month exit %d: %s", code, errOut)
	}
	for _, want := range []string{
		"month: 2026-11\n", "rated_through: 2026-12-16T09:00:00Z\n", "month_complete: false\n",
		"17.34", "ws-default", "cust-1", "object_storage",
	} {
		if !strings.Contains(out, want) {
			t.Fatalf("month text lacks %q:\n%s", want, out)
		}
	}
}

// cost workspace sends the range and prints the lines; a date that is not written YYYY-MM-DD is a usage error.
func TestCostWorkspaceRange(t *testing.T) {
	svc := costStub(0)
	svc.dayLines = []*phronv1.WorkspaceCostLine{
		{Date: "2026-11-01", Service: phronv1.CostService_COST_SERVICE_SERVERS, Currency: "EUR", Amount: "0.40", Discount: "0.00", PromotionalCredit: "0.00"},
		{Date: "2026-11-02", Service: phronv1.CostService_COST_SERVICE_SERVERS, Currency: "EUR", Amount: "0.41", Discount: "0.00", PromotionalCredit: "0.00", Provisional: true},
		{Date: "2026-12-01", Service: phronv1.CostService_COST_SERVICE_SERVERS, Currency: "EUR", Amount: "9.99", Discount: "0.00", PromotionalCredit: "0.00"},
	}
	setupWorkspaceAPI(t, svc)

	code, out, errOut := runCostCmd("workspace", "ws-default", "--from", "2026-11-01", "--to", "2026-11-30")
	if code != 0 {
		t.Fatalf("cost workspace exit %d: %s", code, errOut)
	}
	req := svc.last(t).(*phronv1.GetWorkspaceCostRequest)
	if req.GetWorkspaceId() != "ws-default" || req.GetFromDate() != "2026-11-01" || req.GetToDate() != "2026-11-30" {
		t.Fatalf("cost workspace request = %v", req)
	}
	if !strings.Contains(out, "newest_usage_missing: false\n") || !strings.Contains(out, "2026-11-02") || strings.Contains(out, "2026-12-01") {
		t.Fatalf("cost workspace output:\n%s", out)
	}
	if !strings.Contains(out, "true") {
		t.Fatalf("the provisional line is not marked:\n%s", out)
	}

	code, _, _ = runCostCmd("workspace", "ws-default", "--from", "2026-11", "--to", "2026-11-30")
	if code != 2 {
		t.Fatalf("a short --from: exit %d, want 2", code)
	}
	if code, _, _ := runCostCmd("month", "2026-13"); code != 2 {
		t.Fatalf("month 2026-13: exit %d, want 2", code)
	}
}

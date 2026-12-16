package main

import (
	"context"
	"fmt"
	"io"
	"regexp"
	"strings"
	"text/tabwriter"
	"time"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

const costUsage = `phron cost: what the Workspaces of your Organization cost, for an invoice run

Usage:
  phron cost month YYYY-MM [--output text|json]
  phron cost workspace ID --from YYYY-MM-DD --to YYYY-MM-DD [--output text|json]

month reads what every Workspace cost in one UTC calendar month, one line per Workspace and
currency, deleted Workspaces included, through every page of the list. The totals add up the
lines. Invoice once month_complete is true: until then the amounts can still change, and a
provisional line can change.

workspace reads one Workspace's cost per UTC day and Service from --from to --to (both days
included, at most 366 days). A line with provisional true is usage not yet final.

Amounts are before tax, as decimals, in the currency of the billing account that paid.
--output json prints the API's own JSON; for month, every page is in the one message.
Exit status: 0 on success, 1 on a refusal or an error, 2 on a usage error.
`

var (
	monthPattern = regexp.MustCompile(`^\d{4}-(0[1-9]|1[0-2])$`)
	datePattern  = regexp.MustCompile(`^\d{4}-\d{2}-\d{2}$`)
)

// costPageSize is the most Workspaces one ListWorkspaceCosts page reads: the API's maximum.
const costPageSize = 1000

// runCost is the cost command; it returns the process exit code.
func runCost(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, costUsage)
		return 2
	}
	switch args[0] {
	case "month":
		return runCostMonth(args[1:], stdout, stderr)
	case "workspace":
		return runCostWorkspace(args[1:], stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, costUsage)
		return 0
	}
	fmt.Fprintf(stderr, "phron cost: unknown command %q\n\n%s", args[0], costUsage)
	return 2
}

func runCostMonth(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("cost month", "phron cost month YYYY-MM [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	month := operands[0]
	if !monthPattern.MatchString(month) {
		return usageFail(stderr, fmt.Sprintf("the month must be written YYYY-MM, not %q", month))
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	all, err := listAllWorkspaceCosts(ctx, s.workspaces, month)
	if err != nil {
		return fail(stderr, err)
	}
	if *output == "json" {
		return printProto(stdout, stderr, all)
	}
	return printMonthCosts(stdout, stderr, all)
}

// listAllWorkspaceCosts reads every page of the month's costs and joins them into one answer: the first page's rating
// instant, completeness and totals, and the Workspace lines of every page. A page token the API repeats would never
// end, so it is an error.
func listAllWorkspaceCosts(ctx context.Context, svc phronv1connect.WorkspaceServiceClient, month string) (*phronv1.ListWorkspaceCostsResponse, error) {
	out := &phronv1.ListWorkspaceCostsResponse{Month: month}
	seen := map[string]bool{}
	token := ""
	for page := 0; ; page++ {
		res, err := svc.ListWorkspaceCosts(ctx, connect.NewRequest(&phronv1.ListWorkspaceCostsRequest{
			Month:     month,
			PageSize:  costPageSize,
			PageToken: token,
		}))
		if err != nil {
			return nil, apiError(err)
		}
		if page == 0 {
			out.RatedThrough = res.Msg.GetRatedThrough()
			out.MonthComplete = res.Msg.GetMonthComplete()
			out.Totals = res.Msg.GetTotals()
		}
		out.Workspaces = append(out.Workspaces, res.Msg.GetWorkspaces()...)
		next := res.Msg.GetNextPageToken()
		if next == "" {
			return out, nil
		}
		if seen[next] {
			return nil, fmt.Errorf("the API repeated a page token for %s; the cost list cannot be read to its end", month)
		}
		seen[next] = true
		token = next
	}
}

// printMonthCosts prints the month as text: the instant it is rated through and whether it is complete, the totals
// per currency, one line per Workspace and currency, and the amounts of each Workspace per Service.
func printMonthCosts(stdout, stderr io.Writer, res *phronv1.ListWorkspaceCostsResponse) int {
	ratedThrough := "-"
	if ts := res.GetRatedThrough(); ts != nil {
		ratedThrough = ts.AsTime().UTC().Format(time.RFC3339)
	}
	fmt.Fprintf(stdout, "month: %s\nrated_through: %s\nmonth_complete: %t\n\n", res.GetMonth(), ratedThrough, res.GetMonthComplete())

	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "CURRENCY\tAMOUNT\tDISCOUNT\tPROMOTIONAL_CREDIT")
	for _, t := range res.GetTotals() {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\n", t.GetCurrency(), t.GetAmount(), t.GetDiscount(), t.GetPromotionalCredit())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}

	fmt.Fprintln(stdout)
	tw = tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "WORKSPACE_ID\tNAME\tEXTERNAL_REF\tDELETED\tCURRENCY\tAMOUNT\tDISCOUNT\tPROMOTIONAL_CREDIT\tPROVISIONAL")
	for _, w := range res.GetWorkspaces() {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%t\t%s\t%s\t%s\t%s\t%t\n", w.GetWorkspaceId(), w.GetName(), dashIfEmpty(w.GetExternalRef()),
			w.GetDeleted(), w.GetCurrency(), w.GetAmount(), w.GetDiscount(), w.GetPromotionalCredit(), w.GetProvisional())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}

	fmt.Fprintln(stdout)
	tw = tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "WORKSPACE_ID\tSERVICE\tAMOUNT\tDISCOUNT\tPROMOTIONAL_CREDIT\tPROVISIONAL")
	for _, w := range res.GetWorkspaces() {
		for _, sv := range w.GetServices() {
			fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%s\t%t\n", w.GetWorkspaceId(), costServiceWord(sv.GetService()), sv.GetAmount(),
				sv.GetDiscount(), sv.GetPromotionalCredit(), sv.GetProvisional())
		}
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runCostWorkspace(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("cost workspace", "phron cost workspace ID --from YYYY-MM-DD --to YYYY-MM-DD [--output text|json]", stderr)
	from := fs.String("from", "", "the first UTC day, written YYYY-MM-DD")
	to := fs.String("to", "", "the last UTC day, written YYYY-MM-DD, included")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if !datePattern.MatchString(*from) {
		return usageFail(stderr, fmt.Sprintf("--from must be a date written YYYY-MM-DD, not %q", *from))
	}
	if !datePattern.MatchString(*to) {
		return usageFail(stderr, fmt.Sprintf("--to must be a date written YYYY-MM-DD, not %q", *to))
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	s, err := signIn(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.workspaces.GetWorkspaceCost(ctx, connect.NewRequest(&phronv1.GetWorkspaceCostRequest{
		WorkspaceId: operands[0],
		FromDate:    *from,
		ToDate:      *to,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	fmt.Fprintf(stdout, "workspace: %s\nfrom: %s\nto: %s\nnewest_usage_missing: %t\n\n",
		res.Msg.GetWorkspaceId(), res.Msg.GetFromDate(), res.Msg.GetToDate(), res.Msg.GetNewestUsageMissing())
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "DATE\tSERVICE\tCURRENCY\tAMOUNT\tDISCOUNT\tPROMOTIONAL_CREDIT\tPROVISIONAL")
	for _, l := range res.Msg.GetLines() {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%s\t%s\t%t\n", l.GetDate(), costServiceWord(l.GetService()), l.GetCurrency(),
			l.GetAmount(), l.GetDiscount(), l.GetPromotionalCredit(), l.GetProvisional())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

// costServiceWord is a cost Service as a word: "servers", "object_storage".
func costServiceWord(s phronv1.CostService) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "COST_SERVICE_"))
}

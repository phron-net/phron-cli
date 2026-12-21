package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"strconv"
	"strings"
	"text/tabwriter"
	"time"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/types/known/timestamppb"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// runSandboxMetrics prints a Sandbox's use of CPU, memory and network, one line per minute.
func runSandboxMetrics(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox metrics", "phron sandbox metrics ID [--since DURATION] [--output text|json]", stderr)
	since := fs.Duration("since", time.Hour, "how far back to read, such as 30m or 24h; at most 168h")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *since <= 0 {
		return usageFail(stderr, "--since must be a positive duration")
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	now := time.Now()
	res, err := c.GetSandboxMetrics(ctx, connect.NewRequest(&phronv1.GetSandboxMetricsRequest{
		SandboxId: operands[0], Start: timestamppb.New(now.Add(-*since)), End: timestamppb.New(now),
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "TIME\tCPU_PERCENT\tMEMORY_BYTES\tNETWORK_IN_BYTES\tNETWORK_OUT_BYTES")
	for _, p := range res.Msg.GetPoints() {
		in, out := "-", "-"
		if p.GetNetworkMeasured() {
			in, out = strconv.FormatInt(p.GetNetworkInBytes(), 10), strconv.FormatInt(p.GetNetworkOutBytes(), 10)
		}
		fmt.Fprintf(tw, "%s\t%.1f\t%d\t%s\t%s\n", p.GetTime().AsTime().UTC().Format(time.RFC3339), p.GetCpuPercent(), p.GetMemoryBytes(), in, out)
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

// runSandboxStableName gives a Sandbox its stable name, or changes how a request to the name is checked.
func runSandboxStableName(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox stable-name", "phron sandbox stable-name ID NAME --auth bearer-token|api-key [--rotate-token] [--output text|json]", stderr)
	auth := fs.String("auth", "", "bearer-token or api-key: how a request to the name is checked; required")
	rotate := fs.Bool("rotate-token", false, "replace the name's bearer token; the old one stops working at once")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	var mode phronv1.StableNameAuth
	switch *auth {
	case "bearer-token":
		mode = phronv1.StableNameAuth_STABLE_NAME_AUTH_BEARER_TOKEN
	case "api-key":
		mode = phronv1.StableNameAuth_STABLE_NAME_AUTH_API_KEY
	default:
		return usageFail(stderr, "--auth is bearer-token or api-key")
	}
	if *rotate && mode != phronv1.StableNameAuth_STABLE_NAME_AUTH_BEARER_TOKEN {
		return usageFail(stderr, "--rotate-token applies to --auth bearer-token only")
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.SetSandboxStableName(ctx, connect.NewRequest(&phronv1.SetSandboxStableNameRequest{
		SandboxId: operands[0], Name: operands[1], Auth: mode, RotateToken: *rotate,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	fmt.Fprintf(stdout, "url: %s\n", res.Msg.GetSandbox().GetStableName().GetUrl())
	if tok := res.Msg.GetStableNameToken(); tok != "" {
		fmt.Fprintf(stdout, "stable_name_token (send it as Authorization: Bearer): %s\n", tok)
	}
	return 0
}

// parseEgressAction reads "allow" or "deny"; ok is false for any other word.
func parseEgressAction(s string) (phronv1.EgressAction, bool) {
	switch s {
	case "allow":
		return phronv1.EgressAction_EGRESS_ACTION_ALLOW, true
	case "deny":
		return phronv1.EgressAction_EGRESS_ACTION_DENY, true
	}
	return phronv1.EgressAction_EGRESS_ACTION_UNSPECIFIED, false
}

func egressActionWord(a phronv1.EgressAction) string {
	return strings.ToLower(strings.TrimPrefix(a.String(), "EGRESS_ACTION_"))
}

// parseEgressRule reads one --rule, ACTION=DESTINATION[,PORT[-PORT]]. The destination is a domain, a wildcard, an
// address block in CIDR form (it has a "/"), or "any". The ports follow a comma, as an IPv6 block holds colons.
func parseEgressRule(s string) (*phronv1.EgressRule, error) {
	bad := errors.New("--rule is ACTION=DESTINATION[,PORT[-PORT]] with ACTION allow or deny, not " + strconv.Quote(s))
	word, rest, ok := strings.Cut(s, "=")
	action, known := parseEgressAction(word)
	if !ok || !known {
		return nil, bad
	}
	dest, ports, hasPorts := strings.Cut(rest, ",")
	if dest == "" {
		return nil, bad
	}
	rule := &phronv1.EgressRule{Action: action}
	switch {
	case dest == "any":
	case strings.Contains(dest, "/"):
		rule.Destination = &phronv1.EgressRule_Cidr{Cidr: dest}
	default:
		rule.Destination = &phronv1.EgressRule_Domain{Domain: dest}
	}
	if !hasPorts {
		return rule, nil
	}
	first, last, isRange := strings.Cut(ports, "-")
	if !isRange {
		last = first
	}
	from, err1 := strconv.ParseUint(first, 10, 16)
	to, err2 := strconv.ParseUint(last, 10, 16)
	if err1 != nil || err2 != nil || from == 0 || to < from {
		return nil, bad
	}
	f, t := int32(from), int32(to)
	rule.PortFrom, rule.PortTo = &f, &t
	return rule, nil
}

// runSandboxEgress replaces a Sandbox's egress policy as a whole.
func runSandboxEgress(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox egress", "phron sandbox egress ID --default allow|deny [--rule ACTION=DESTINATION[,PORT[-PORT]] ...] [--output text|json]", stderr)
	def := fs.String("default", "", "allow or deny: what happens to a connection no rule matches; required")
	var rules stringList
	fs.Var(&rules, "rule", "a rule, such as allow=api.example.com,443 or deny=192.0.2.0/24; repeat in the order they are read")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 1)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	action, ok := parseEgressAction(*def)
	if !ok {
		return usageFail(stderr, "--default is allow or deny")
	}
	policy := &phronv1.SandboxEgressPolicy{DefaultAction: action}
	for _, raw := range rules {
		rule, err := parseEgressRule(raw)
		if err != nil {
			return usageFail(stderr, err.Error())
		}
		policy.Rules = append(policy.Rules, rule)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return fail(stderr, err)
	}
	res, err := c.SetSandboxEgressPolicy(ctx, connect.NewRequest(&phronv1.SetSandboxEgressPolicyRequest{SandboxId: operands[0], Policy: policy}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printSandbox(stdout, stderr, *output, res.Msg.GetSandbox())
}

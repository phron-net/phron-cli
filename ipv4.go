package main

import (
	"context"
	"fmt"
	"io"
	"net/netip"
	"strings"
	"text/tabwriter"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

const ipv4Usage = `phron ipv4: buy, list, attach, detach, name and delete the IPv4 Addresses of your Organization

Usage:
  phron ipv4 list [--workspace ID] [--output text|json]
  phron ipv4 create LOCATION [--workspace ID] [--output text|json]
  phron ipv4 get ADDRESS [--output text|json]
  phron ipv4 attach ADDRESS SERVER [--output text|json]
  phron ipv4 detach ADDRESS [--output text|json]
  phron ipv4 reverse-dns ADDRESS [<name> | --remove] [--output text|json]
  phron ipv4 delete ADDRESS [--output text|json]

An IPv4 Address is held by a Workspace in one Location and billed for every hour it is held,
attached or not. While it is attached to a Server it is that Server's IPv4 address.
ADDRESS is the address in dotted form (203.0.113.10) or its ID; "phron ipv4 list" shows both.
LOCATION is the Location's id, as ListServerLocations of the API returns it. SERVER is the Server's id or its name.

create buys an address in LOCATION for the Workspace given by --workspace (the default Workspace
when it is left out). A refusal (no address free in the Location, the Organization's limit on
addresses, a suspended Workspace) is printed as the API words it, and nothing is bought.
attach puts the address on a Server of the same Workspace and Location, and detach takes it off
and keeps it. The Server takes an attached address at its next restart. The first address
attached to a Server is its main IPv4.
reverse-dns shows the address's reverse DNS name (PTR record) without a name, sets it with a name,
and removes it with --remove: with no name set, the provider's default name applies. A new name can
take a few minutes to show everywhere.
delete deletes the address for good: it cannot be got back, and Phron may give it to another
customer. An attached address is refused until it is detached.

--output json prints the API's own JSON for a script; text prints the fields one per line
(list prints a table). The API client and the endpoint come from the environment (see "phron help").
Exit status: 0 on success, 1 on a refusal or an error, 2 on a usage error.
`

// runIPv4 is the ipv4 command; it returns the process exit code.
func runIPv4(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, ipv4Usage)
		return 2
	}
	switch args[0] {
	case "list":
		return runIPv4List(args[1:], stdout, stderr)
	case "create":
		return runIPv4Create(args[1:], stdout, stderr)
	case "get":
		return runIPv4Get(args[1:], stdout, stderr)
	case "attach":
		return runIPv4Attach(args[1:], stdout, stderr)
	case "detach":
		return runIPv4Detach(args[1:], stdout, stderr)
	case "reverse-dns":
		return runIPv4ReverseDNS(args[1:], stdout, stderr)
	case "delete":
		return runIPv4Delete(args[1:], stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, ipv4Usage)
		return 0
	}
	fmt.Fprintf(stderr, "phron ipv4: unknown command %q\n\n%s", args[0], ipv4Usage)
	return 2
}

// findIPv4 resolves an ADDRESS operand: an address in dotted form is looked up in the list, anything else is an ID.
func (s *apiSession) findIPv4(ctx context.Context, ref string) (*phronv1.Ipv4Address, error) {
	if _, err := netip.ParseAddr(ref); err != nil {
		res, err := s.servers.GetIpv4Address(ctx, connect.NewRequest(&phronv1.GetIpv4AddressRequest{Ipv4AddressId: ref}))
		if err != nil {
			return nil, apiError(err)
		}
		return res.Msg.GetIpv4Address(), nil
	}
	res, err := s.servers.ListIpv4Addresses(ctx, connect.NewRequest(&phronv1.ListIpv4AddressesRequest{}))
	if err != nil {
		return nil, apiError(err)
	}
	for _, a := range res.Msg.GetIpv4Addresses() {
		if a.GetAddress() == ref {
			return a, nil
		}
	}
	return nil, fmt.Errorf("no IPv4 Address %s in your Organization", ref)
}

func runIPv4List(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 list", "phron ipv4 list [--workspace ID] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "only this Workspace's addresses")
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
	res, err := s.servers.ListIpv4Addresses(ctx, connect.NewRequest(&phronv1.ListIpv4AddressesRequest{WorkspaceId: *workspace}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "ID\tADDRESS\tLOCATION\tWORKSPACE\tSERVER\tMAIN\tSTATE\tREVERSE_DNS")
	for _, a := range res.Msg.GetIpv4Addresses() {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s\t%s\t%t\t%s\t%s\n", a.GetId(), a.GetAddress(), a.GetLocation(), a.GetWorkspaceId(),
			dashIfEmpty(a.GetServerId()), a.GetMain(), ipv4StateWord(a.GetState()), a.GetReverseDns())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runIPv4Create(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 create", "phron ipv4 create LOCATION [--workspace ID] [--output text|json]", stderr)
	workspace := fs.String("workspace", "", "the Workspace that holds the address (the default Workspace when left out)")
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
	res, err := s.servers.CreateIpv4Address(ctx, connect.NewRequest(&phronv1.CreateIpv4AddressRequest{
		Location:    operands[0],
		WorkspaceId: *workspace,
		RequestId:   requestID,
	}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printIPv4(stdout, stderr, *output, res.Msg.GetIpv4Address())
}

func runIPv4Get(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 get", "phron ipv4 get ADDRESS [--output text|json]", stderr)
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
	a, err := s.findIPv4(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	return printIPv4(stdout, stderr, *output, a)
}

func runIPv4Attach(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 attach", "phron ipv4 attach ADDRESS SERVER [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 2)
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
	a, err := s.findIPv4(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	srv, err := s.findServer(ctx, operands[1])
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.servers.AttachIpv4Address(ctx, connect.NewRequest(&phronv1.AttachIpv4AddressRequest{Ipv4AddressId: a.GetId(), ServerId: srv.GetId()}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printIPv4(stdout, stderr, *output, res.Msg.GetIpv4Address())
}

func runIPv4Detach(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 detach", "phron ipv4 detach ADDRESS [--output text|json]", stderr)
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
	a, err := s.findIPv4(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	res, err := s.servers.DetachIpv4Address(ctx, connect.NewRequest(&phronv1.DetachIpv4AddressRequest{Ipv4AddressId: a.GetId()}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	return printIPv4(stdout, stderr, *output, res.Msg.GetIpv4Address())
}

func runIPv4ReverseDNS(args []string, stdout, stderr io.Writer) int {
	const usage = "phron ipv4 reverse-dns ADDRESS [<name> | --remove] [--output text|json]"
	fs := newFlagSet("ipv4 reverse-dns", usage, stderr)
	remove := fs.Bool("remove", false, "remove the name: the provider's default name then applies")
	output := outputFlag(fs)
	operands, err := collectOperands(fs, args)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if len(operands) < 1 || len(operands) > 2 {
		return usageFail(stderr, "usage: "+usage)
	}
	if *remove && len(operands) == 2 {
		return usageFail(stderr, "--remove takes no name; usage: "+usage)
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
	a, err := s.findIPv4(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	var name *string
	switch {
	case *remove:
		empty := ""
		name = &empty
	case len(operands) == 2:
		name = &operands[1]
	}
	if name != nil {
		res, err := s.servers.SetIpv4AddressReverseDns(ctx, connect.NewRequest(&phronv1.SetIpv4AddressReverseDnsRequest{Ipv4AddressId: a.GetId(), ReverseDns: *name}))
		if err != nil {
			return fail(stderr, apiError(err))
		}
		a = res.Msg.GetIpv4Address()
	}
	if *output == "json" {
		return printIPv4(stdout, stderr, *output, a)
	}
	if a.GetReverseDns() == "" {
		fmt.Fprintf(stdout, "%s: no reverse DNS name set: the provider's default name applies\n", a.GetAddress())
	} else {
		fmt.Fprintf(stdout, "%s: reverse DNS name %s\n", a.GetAddress(), a.GetReverseDns())
	}
	if name != nil {
		fmt.Fprintln(stdout, "(a new name can take a few minutes to show everywhere, since resolvers cache answers)")
	}
	return 0
}

func runIPv4Delete(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("ipv4 delete", "phron ipv4 delete ADDRESS [--output text|json]", stderr)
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
	a, err := s.findIPv4(ctx, operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	if _, err := s.servers.DeleteIpv4Address(ctx, connect.NewRequest(&phronv1.DeleteIpv4AddressRequest{Ipv4AddressId: a.GetId()})); err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, &phronv1.DeleteIpv4AddressResponse{Ipv4AddressId: a.GetId()})
	}
	fmt.Fprintf(stdout, "deleted %s (%s); it cannot be got back\n", a.GetAddress(), a.GetId())
	return 0
}

// printIPv4 prints one address: the API's JSON with --output json, else its fields one per line.
func printIPv4(stdout, stderr io.Writer, output string, a *phronv1.Ipv4Address) int {
	if output == "json" {
		return printProto(stdout, stderr, a)
	}
	fmt.Fprintf(stdout, "id: %s\naddress: %s\nlocation: %s\nworkspace_id: %s\nserver_id: %s\nmain: %t\nstate: %s\nreverse_dns: %s\n",
		a.GetId(), a.GetAddress(), a.GetLocation(), a.GetWorkspaceId(), dashIfEmpty(a.GetServerId()), a.GetMain(),
		ipv4StateWord(a.GetState()), a.GetReverseDns())
	return 0
}

// ipv4StateWord is an address state as a word: "held", "retired".
func ipv4StateWord(s phronv1.Ipv4AddressState) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "IPV4_ADDRESS_STATE_"))
}

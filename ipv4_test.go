package main

import (
	"bytes"
	"context"
	"errors"
	"strings"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/encoding/protojson"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

const testAddrID = "0193bbbb-0000-0000-0000-000000000001"

// heldAddress is an address of the default Workspace in fsn1, held and not attached.
func heldAddress() *phronv1.Ipv4Address {
	return &phronv1.Ipv4Address{
		Id:          testAddrID,
		WorkspaceId: "ws-default",
		Location:    "fsn1",
		Address:     "203.0.113.10",
		ReverseDns:  "static-203-0-113-10.ipv4.example.net",
		State:       phronv1.Ipv4AddressState_IPV4_ADDRESS_STATE_HELD,
	}
}

func (s *stubServers) ipv4Find(id string) *phronv1.Ipv4Address {
	for _, a := range s.ipv4 {
		if a.GetId() == id {
			return a
		}
	}
	return nil
}

func (s *stubServers) ListIpv4Addresses(_ context.Context, req *connect.Request[phronv1.ListIpv4AddressesRequest]) (*connect.Response[phronv1.ListIpv4AddressesResponse], error) {
	if err := s.enter(req, "ListIpv4Addresses"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return connect.NewResponse(&phronv1.ListIpv4AddressesResponse{Ipv4Addresses: s.ipv4}), nil
}

func (s *stubServers) GetIpv4Address(_ context.Context, req *connect.Request[phronv1.GetIpv4AddressRequest]) (*connect.Response[phronv1.GetIpv4AddressResponse], error) {
	if err := s.enter(req, "GetIpv4Address"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.ipv4Find(req.Msg.GetIpv4AddressId())
	if a == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such IPv4 Address"))
	}
	return connect.NewResponse(&phronv1.GetIpv4AddressResponse{Ipv4Address: a}), nil
}

func (s *stubServers) CreateIpv4Address(_ context.Context, req *connect.Request[phronv1.CreateIpv4AddressRequest]) (*connect.Response[phronv1.CreateIpv4AddressResponse], error) {
	if err := s.enter(req, "CreateIpv4Address"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := heldAddress()
	a.Id = "0193bbbb-0000-0000-0000-000000000002"
	a.Address = "203.0.113.11"
	a.Location = req.Msg.GetLocation()
	s.ipv4 = append(s.ipv4, a)
	return connect.NewResponse(&phronv1.CreateIpv4AddressResponse{Ipv4Address: a}), nil
}

func (s *stubServers) AttachIpv4Address(_ context.Context, req *connect.Request[phronv1.AttachIpv4AddressRequest]) (*connect.Response[phronv1.AttachIpv4AddressResponse], error) {
	if err := s.enter(req, "AttachIpv4Address"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.ipv4Find(req.Msg.GetIpv4AddressId())
	if a == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such IPv4 Address"))
	}
	a.ServerId = req.Msg.GetServerId()
	a.Main = true
	return connect.NewResponse(&phronv1.AttachIpv4AddressResponse{Ipv4Address: a}), nil
}

func (s *stubServers) DetachIpv4Address(_ context.Context, req *connect.Request[phronv1.DetachIpv4AddressRequest]) (*connect.Response[phronv1.DetachIpv4AddressResponse], error) {
	if err := s.enter(req, "DetachIpv4Address"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.ipv4Find(req.Msg.GetIpv4AddressId())
	if a == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such IPv4 Address"))
	}
	a.ServerId = ""
	a.Main = false
	return connect.NewResponse(&phronv1.DetachIpv4AddressResponse{Ipv4Address: a}), nil
}

func (s *stubServers) SetIpv4AddressReverseDns(_ context.Context, req *connect.Request[phronv1.SetIpv4AddressReverseDnsRequest]) (*connect.Response[phronv1.SetIpv4AddressReverseDnsResponse], error) {
	if err := s.enter(req, "SetIpv4AddressReverseDns"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.ipv4Find(req.Msg.GetIpv4AddressId())
	if a == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such IPv4 Address"))
	}
	s.reverseDNSNames = append(s.reverseDNSNames, req.Msg.GetReverseDns())
	a.ReverseDns = req.Msg.GetReverseDns()
	if a.ReverseDns == "" {
		a.ReverseDns = "static-203-0-113-10.ipv4.example.net"
	}
	return connect.NewResponse(&phronv1.SetIpv4AddressReverseDnsResponse{Ipv4Address: a}), nil
}

func (s *stubServers) DeleteIpv4Address(_ context.Context, req *connect.Request[phronv1.DeleteIpv4AddressRequest]) (*connect.Response[phronv1.DeleteIpv4AddressResponse], error) {
	if err := s.enter(req, "DeleteIpv4Address"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.ipv4Find(req.Msg.GetIpv4AddressId())
	if a == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such IPv4 Address"))
	}
	if a.GetServerId() != "" {
		return nil, connect.NewError(connect.CodeFailedPrecondition, errors.New("This address is attached. Detach it first."))
	}
	return connect.NewResponse(&phronv1.DeleteIpv4AddressResponse{Ipv4AddressId: a.GetId()}), nil
}

func runIPv4Test(args ...string) (string, int) {
	var stdout, stderr bytes.Buffer
	code := runIPv4(args, &stdout, &stderr)
	return stdout.String() + stderr.String(), code
}

// An address is attached by its dotted form and a Server's name, shown, detached and deleted; each call is made once.
func TestIPv4AttachDetachDelete(t *testing.T) {
	svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
	svc.ipv4 = []*phronv1.Ipv4Address{heldAddress()}

	out, code := runIPv4Test("attach", "203.0.113.10", "web")
	if code != 0 || !strings.Contains(out, "server_id: "+testServerID) || !strings.Contains(out, "main: true") {
		t.Fatalf("attach: exit %d, %q", code, out)
	}
	out, code = runIPv4Test("get", testAddrID, "--output", "json")
	var got phronv1.Ipv4Address
	if err := protojson.Unmarshal([]byte(out), &got); code != 0 || err != nil || got.GetServerId() != testServerID {
		t.Fatalf("get json: exit %d, %q, %v", code, out, err)
	}
	out, code = runIPv4Test("detach", "203.0.113.10")
	if code != 0 || !strings.Contains(out, "server_id: -") {
		t.Fatalf("detach: exit %d, %q", code, out)
	}
	out, code = runIPv4Test("delete", "203.0.113.10")
	if code != 0 || !strings.Contains(out, "cannot be got back") {
		t.Fatalf("delete: exit %d, %q", code, out)
	}
	want := "ListIpv4Addresses | ListServers | AttachIpv4Address | GetIpv4Address | ListIpv4Addresses | DetachIpv4Address | ListIpv4Addresses | DeleteIpv4Address"
	if calls := strings.Join(svc.callLog(), " | "); calls != want {
		t.Fatalf("calls %q, want %q", calls, want)
	}
}

// A delete the API refuses (attached) prints the API's sentence and exits 1.
func TestIPv4DeleteRefusalIsPrinted(t *testing.T) {
	svc := setupAPI(t)
	attached := heldAddress()
	attached.ServerId = testServerID
	svc.ipv4 = []*phronv1.Ipv4Address{attached}
	out, code := runIPv4Test("delete", testAddrID)
	if code != 1 || !strings.Contains(out, "Detach it first.") {
		t.Fatalf("exit %d, %q", code, out)
	}
}

// reverse-dns shows the name without one, sets it, and restores the generic name with --remove.
func TestIPv4ReverseDNS(t *testing.T) {
	svc := setupAPI(t)
	svc.ipv4 = []*phronv1.Ipv4Address{heldAddress()}
	out, code := runIPv4Test("reverse-dns", testAddrID)
	if code != 0 || !strings.Contains(out, "reverse DNS name static-203-0-113-10.ipv4.example.net") {
		t.Fatalf("show: exit %d, %q", code, out)
	}
	out, code = runIPv4Test("reverse-dns", "203.0.113.10", "mail.example.com")
	if code != 0 || !strings.Contains(out, "reverse DNS name mail.example.com") {
		t.Fatalf("set: exit %d, %q", code, out)
	}
	out, code = runIPv4Test("reverse-dns", testAddrID, "--remove")
	if code != 0 || !strings.Contains(out, "static-203-0-113-10.ipv4.example.net") {
		t.Fatalf("remove: exit %d, %q", code, out)
	}
	if want := []string{"mail.example.com", ""}; strings.Join(svc.reverseDNSNames, "|") != strings.Join(want, "|") {
		t.Fatalf("names sent %q, want %q", svc.reverseDNSNames, want)
	}
}

// create buys in the Location and prints the address; a refusal prints the API's words and buys nothing.
func TestIPv4CreateAndRefusal(t *testing.T) {
	svc := setupAPI(t)
	out, code := runIPv4Test("create", "fsn1")
	if code != 0 || !strings.Contains(out, "address: 203.0.113.11") || !strings.Contains(out, "location: fsn1") {
		t.Fatalf("create: exit %d, %q", code, out)
	}
	svc.refuse["CreateIpv4Address"] = connect.NewError(connect.CodeResourceExhausted, errors.New("No IPv4 address is free in this Location right now."))
	out, code = runIPv4Test("create", "hel1")
	if code != 1 || !strings.Contains(out, "No IPv4 address is free in this Location right now.") || len(svc.ipv4) != 1 {
		t.Fatalf("refusal: exit %d, %q, %d held", code, out, len(svc.ipv4))
	}
}

func TestIPv4UsageErrors(t *testing.T) {
	for _, args := range [][]string{
		{}, {"nosuch"}, {"create"}, {"create", "fsn1", "extra"}, {"attach", "203.0.113.10"},
		{"reverse-dns"}, {"reverse-dns", "203.0.113.10", "a.example.com", "b.example.com"},
		{"reverse-dns", "203.0.113.10", "a.example.com", "--remove"}, {"list", "--output", "yaml"},
	} {
		var stdout, stderr bytes.Buffer
		if code := runIPv4(args, &stdout, &stderr); code != 2 {
			t.Fatalf("%v: exit %d, want 2 (stderr %q)", args, code, stderr.String())
		}
	}
}

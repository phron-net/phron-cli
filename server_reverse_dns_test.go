package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"strings"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

func (s *stubServers) SetServerIpv6ReverseDns(_ context.Context, req *connect.Request[phronv1.SetServerIpv6ReverseDnsRequest]) (*connect.Response[phronv1.SetServerIpv6ReverseDnsResponse], error) {
	if err := s.enter(req, "SetServerIpv6ReverseDns"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.reverseDNSNames = append(s.reverseDNSNames, req.Msg.GetReverseDns())
	for _, srv := range s.servers {
		if srv.GetId() == req.Msg.GetServerId() {
			// As the API stores it: one trailing dot removed.
			srv.Ipv6ReverseDns = strings.TrimSuffix(req.Msg.GetReverseDns(), ".")
			return connect.NewResponse(&phronv1.SetServerIpv6ReverseDnsResponse{Server: proto.Clone(srv).(*phronv1.Server)}), nil
		}
	}
	return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Server"))
}

func TestReverseDNSSetShowRemove(t *testing.T) {
	svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
	run := func(args ...string) (string, int) {
		var stdout, stderr bytes.Buffer
		code := runServer(append([]string{"reverse-dns"}, args...), nil, &stdout, &stderr)
		return stdout.String() + stderr.String(), code
	}

	out, code := run("web")
	if code != 0 || !strings.Contains(out, "no IPv6 reverse DNS name") {
		t.Fatalf("show with none: exit %d, %q", code, out)
	}
	out, code = run("web", "mail.example.com.")
	if code != 0 || !strings.Contains(out, "IPv6 reverse DNS name mail.example.com\n") {
		t.Fatalf("set: exit %d, %q", code, out)
	}
	out, code = run("web", "--output", "json")
	var got reverseDNSResult
	if err := json.Unmarshal([]byte(out), &got); code != 0 || err != nil || got.ReverseDNS != "mail.example.com" || got.Server != testServerID {
		t.Fatalf("show json: exit %d, %q, %v", code, out, err)
	}
	out, code = run("web", "--remove")
	if code != 0 || !strings.Contains(out, "no IPv6 reverse DNS name") {
		t.Fatalf("remove: exit %d, %q", code, out)
	}
	if want := []string{"mail.example.com.", ""}; strings.Join(svc.reverseDNSNames, "|") != strings.Join(want, "|") {
		t.Fatalf("names sent %q, want %q", svc.reverseDNSNames, want)
	}
	want := "ListServers | GetServer | ListServers | SetServerIpv6ReverseDns | ListServers | GetServer | ListServers | SetServerIpv6ReverseDns"
	if got := strings.Join(svc.callLog(), " | "); got != want {
		t.Fatalf("calls %q, want %q", got, want)
	}
}

func TestReverseDNSRefusalIsPrinted(t *testing.T) {
	svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
	svc.refuse["SetServerIpv6ReverseDns"] = connect.NewError(connect.CodeInvalidArgument, errors.New("That is not a host name."))
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"reverse-dns", "web", "1.2.3.4"}, nil, &stdout, &stderr); code != 1 || !strings.Contains(stderr.String(), "That is not a host name.") {
		t.Fatalf("exit %d, stderr %q", code, stderr.String())
	}
}

func TestReverseDNSUsageErrors(t *testing.T) {
	for _, args := range [][]string{
		{"reverse-dns"}, {"reverse-dns", "web", "a.example.com", "b.example.com"}, {"reverse-dns", "web", "a.example.com", "--remove"},
		{"reverse-dns", "web", "--output", "yaml"},
	} {
		var stdout, stderr bytes.Buffer
		if code := runServer(args, nil, &stdout, &stderr); code != 2 {
			t.Fatalf("%v: exit %d, want 2", args, code)
		}
	}
}

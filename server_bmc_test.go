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

// bmcOf sets the virtual BMC of the Server id and returns a copy of the Server.
func (s *stubServers) bmcOf(id string, on bool) *phronv1.Server {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, srv := range s.servers {
		if srv.GetId() == id {
			srv.Bmc = &phronv1.ServerBmc{Enabled: on}
			if on {
				srv.Bmc.Address = "https://" + id + ".bmc.phron.net/redfish/v1/"
				srv.Bmc.Username = "admin"
			}
			return proto.Clone(srv).(*phronv1.Server)
		}
	}
	return nil
}

func (s *stubServers) GetServer(_ context.Context, req *connect.Request[phronv1.GetServerRequest]) (*connect.Response[phronv1.GetServerResponse], error) {
	if err := s.enter(req, "GetServer"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, srv := range s.servers {
		if srv.GetId() == req.Msg.GetServerId() {
			return connect.NewResponse(&phronv1.GetServerResponse{Server: proto.Clone(srv).(*phronv1.Server)}), nil
		}
	}
	return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Server"))
}

func (s *stubServers) EnableServerBmc(_ context.Context, req *connect.Request[phronv1.EnableServerBmcRequest]) (*connect.Response[phronv1.EnableServerBmcResponse], error) {
	if err := s.enter(req, "EnableServerBmc"); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.EnableServerBmcResponse{Server: s.bmcOf(req.Msg.GetServerId(), true), Password: "pw-once"}), nil
}

func (s *stubServers) RotateServerBmcCredential(_ context.Context, req *connect.Request[phronv1.RotateServerBmcCredentialRequest]) (*connect.Response[phronv1.RotateServerBmcCredentialResponse], error) {
	if err := s.enter(req, "RotateServerBmcCredential"); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.RotateServerBmcCredentialResponse{Server: s.bmcOf(req.Msg.GetServerId(), true), Password: "pw-new"}), nil
}

func (s *stubServers) DisableServerBmc(_ context.Context, req *connect.Request[phronv1.DisableServerBmcRequest]) (*connect.Response[phronv1.DisableServerBmcResponse], error) {
	if err := s.enter(req, "DisableServerBmc"); err != nil {
		return nil, err
	}
	return connect.NewResponse(&phronv1.DisableServerBmcResponse{Server: s.bmcOf(req.Msg.GetServerId(), false)}), nil
}

func TestBMCVerbsMapToTheAPI(t *testing.T) {
	cases := []struct {
		args  []string
		calls []string
		want  []string
	}{
		{[]string{"bmc", "enable", "web"}, []string{"ListServers", "EnableServerBmc"}, []string{"virtual BMC on", "bmc.phron.net/redfish/v1/", "password: pw-once"}},
		{[]string{"bmc", "rotate", "web"}, []string{"ListServers", "RotateServerBmcCredential"}, []string{"password: pw-new"}},
		{[]string{"bmc", "disable", "web"}, []string{"ListServers", "DisableServerBmc"}, []string{"virtual BMC off"}},
		{[]string{"bmc", "show", "web"}, []string{"ListServers", "GetServer"}, []string{"virtual BMC off"}},
	}
	for _, c := range cases {
		t.Run(strings.Join(c.args, " "), func(t *testing.T) {
			svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
			var stdout, stderr bytes.Buffer
			if code := runServer(c.args, nil, &stdout, &stderr); code != 0 {
				t.Fatalf("exit %d (stderr %q)", code, stderr.String())
			}
			if got := svc.callLog(); strings.Join(got, " | ") != strings.Join(c.calls, " | ") {
				t.Fatalf("calls %v, want %v", got, c.calls)
			}
			for _, w := range c.want {
				if !strings.Contains(stdout.String(), w) {
					t.Fatalf("stdout %q lacks %q", stdout.String(), w)
				}
			}
		})
	}
}

func TestBMCShowNeverPrintsAPassword(t *testing.T) {
	svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
	svc.bmcOf(testServerID, true)
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"bmc", "show", "web", "--output", "json"}, nil, &stdout, &stderr); code != 0 {
		t.Fatalf("exit %d (stderr %q)", code, stderr.String())
	}
	var got bmcResult
	if err := json.Unmarshal(stdout.Bytes(), &got); err != nil {
		t.Fatalf("json: %v (%q)", err, stdout.String())
	}
	if !got.Enabled || got.Username != "admin" || got.Password != "" || got.Server != testServerID {
		t.Fatalf("got %+v", got)
	}
}

func TestBMCUsageErrors(t *testing.T) {
	for _, args := range [][]string{{"bmc"}, {"bmc", "reset", "web"}, {"bmc", "show"}, {"bmc", "show", "web", "--output", "yaml"}} {
		var stdout, stderr bytes.Buffer
		if code := runServer(args, nil, &stdout, &stderr); code != 2 {
			t.Fatalf("%v: exit %d, want 2", args, code)
		}
	}
}

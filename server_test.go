package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
	"github.com/phron-net/api/gen/zonhoren/phron/v1/phronv1connect"
)

const (
	testServerID = "0193aaaa-0000-0000-0000-000000000001"
	testOtherID  = "0193aaaa-0000-0000-0000-000000000002"
)

// stubServers is the Server service for a test. It records each call in order,
// refuses the calls named in refuse, and answers with the Servers it holds.
type stubServers struct {
	phronv1connect.UnimplementedServerServiceHandler

	mu      sync.Mutex
	servers []*phronv1.Server
	calls   []string
	refuse  map[string]error
	// reverseDNSNames are the names SetServerIpv6ReverseDns was called with, in order.
	reverseDNSNames []string
	// ipv4 are the IPv4 Addresses the stub holds (ipv4_test.go).
	ipv4 []*phronv1.Ipv4Address
}

// enter checks the sign-in, records the call and returns the refusal set for it.
func (s *stubServers) enter(req connect.AnyRequest, call string) error {
	if req.Header().Get("Authorization") != "Bearer tok" {
		return connect.NewError(connect.CodeUnauthenticated, errors.New("no bearer token"))
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.calls = append(s.calls, call)
	return s.refuse[strings.Fields(call)[0]]
}

// set moves the Server id to a state and power, and returns a copy of it.
func (s *stubServers) set(id string, state phronv1.ServerState, power phronv1.ServerPower) *phronv1.Server {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, srv := range s.servers {
		if srv.GetId() == id {
			srv.State = state
			srv.Power = power
			return proto.Clone(srv).(*phronv1.Server)
		}
	}
	return nil
}

func (s *stubServers) ListServers(_ context.Context, req *connect.Request[phronv1.ListServersRequest]) (*connect.Response[phronv1.ListServersResponse], error) {
	if err := s.enter(req, "ListServers"); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	out := make([]*phronv1.Server, 0, len(s.servers))
	for _, srv := range s.servers {
		out = append(out, proto.Clone(srv).(*phronv1.Server))
	}
	return connect.NewResponse(&phronv1.ListServersResponse{Servers: out}), nil
}

func (s *stubServers) StartServer(_ context.Context, req *connect.Request[phronv1.StartServerRequest]) (*connect.Response[phronv1.StartServerResponse], error) {
	if err := s.enter(req, "StartServer"); err != nil {
		return nil, err
	}
	srv := s.set(req.Msg.GetServerId(), phronv1.ServerState_SERVER_STATE_RUNNING, phronv1.ServerPower_SERVER_POWER_STARTING)
	if srv == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Server"))
	}
	return connect.NewResponse(&phronv1.StartServerResponse{Server: srv}), nil
}

func (s *stubServers) StopServer(_ context.Context, req *connect.Request[phronv1.StopServerRequest]) (*connect.Response[phronv1.StopServerResponse], error) {
	if err := s.enter(req, "StopServer force="+boolWord(req.Msg.GetForce())); err != nil {
		return nil, err
	}
	srv := s.set(req.Msg.GetServerId(), phronv1.ServerState_SERVER_STATE_STOPPED, phronv1.ServerPower_SERVER_POWER_STOPPED)
	if srv == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Server"))
	}
	return connect.NewResponse(&phronv1.StopServerResponse{Server: srv}), nil
}

func (s *stubServers) RebootServer(_ context.Context, req *connect.Request[phronv1.RebootServerRequest]) (*connect.Response[phronv1.RebootServerResponse], error) {
	if err := s.enter(req, "RebootServer"); err != nil {
		return nil, err
	}
	srv := s.set(req.Msg.GetServerId(), phronv1.ServerState_SERVER_STATE_RUNNING, phronv1.ServerPower_SERVER_POWER_RUNNING)
	if srv == nil {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such Server"))
	}
	return connect.NewResponse(&phronv1.RebootServerResponse{Server: srv}), nil
}

// callLog is the calls the stub received, in order.
func (s *stubServers) callLog() []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return append([]string(nil), s.calls...)
}

func boolWord(b bool) string {
	if b {
		return "true"
	}
	return "false"
}

// setupAPI starts the stub API and its token endpoint, and points the
// environment at them, as a customer's shell would.
func setupAPI(t *testing.T, servers ...*phronv1.Server) *stubServers {
	t.Helper()
	svc := &stubServers{servers: servers, refuse: map[string]error{}}
	mux := http.NewServeMux()
	path, handler := phronv1connect.NewServerServiceHandler(svc)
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
	return svc
}

func testServer(id, name string, state phronv1.ServerState) *phronv1.Server {
	return &phronv1.Server{Id: id, Name: name, State: state, SshAddress: "2001:db8::2"}
}

func TestPowerVerbsMapToTheAPI(t *testing.T) {
	cases := []struct {
		name  string
		args  []string
		calls []string
		code  int
	}{
		{"start by name", []string{"start", "web"}, []string{"ListServers", "StartServer"}, 0},
		{"start by id", []string{"start", testServerID}, []string{"ListServers", "StartServer"}, 0},
		{"stop is graceful", []string{"stop", "web"}, []string{"ListServers", "StopServer force=false"}, 0},
		{"stop --force before the operand", []string{"stop", "--force", "web"}, []string{"ListServers", "StopServer force=true"}, 0},
		{"stop --force after the operand", []string{"stop", "web", "--force"}, []string{"ListServers", "StopServer force=true"}, 0},
		{"restart is a soft reboot", []string{"restart", "web"}, []string{"ListServers", "RebootServer"}, 0},
		{"restart --force is a hard reboot", []string{"restart", "web", "--force"}, []string{"ListServers", "StopServer force=true", "StartServer"}, 0},
		{"restart --force refuses a stopped Server", []string{"restart", "db", "--force"}, []string{"ListServers"}, 1},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			svc := setupAPI(t,
				testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING),
				testServer(testOtherID, "db", phronv1.ServerState_SERVER_STATE_STOPPED),
			)
			var stdout, stderr bytes.Buffer
			code := runServer(c.args, nil, &stdout, &stderr)
			if code != c.code {
				t.Fatalf("exit %d, want %d (stderr %q)", code, c.code, stderr.String())
			}
			got := svc.callLog()
			if strings.Join(got, " | ") != strings.Join(c.calls, " | ") {
				t.Fatalf("calls %v, want %v", got, c.calls)
			}
		})
	}
}

func TestPowerTextOutputNamesTheServerAndItsState(t *testing.T) {
	setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING))
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"stop", "web"}, nil, &stdout, &stderr); code != 0 {
		t.Fatalf("exit %d: %s", code, stderr.String())
	}
	want := "web (" + testServerID + "): stopped, power stopped\n"
	if stdout.String() != want {
		t.Fatalf("stdout %q, want %q", stdout.String(), want)
	}
}

func TestPowerJSONOutputIsTheServer(t *testing.T) {
	setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_STOPPED))
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"start", "web", "--output", "json"}, nil, &stdout, &stderr); code != 0 {
		t.Fatalf("exit %d: %s", code, stderr.String())
	}
	var out map[string]any
	if err := json.Unmarshal(stdout.Bytes(), &out); err != nil {
		t.Fatalf("stdout is not JSON: %v\n%s", err, stdout.String())
	}
	if out["id"] != testServerID || out["state"] != "SERVER_STATE_RUNNING" {
		t.Fatalf("json %v", out)
	}
}

// A refusal is the API's sentence, and the exit status is not zero.
func TestRefusalIsPrintedAsTheAPIWordsIt(t *testing.T) {
	svc := setupAPI(t, testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_STOPPED))
	const sentence = "The balance is used up. Add credit to start this Server."
	svc.refuse["StartServer"] = connect.NewError(connect.CodeFailedPrecondition, errors.New(sentence))
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"start", "web"}, nil, &stdout, &stderr); code != 1 {
		t.Fatalf("exit %d, want 1", code)
	}
	if want := "phron: " + sentence + "\n"; stderr.String() != want {
		t.Fatalf("stderr %q, want %q", stderr.String(), want)
	}
	if stdout.Len() != 0 {
		t.Fatalf("stdout %q, want nothing", stdout.String())
	}
}

func TestUnknownAndAmbiguousServers(t *testing.T) {
	setupAPI(t,
		testServer(testServerID, "web", phronv1.ServerState_SERVER_STATE_RUNNING),
		testServer(testOtherID, "web", phronv1.ServerState_SERVER_STATE_RUNNING),
	)
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"stop", "nope"}, nil, &stdout, &stderr); code != 1 ||
		!strings.Contains(stderr.String(), `no Server with the id or the name "nope"`) {
		t.Fatalf("unknown: exit %d, stderr %q", code, stderr.String())
	}
	stderr.Reset()
	if code := runServer([]string{"stop", "web"}, nil, &stdout, &stderr); code != 1 ||
		!strings.Contains(stderr.String(), "use the Server's id") {
		t.Fatalf("ambiguous: exit %d, stderr %q", code, stderr.String())
	}
}

func TestPickServerPrefersAnIDOverAName(t *testing.T) {
	servers := []*phronv1.Server{
		{Id: "web", Name: "first"},
		{Id: "other", Name: "web"},
	}
	got, err := pickServer(servers, "web")
	if err != nil || got.GetName() != "first" {
		t.Fatalf("got %v, %v; want the Server whose id is web", got, err)
	}
	got, err = pickServer(servers, "other")
	if err != nil || got.GetId() != "other" {
		t.Fatalf("got %v, %v; want the Server whose id is other", got, err)
	}
}

func TestUsageErrorsExitWithTwo(t *testing.T) {
	cases := [][]string{
		{},
		{"start"},
		{"stop", "a", "b"},
		{"start", "web", "--force"},
		{"start", "web", "--output", "yaml"},
		{"start", "web", "--grace-period", "30"},
		{"bogus"},
	}
	for _, args := range cases {
		var stdout, stderr bytes.Buffer
		if code := runServer(args, nil, &stdout, &stderr); code != 2 {
			t.Errorf("runServer(%q) = %d, want 2 (stderr %q)", args, code, stderr.String())
		}
	}
}

// The help text names Phron's verbs and never the engine underneath. The
// engine's names are split in the source so that this public file does not
// print them.
func TestHelpNamesNoEngine(t *testing.T) {
	var stdout, stderr bytes.Buffer
	if code := runServer([]string{"help"}, nil, &stdout, &stderr); code != 0 {
		t.Fatalf("exit %d", code)
	}
	engine := []string{"kube" + "virt", "virt" + "ctl"}
	for _, text := range []string{stdout.String(), usage} {
		lower := strings.ToLower(text)
		for _, name := range engine {
			if strings.Contains(lower, name) {
				t.Fatalf("help names the engine:\n%s", text)
			}
		}
	}
	if !strings.Contains(stdout.String(), "phron server start") {
		t.Fatalf("help lacks the power verbs:\n%s", stdout.String())
	}
}

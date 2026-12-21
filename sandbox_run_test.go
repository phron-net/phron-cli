package main

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"connectrpc.com/connect"
	"google.golang.org/protobuf/proto"

	fspb "github.com/phron-net/phron-cli/internal/envd/filesystem"
	fsconnect "github.com/phron-net/phron-cli/internal/envd/filesystem/filesystemconnect"
	procpb "github.com/phron-net/phron-cli/internal/envd/process"
	procconnect "github.com/phron-net/phron-cli/internal/envd/process/processconnect"
)

// envdFake is a Sandbox's own services for a test: the process and filesystem services and the /files route, on one
// local server. Every call must carry the access token the API gave (token-123), as the real services require.
type envdFake struct {
	mu       sync.Mutex
	starts   []*procpb.StartRequest
	fsCalls  []string
	files    map[string]string
	exitCode int32
}

func (f *envdFake) record(call string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.fsCalls = append(f.fsCalls, call)
}

func (f *envdFake) calls() []string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]string(nil), f.fsCalls...)
}

func checkEnvdToken(h http.Header) error {
	if h.Get("X-Access-Token") != "token-123" {
		return connect.NewError(connect.CodeUnauthenticated, errors.New("no access token"))
	}
	return nil
}

// envdProcess is the process service of the fake.
type envdProcess struct {
	procconnect.UnimplementedProcessHandler
	f *envdFake
}

func (p envdProcess) Start(_ context.Context, req *connect.Request[procpb.StartRequest], stream *connect.ServerStream[procpb.StartResponse]) error {
	if err := checkEnvdToken(req.Header()); err != nil {
		return err
	}
	p.f.mu.Lock()
	p.f.starts = append(p.f.starts, proto.Clone(req.Msg).(*procpb.StartRequest))
	exit := p.f.exitCode
	p.f.mu.Unlock()
	events := []*procpb.ProcessEvent{
		{Event: &procpb.ProcessEvent_Start{Start: &procpb.ProcessEvent_StartEvent{Pid: 42}}},
		{Event: &procpb.ProcessEvent_Data{Data: &procpb.ProcessEvent_DataEvent{Output: &procpb.ProcessEvent_DataEvent_Stdout{Stdout: []byte("hello\n")}}}},
		{Event: &procpb.ProcessEvent_Data{Data: &procpb.ProcessEvent_DataEvent{Output: &procpb.ProcessEvent_DataEvent_Stderr{Stderr: []byte("warn\n")}}}},
		{Event: &procpb.ProcessEvent_End{End: &procpb.ProcessEvent_EndEvent{ExitCode: exit, Exited: true, Status: "exit status"}}},
	}
	for _, ev := range events {
		if err := stream.Send(&procpb.StartResponse{Event: ev}); err != nil {
			return err
		}
	}
	return nil
}

// envdFilesystem is the filesystem service of the fake: one file, a.txt, in /home/user.
type envdFilesystem struct {
	fsconnect.UnimplementedFilesystemHandler
	f *envdFake
}

var fakeEntry = &fspb.EntryInfo{Name: "a.txt", Type: fspb.FileType_FILE_TYPE_FILE, Path: "/home/user/a.txt", Size: 6, Permissions: "-rw-r--r--"}

func (s envdFilesystem) ListDir(_ context.Context, req *connect.Request[fspb.ListDirRequest]) (*connect.Response[fspb.ListDirResponse], error) {
	if err := checkEnvdToken(req.Header()); err != nil {
		return nil, err
	}
	s.f.record("ls " + req.Msg.GetPath())
	return connect.NewResponse(&fspb.ListDirResponse{Entries: []*fspb.EntryInfo{fakeEntry}}), nil
}

func (s envdFilesystem) Stat(_ context.Context, req *connect.Request[fspb.StatRequest]) (*connect.Response[fspb.StatResponse], error) {
	if err := checkEnvdToken(req.Header()); err != nil {
		return nil, err
	}
	if req.Msg.GetPath() != fakeEntry.GetPath() {
		return nil, connect.NewError(connect.CodeNotFound, errors.New("no such file or directory"))
	}
	return connect.NewResponse(&fspb.StatResponse{Entry: fakeEntry}), nil
}

func (s envdFilesystem) MakeDir(_ context.Context, req *connect.Request[fspb.MakeDirRequest]) (*connect.Response[fspb.MakeDirResponse], error) {
	if err := checkEnvdToken(req.Header()); err != nil {
		return nil, err
	}
	s.f.record("mkdir " + req.Msg.GetPath())
	return connect.NewResponse(&fspb.MakeDirResponse{}), nil
}

func (s envdFilesystem) Move(_ context.Context, req *connect.Request[fspb.MoveRequest]) (*connect.Response[fspb.MoveResponse], error) {
	if err := checkEnvdToken(req.Header()); err != nil {
		return nil, err
	}
	s.f.record("mv " + req.Msg.GetSource() + " " + req.Msg.GetDestination())
	return connect.NewResponse(&fspb.MoveResponse{}), nil
}

func (s envdFilesystem) Remove(_ context.Context, req *connect.Request[fspb.RemoveRequest]) (*connect.Response[fspb.RemoveResponse], error) {
	if err := checkEnvdToken(req.Header()); err != nil {
		return nil, err
	}
	s.f.record("rm " + req.Msg.GetPath())
	return connect.NewResponse(&fspb.RemoveResponse{}), nil
}

func (s envdFilesystem) WatchDir(_ context.Context, req *connect.Request[fspb.WatchDirRequest], stream *connect.ServerStream[fspb.WatchDirResponse]) error {
	if err := checkEnvdToken(req.Header()); err != nil {
		return err
	}
	events := []*fspb.WatchDirResponse{
		{Event: &fspb.WatchDirResponse_Start{Start: &fspb.WatchDirResponse_StartEvent{}}},
		{Event: &fspb.WatchDirResponse_Filesystem{Filesystem: &fspb.FilesystemEvent{Name: "a.txt", Type: fspb.EventType_EVENT_TYPE_CREATE}}},
	}
	for _, ev := range events {
		if err := stream.Send(ev); err != nil {
			return err
		}
	}
	return nil
}

// setupEnvd starts the fake's services and points every Sandbox's own address at it, for the rest of the test.
func setupEnvd(t *testing.T, f *envdFake) {
	t.Helper()
	if f.files == nil {
		f.files = map[string]string{"/home/user/a.txt": "hello\n"}
	}
	mux := http.NewServeMux()
	procPath, procHandler := procconnect.NewProcessHandler(envdProcess{f: f})
	mux.Handle(procPath, procHandler)
	fsPath, fsHandler := fsconnect.NewFilesystemHandler(envdFilesystem{f: f})
	mux.Handle(fsPath, fsHandler)
	mux.HandleFunc("/files", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("X-Access-Token") != "token-123" {
			http.Error(w, "no access token", http.StatusUnauthorized)
			return
		}
		path := r.URL.Query().Get("path")
		switch r.Method {
		case http.MethodGet:
			content, ok := f.fileContent(path)
			if !ok {
				http.Error(w, "file not found", http.StatusNotFound)
				return
			}
			_, _ = io.WriteString(w, content)
		case http.MethodPost:
			body, err := io.ReadAll(r.Body)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			f.putFile(path, string(body))
			_, _ = io.WriteString(w, `[{"path":"`+path+`","name":"`+filepath.Base(path)+`","type":"file"}]`)
		default:
			http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		}
	})
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	old := sandboxServicesURL
	sandboxServicesURL = func(string) string { return srv.URL }
	t.Cleanup(func() { sandboxServicesURL = old })
}

func (f *envdFake) fileContent(path string) (string, bool) {
	f.mu.Lock()
	defer f.mu.Unlock()
	c, ok := f.files[path]
	return c, ok
}

func (f *envdFake) putFile(path, content string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.files[path] = content
}

// Exec sends the command, its working directory and its variables, streams the output to the right stream, and exits
// with the command's own status; the start carries no stdin.
func TestExecStreamsOutputAndExitsWithTheCommandsStatus(t *testing.T) {
	api := &stubSandboxes{}
	setupSandboxAPI(t, api)
	f := &envdFake{exitCode: 3}
	setupEnvd(t, f)

	code, out, errOut := runSB("exec", "sb-1", "--cwd", "/work", "--env", "A=1", "--", "sh", "-c", "echo hi")
	if code != 3 {
		t.Fatalf("exec exit = %d (stderr %q), want the command's 3", code, errOut)
	}
	if out != "hello\n" || errOut != "warn\n" {
		t.Fatalf("exec printed stdout %q and stderr %q", out, errOut)
	}
	if len(f.starts) != 1 {
		t.Fatalf("starts = %d, want 1", len(f.starts))
	}
	got := f.starts[0]
	p := got.GetProcess()
	if p.GetCmd() != "sh" || len(p.GetArgs()) != 2 || p.GetArgs()[1] != "echo hi" || p.GetEnvs()["A"] != "1" ||
		p.GetCwd() != "/work" || got.GetStdin() {
		t.Fatalf("start request = %v", got)
	}
}

func TestExecRefusesABadCommandAndAReadOnlyRole(t *testing.T) {
	api := &stubSandboxes{}
	setupSandboxAPI(t, api)
	f := &envdFake{}
	setupEnvd(t, f)

	// Usage errors: no "--", no command, a variable without "=". None reaches the Sandbox.
	for _, args := range [][]string{
		{"exec", "sb-1", "ls"},
		{"exec", "sb-1", "--"},
		{"exec", "sb-1", "--env", "NOEQUALS", "--", "ls"},
		{"exec", "--", "ls"},
	} {
		if code, _, _ := runSB(args...); code != 2 {
			t.Errorf("%v = exit %d, want 2", args, code)
		}
	}
	if len(f.starts) != 0 {
		t.Fatalf("a usage error reached the Sandbox")
	}

	// A caller whose Role may not act on the Sandbox gets no token, so nothing runs.
	readOnly := &stubSandboxes{noToken: true}
	setupSandboxAPI(t, readOnly)
	code, _, errOut := runSB("exec", "sb-1", "--", "ls")
	if code != 1 || !strings.Contains(errOut, "may not act on this Sandbox") {
		t.Fatalf("read-only exec = %d %q", code, errOut)
	}
	if len(f.starts) != 0 {
		t.Fatalf("a read-only role started a command")
	}
}

func TestFilesCommandsWorkOnTheSandboxsOwnServices(t *testing.T) {
	api := &stubSandboxes{}
	setupSandboxAPI(t, api)
	f := &envdFake{}
	setupEnvd(t, f)
	dir := t.TempDir()

	if code, out, errOut := runSB("files", "ls", "sb-1", "/home/user"); code != 0 || !strings.Contains(out, "file") || !strings.Contains(out, "/home/user/a.txt") {
		t.Fatalf("ls = %d %q %q", code, out, errOut)
	}
	if code, out, _ := runSB("files", "stat", "sb-1", "/home/user/a.txt"); code != 0 || !strings.Contains(out, "type: file") || !strings.Contains(out, "size: 6") {
		t.Fatalf("stat = %d %q", code, out)
	}
	if code, out, _ := runSB("files", "cat", "sb-1", "/home/user/a.txt"); code != 0 || out != "hello\n" {
		t.Fatalf("cat = %d %q", code, out)
	}

	local := filepath.Join(dir, "local.txt")
	if err := os.WriteFile(local, []byte("abc"), 0o600); err != nil {
		t.Fatal(err)
	}
	if code, out, errOut := runSB("files", "upload", "sb-1", local, "/home/user/new.txt"); code != 0 || !strings.Contains(out, "uploaded to /home/user/new.txt") {
		t.Fatalf("upload = %d %q %q", code, out, errOut)
	}
	if got, _ := f.fileContent("/home/user/new.txt"); got != "abc" {
		t.Fatalf("the uploaded file holds %q", got)
	}

	down := filepath.Join(dir, "down.txt")
	if code, out, _ := runSB("files", "download", "sb-1", "/home/user/a.txt", down); code != 0 || !strings.Contains(out, "downloaded 6 bytes") {
		t.Fatalf("download = %d %q", code, out)
	}
	if got, err := os.ReadFile(down); err != nil || string(got) != "hello\n" {
		t.Fatalf("the downloaded file holds %q (%v)", got, err)
	}

	for _, args := range [][]string{
		{"files", "mkdir", "sb-1", "/home/user/d"},
		{"files", "mv", "sb-1", "/home/user/a.txt", "/home/user/b.txt"},
		{"files", "rm", "sb-1", "/home/user/b.txt"},
	} {
		if code, out, errOut := runSB(args...); code != 0 || out != "" {
			t.Fatalf("%v = %d %q %q: a successful change prints nothing", args, code, out, errOut)
		}
	}
	want := []string{"ls /home/user", "mkdir /home/user/d", "mv /home/user/a.txt /home/user/b.txt", "rm /home/user/b.txt"}
	if got := f.calls(); strings.Join(got, "|") != strings.Join(want, "|") {
		t.Fatalf("filesystem calls = %q, want %q", got, want)
	}

	if code, out, _ := runSB("files", "watch", "sb-1", "/home/user"); code != 0 || out != "create a.txt\n" {
		t.Fatalf("watch = %d %q", code, out)
	}
}

// The failure path of each read: a missing file is the Sandbox's own sentence, with exit 1.
func TestFilesFailuresAreTheSandboxsOwnSentence(t *testing.T) {
	api := &stubSandboxes{}
	setupSandboxAPI(t, api)
	setupEnvd(t, &envdFake{})

	if code, _, errOut := runSB("files", "stat", "sb-1", "/home/user/missing"); code != 1 || !strings.Contains(errOut, "no such file or directory") {
		t.Fatalf("stat of a missing file = %d %q", code, errOut)
	}
	if code, _, errOut := runSB("files", "cat", "sb-1", "/home/user/missing"); code != 1 || !strings.Contains(errOut, "404") {
		t.Fatalf("cat of a missing file = %d %q", code, errOut)
	}
	// Usage errors stop before any call.
	for _, args := range [][]string{
		{"files", "ls", "sb-1"},
		{"files", "ls", "sb-1", "/home/user", "--depth", "99"},
		{"files", "upload", "sb-1", filepath.Join(t.TempDir(), "absent"), "/home/user/x"},
	} {
		if code, _, _ := runSB(args...); code == 0 {
			t.Errorf("%v succeeded", args)
		}
	}
}

// A read-only role's files commands are refused before the Sandbox is called.
func TestFilesRefuseAReadOnlyRole(t *testing.T) {
	readOnly := &stubSandboxes{noToken: true}
	setupSandboxAPI(t, readOnly)
	f := &envdFake{}
	setupEnvd(t, f)
	if code, _, errOut := runSB("files", "ls", "sb-1", "/home/user"); code != 1 || !strings.Contains(errOut, "may not act on this Sandbox") {
		t.Fatalf("read-only ls = %d %q", code, errOut)
	}
	if len(f.calls()) != 0 {
		t.Fatalf("a read-only role reached the filesystem")
	}
}

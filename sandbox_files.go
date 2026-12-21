package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"text/tabwriter"
	"time"

	"connectrpc.com/connect"

	fspb "github.com/phron-net/phron-cli/internal/envd/filesystem"
	fsconnect "github.com/phron-net/phron-cli/internal/envd/filesystem/filesystemconnect"
)

// runSandboxFiles is the files command: the Sandbox's own filesystem service, and its /files route for bytes.
func runSandboxFiles(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, sandboxUsage)
		return 2
	}
	rest := args[1:]
	switch args[0] {
	case "ls":
		return runFilesLs(rest, stdout, stderr)
	case "stat":
		return runFilesStat(rest, stdout, stderr)
	case "cat":
		return runFilesCat(rest, stdout, stderr)
	case "upload":
		return runFilesUpload(rest, stdout, stderr)
	case "download":
		return runFilesDownload(rest, stdout, stderr)
	case "mkdir":
		return runFilesMkdir(rest, stdout, stderr)
	case "mv":
		return runFilesMv(rest, stdout, stderr)
	case "rm":
		return runFilesRm(rest, stdout, stderr)
	case "watch":
		return runFilesWatch(rest, stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, sandboxUsage)
		return 0
	}
	fmt.Fprintf(stderr, "phron sandbox files: unknown command %q\n\n%s", args[0], sandboxUsage)
	return 2
}

// openFiles signs in and returns the Sandbox's address with a filesystem client for it.
func openFiles(id string) (sandboxAccess, fsconnect.FilesystemClient, error) {
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	c, err := sandboxSession(ctx)
	if err != nil {
		return sandboxAccess{}, nil, err
	}
	access, err := sandboxAccessFor(ctx, c, id)
	if err != nil {
		return sandboxAccess{}, nil, err
	}
	return access, fsconnect.NewFilesystemClient(&http.Client{}, access.base, envdClientOptions(access)...), nil
}

// filesRequest sends one request to the Sandbox's /files route. A answer that is not 2xx is an error carrying the
// Sandbox's own sentence. The caller closes the body of a successful answer.
func filesRequest(access sandboxAccess, method, path string, body io.Reader, contentType string) (*http.Response, error) {
	target := access.base + "/files?" + url.Values{"path": {path}}.Encode()
	req, err := http.NewRequest(method, target, body)
	if err != nil {
		return nil, err
	}
	req.Header.Set("X-Access-Token", access.token)
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	resp, err := (&http.Client{}).Do(req)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode/100 != 2 {
		defer resp.Body.Close()
		msg, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return nil, fmt.Errorf("the Sandbox answered %s: %s", resp.Status, strings.TrimSpace(string(msg)))
	}
	return resp, nil
}

// entryTypeWord is a file type as a word: "file", "directory", "symlink".
func entryTypeWord(t fspb.FileType) string {
	return strings.ToLower(strings.TrimPrefix(t.String(), "FILE_TYPE_"))
}

// eventTypeWord is a watch event type as a word: "create", "write", "remove".
func eventTypeWord(t fspb.EventType) string {
	return strings.ToLower(strings.TrimPrefix(t.String(), "EVENT_TYPE_"))
}

func runFilesLs(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files ls", "phron sandbox files ls ID PATH [--depth N] [--output text|json]", stderr)
	depth := fs.Int("depth", 1, "how many levels to list, 1 to 16; 1 lists the directory's own entries")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	if *depth < 1 || *depth > 16 {
		return usageFail(stderr, "--depth must be 1 to 16")
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	res, err := fsc.ListDir(ctx, connect.NewRequest(&fspb.ListDirRequest{Path: operands[1], Depth: uint32(*depth)}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	tw := tabwriter.NewWriter(stdout, 0, 0, 2, ' ', 0)
	fmt.Fprintln(tw, "TYPE\tSIZE\tPERMISSIONS\tPATH")
	for _, e := range res.Msg.GetEntries() {
		fmt.Fprintf(tw, "%s\t%d\t%s\t%s\n", entryTypeWord(e.GetType()), e.GetSize(), e.GetPermissions(), e.GetPath())
	}
	if err := tw.Flush(); err != nil {
		return fail(stderr, err)
	}
	return 0
}

func runFilesStat(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files stat", "phron sandbox files stat ID PATH [--output text|json]", stderr)
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	res, err := fsc.Stat(ctx, connect.NewRequest(&fspb.StatRequest{Path: operands[1]}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	if *output == "json" {
		return printProto(stdout, stderr, res.Msg)
	}
	e := res.Msg.GetEntry()
	modified := ""
	if e.GetModifiedTime() != nil {
		modified = e.GetModifiedTime().AsTime().UTC().Format(time.RFC3339)
	}
	fmt.Fprintf(stdout, "path: %s\ntype: %s\nsize: %d\npermissions: %s\nowner: %s\ngroup: %s\nmodified_at: %s\n",
		e.GetPath(), entryTypeWord(e.GetType()), e.GetSize(), e.GetPermissions(), e.GetOwner(), e.GetGroup(), modified)
	return 0
}

// runFilesCat writes a file's bytes to standard output.
func runFilesCat(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files cat", "phron sandbox files cat ID PATH", stderr)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	access, _, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	resp, err := filesRequest(access, http.MethodGet, operands[1], nil, "")
	if err != nil {
		return fail(stderr, err)
	}
	defer resp.Body.Close()
	if _, err := io.Copy(stdout, resp.Body); err != nil {
		return fail(stderr, err)
	}
	return 0
}

// runFilesUpload writes a local file (or standard input, for "-") to a path in the Sandbox, replacing what was there.
func runFilesUpload(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files upload", "phron sandbox files upload ID LOCAL REMOTE", stderr)
	operands, err := parseOperands(fs, args, 3)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	var body io.Reader = os.Stdin
	if operands[1] != "-" {
		f, err := os.Open(operands[1])
		if err != nil {
			return fail(stderr, err)
		}
		defer f.Close()
		info, err := f.Stat()
		if err != nil {
			return fail(stderr, err)
		}
		if info.IsDir() {
			return usageFail(stderr, "upload sends one file; "+operands[1]+" is a directory")
		}
		body = f
	}
	access, _, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	resp, err := filesRequest(access, http.MethodPost, operands[2], body, "application/octet-stream")
	if err != nil {
		return fail(stderr, err)
	}
	defer resp.Body.Close()
	_, _ = io.Copy(io.Discard, resp.Body)
	fmt.Fprintf(stdout, "uploaded to %s\n", operands[2])
	return 0
}

// runFilesDownload reads a file from the Sandbox into a local file, or to standard output for "-".
func runFilesDownload(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files download", "phron sandbox files download ID REMOTE LOCAL", stderr)
	operands, err := parseOperands(fs, args, 3)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	access, _, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	resp, err := filesRequest(access, http.MethodGet, operands[1], nil, "")
	if err != nil {
		return fail(stderr, err)
	}
	defer resp.Body.Close()
	if operands[2] == "-" {
		if _, err := io.Copy(stdout, resp.Body); err != nil {
			return fail(stderr, err)
		}
		return 0
	}
	f, err := os.Create(operands[2])
	if err != nil {
		return fail(stderr, err)
	}
	n, err := io.Copy(f, resp.Body)
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return fail(stderr, err)
	}
	fmt.Fprintf(stdout, "downloaded %d bytes to %s\n", n, operands[2])
	return 0
}

// runFilesMkdir, runFilesMv and runFilesRm print nothing on success, as mkdir, mv and rm do.
func runFilesMkdir(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files mkdir", "phron sandbox files mkdir ID PATH", stderr)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	if _, err := fsc.MakeDir(ctx, connect.NewRequest(&fspb.MakeDirRequest{Path: operands[1]})); err != nil {
		return fail(stderr, apiError(err))
	}
	return 0
}

func runFilesMv(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files mv", "phron sandbox files mv ID FROM TO", stderr)
	operands, err := parseOperands(fs, args, 3)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	if _, err := fsc.Move(ctx, connect.NewRequest(&fspb.MoveRequest{Source: operands[1], Destination: operands[2]})); err != nil {
		return fail(stderr, apiError(err))
	}
	return 0
}

func runFilesRm(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files rm", "phron sandbox files rm ID PATH", stderr)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), apiTimeout)
	defer cancel()
	if _, err := fsc.Remove(ctx, connect.NewRequest(&fspb.RemoveRequest{Path: operands[1]})); err != nil {
		return fail(stderr, apiError(err))
	}
	return 0
}

// runFilesWatch prints the changes under a path until the stream ends or the command is interrupted.
func runFilesWatch(args []string, stdout, stderr io.Writer) int {
	fs := newFlagSet("sandbox files watch", "phron sandbox files watch ID PATH [--recursive] [--output text|json]", stderr)
	recursive := fs.Bool("recursive", false, "also the entries below the directories under PATH, up to 10,000 entries")
	output := outputFlag(fs)
	operands, err := parseOperands(fs, args, 2)
	if err != nil {
		return usageFail(stderr, err.Error())
	}
	if code, ok := checkOutput(stderr, *output); !ok {
		return code
	}
	_, fsc, err := openFiles(operands[0])
	if err != nil {
		return fail(stderr, err)
	}
	stream, err := fsc.WatchDir(context.Background(), connect.NewRequest(&fspb.WatchDirRequest{Path: operands[1], Recursive: *recursive}))
	if err != nil {
		return fail(stderr, apiError(err))
	}
	defer stream.Close()
	for stream.Receive() {
		ev := stream.Msg().GetFilesystem()
		if ev == nil {
			continue
		}
		if *output == "json" {
			if code := printProto(stdout, stderr, ev); code != 0 {
				return code
			}
			continue
		}
		fmt.Fprintf(stdout, "%s %s\n", eventTypeWord(ev.GetType()), ev.GetName())
	}
	if err := stream.Err(); err != nil && !errors.Is(err, context.Canceled) {
		return fail(stderr, apiError(err))
	}
	return 0
}

package main

import (
	"os"
	"regexp"
	"sort"
	"strings"
	"testing"
)

// phron.usage.kdl is the command reference phron.net is built from, and nothing generates it:
// the commands are parsed by hand. These tests fail when the usage text names a command or a flag
// the spec lacks, or the spec names a command the usage text does not.

var (
	wordPattern = regexp.MustCompile(`^[a-z][a-z0-9-]*(\|[a-z][a-z0-9-]*)*$`)
	flagPattern = regexp.MustCompile(`--[a-z][a-z-]*`)
	cmdPattern  = regexp.MustCompile(`^\s*cmd "([a-z0-9-]+)"`)
)

// usagePaths is every command path the usage texts spell out, such as "server start" or "cost month".
func usagePaths() map[string]bool {
	paths := map[string]bool{}
	for _, text := range []string{usage, serverUsage, workspaceUsage, sandboxUsage, ipv4Usage, costUsage} {
		for _, line := range strings.Split(text, "\n") {
			fields := strings.Fields(line)
			if len(fields) < 2 || fields[0] != "phron" {
				continue
			}
			var words []string
			for _, f := range fields[1:] {
				if !wordPattern.MatchString(f) {
					break
				}
				words = append(words, f)
			}
			// "phron server ssh [user@]<server> ... [command]" stops at the first operand; so does every line.
			expand := [][]string{{}}
			for _, w := range words {
				var next [][]string
				for _, alt := range strings.Split(w, "|") {
					for _, prefix := range expand {
						next = append(next, append(append([]string{}, prefix...), alt))
					}
				}
				expand = next
			}
			for _, p := range expand {
				if len(p) > 0 {
					paths[strings.Join(p, " ")] = true
				}
			}
		}
	}
	return paths
}

// specPaths is every command path in phron.usage.kdl, found by following the braces.
func specPaths(t *testing.T, spec string) map[string]bool {
	t.Helper()
	paths := map[string]bool{}
	var stack []string // one entry per open brace: the command name, or "" for another block
	inString := false
	for _, line := range strings.Split(spec, "\n") {
		if strings.Count(line, `"""`)%2 == 1 {
			inString = !inString
			continue
		}
		if inString || strings.HasPrefix(strings.TrimSpace(line), "//") {
			continue
		}
		name := ""
		if m := cmdPattern.FindStringSubmatch(line); m != nil {
			name = m[1]
			var path []string
			for _, s := range stack {
				if s != "" {
					path = append(path, s)
				}
			}
			paths[strings.Join(append(path, name), " ")] = true
		}
		// A line opens a block when it ends in "{", and closes one when it is "}".
		trimmed := strings.TrimSpace(line)
		if strings.HasSuffix(trimmed, "{") {
			stack = append(stack, name)
		} else if trimmed == "}" && len(stack) > 0 {
			stack = stack[:len(stack)-1]
		}
	}
	return paths
}

func TestUsageSpecHasEveryCommand(t *testing.T) {
	raw, err := os.ReadFile("phron.usage.kdl")
	if err != nil {
		t.Fatal(err)
	}
	spec := string(raw)
	want, got := usagePaths(), specPaths(t, spec)
	if len(want) < 15 {
		t.Fatalf("read only %d command paths from the usage text: %v", len(want), want)
	}
	// Words with no usage line of their own: help is not a command of the reference.
	for p := range want {
		if p == "help" || strings.HasSuffix(p, " help") {
			delete(want, p)
		}
	}
	for p := range want {
		if !got[p] {
			t.Errorf("the usage text has %q and phron.usage.kdl does not", p)
		}
	}
	var extra []string
	for p := range got {
		if want[p] {
			continue
		}
		// A parent command (server, cost, server bmc) has no usage line; its subcommands do.
		parent := false
		for w := range want {
			if strings.HasPrefix(w, p+" ") {
				parent = true
			}
		}
		if !parent {
			extra = append(extra, p)
		}
	}
	sort.Strings(extra)
	for _, p := range extra {
		t.Errorf("phron.usage.kdl has %q and the usage text does not", p)
	}
}

func TestUsageSpecHasEveryFlag(t *testing.T) {
	raw, err := os.ReadFile("phron.usage.kdl")
	if err != nil {
		t.Fatal(err)
	}
	spec := string(raw)
	seen := map[string]bool{}
	for _, text := range []string{usage, serverUsage, workspaceUsage, sandboxUsage, ipv4Usage, costUsage, bmcUsage} {
		for _, f := range flagPattern.FindAllString(text, -1) {
			seen[f] = true
		}
	}
	if len(seen) < 8 {
		t.Fatalf("read only %d flags from the usage text: %v", len(seen), seen)
	}
	for f := range seen {
		if !strings.Contains(spec, `"`+f+`"`) && !strings.Contains(spec, `"`+f+" ") {
			t.Errorf("the usage text has %s and phron.usage.kdl does not", f)
		}
	}
}

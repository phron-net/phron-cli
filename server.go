package main

import (
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"strings"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

const serverUsage = `phron server: power a Server, open its console or screen, reach it with ssh and scp, or name its IPv6 address

Usage:
  phron server start <server> [--output json]
  phron server stop <server> [--force] [--output json]
  phron server restart <server> [--force] [--output json]
  phron server console <server>
  phron server vnc <server> [--proxy-only] [--port N]
  phron server ssh [user@]<server> [-- ssh options] [command]
  phron server scp [scp options] [[user@]<server>:]<path> ... [[user@]<server>:]<path>
  phron server bmc show|enable|rotate|disable <server> [--output json]
  phron server reverse-dns <server> [<name> | --remove] [--output json]

<server> is the Server's id or its name, in the Organization of the API client.
The API client and the endpoint come from the environment (see "phron help").

start, stop and restart power the Server through the API. stop is graceful: it
asks the guest to shut down. stop --force powers it off at once, as pulling the
power does, and the guest can lose what it has not written to its disk.
restart asks the guest to restart; restart --force powers it off at once and
starts it again, a hard reboot. --output json prints the Server as the API
describes it, for a script. A refusal (for example, a Server whose balance is
used up cannot start) is printed as the API words it, with exit status 1.

console attaches the terminal to the Server's serial console. Press Ctrl+] to
leave it. The terminal is restored when the session ends.

vnc relays the Server's screen to a listener on the loopback address and opens a
VNC viewer on it (remote-viewer or vncviewer, the first found on the PATH). With
--proxy-only it prints the address, 127.0.0.1:<port>, for any viewer to use, and
runs until Ctrl+C. --port picks the listening port; 0 (the default) picks a free one.

ssh and scp reach the Server through the Phron API, so they work from a network
with no IPv6: the system ssh or scp runs with phron ssh-proxy as its
ProxyCommand. Options for ssh or scp go after "--" (ssh) or in front of the
operands (scp). An scp operand that names a Server is [user@]<server>:<path>;
the Server's address is filled in. Only port 22 can be reached this way.

The Server must be running for console, vnc, ssh and scp.

bmc manages the Server's virtual BMC, a Redfish endpoint for bare-metal
provisioning tools (power, one-time boot device, virtual media). enable turns it
on and prints its address, login name and password; the password is shown once.
rotate issues a new password (the old one stops working); disable turns it off;
show prints its state and never a password.

reverse-dns shows, sets or removes the reverse DNS name (PTR record) of the
Server's IPv6 address. With no name and no --remove it shows the name. <name> is
a host name such as mail.example.com: dot-separated labels of 1 to 63 ASCII
letters, digits and hyphens, at most 253 characters, not an IP address; one
trailing dot is ignored. --remove (or an empty name) removes the name, and an
IPv6 address with no name has no PTR record. A new name can take a few minutes to
show everywhere, since resolvers cache answers. A locked or failed Server refuses
the change.

Exit status: 0 on success, 1 on a refusal or an error, 2 on a usage error.
`

// runServer is the server command; it returns the process exit code.
func runServer(args []string, stdin *os.File, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(stderr, serverUsage)
		return 2
	}
	switch args[0] {
	case "start", "stop", "restart":
		return runPower(args[0], args[1:], stdout, stderr)
	case "console":
		return runConsole(args[1:], stdin, stdout, stderr)
	case "vnc":
		return runVNC(args[1:], stdout, stderr)
	case "ssh":
		return runSSH(args[1:], stderr)
	case "scp":
		return runSCP(args[1:], stderr)
	case "bmc":
		return runBMC(args[1:], stdout, stderr)
	case "reverse-dns":
		return runReverseDNS(args[1:], stdout, stderr)
	case "help", "--help", "-h":
		fmt.Fprint(stdout, serverUsage)
		return 0
	}
	fmt.Fprintf(stderr, "phron server: unknown command %q\n\n%s", args[0], serverUsage)
	return 2
}

// newFlagSet is the flag set of one server command; usage is its one-line form.
func newFlagSet(name, usage string, stderr io.Writer) *flag.FlagSet {
	fs := flag.NewFlagSet(name, flag.ContinueOnError)
	fs.SetOutput(stderr)
	fs.Usage = func() {
		fmt.Fprintf(stderr, "usage: %s\n", usage)
		fs.PrintDefaults()
	}
	return fs
}

// parseOperands parses the flags of fs from args and returns the operands. An
// operand may come before or after a flag (phron server stop <server> --force).
// It fails unless there are exactly want operands.
func parseOperands(fs *flag.FlagSet, args []string, want int) ([]string, error) {
	operands, err := collectOperands(fs, args)
	if err != nil {
		return nil, err
	}
	if len(operands) != want {
		return nil, fmt.Errorf("want %d operand, got %d", want, len(operands))
	}
	return operands, nil
}

// collectOperands parses the flags of fs from args and returns every operand, wherever it stands among the flags.
func collectOperands(fs *flag.FlagSet, args []string) ([]string, error) {
	var operands []string
	for {
		if err := fs.Parse(args); err != nil {
			return nil, err
		}
		args = fs.Args()
		if len(args) == 0 {
			return operands, nil
		}
		operands = append(operands, args[0])
		args = args[1:]
	}
}

// usageFail prints a usage error and returns the usage exit status.
func usageFail(stderr io.Writer, msg string) int {
	fmt.Fprintf(stderr, "phron: %s\n", msg)
	return 2
}

// fail prints an error and returns the failure exit status.
func fail(stderr io.Writer, err error) int {
	fmt.Fprintf(stderr, "phron: %v\n", err)
	return 1
}

// stateWord is a Server state as a word: "running", "stopped".
func stateWord(s phronv1.ServerState) string {
	return strings.ToLower(strings.TrimPrefix(s.String(), "SERVER_STATE_"))
}

// powerWord is a Server's power as a word: "starting", "running", "stopping".
func powerWord(p phronv1.ServerPower) string {
	return strings.ToLower(strings.TrimPrefix(p.String(), "SERVER_POWER_"))
}

// label names a Server in a message: its name and id.
func label(srv *phronv1.Server) string {
	if srv.GetName() == "" {
		return srv.GetId()
	}
	return fmt.Sprintf("%s (%s)", srv.GetName(), srv.GetId())
}

// requireRunning refuses a command that needs the Server up (the console, the
// screen, ssh and scp), before it signs a session in.
func requireRunning(srv *phronv1.Server, ref string) error {
	if srv.GetState() == phronv1.ServerState_SERVER_STATE_RUNNING {
		return nil
	}
	return fmt.Errorf("%s is %s; start it first with: phron server start %s", label(srv), stateWord(srv.GetState()), ref)
}

// apiError is the sentence the API answered with, when it gave one.
func apiError(err error) error {
	var ce *connect.Error
	if errors.As(err, &ce) && ce.Message() != "" {
		return errors.New(ce.Message())
	}
	return err
}

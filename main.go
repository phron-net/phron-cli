// Command phron is the command-line helper for Phron (https://phron.net).
//
//	phron ssh-proxy --server <server id> [--port 22]
//	phron server start|stop|restart|console|vnc|ssh|scp ...
//	phron workspace list|create|rename|delete|suspend|resume|limits ...
//	phron sandbox list|get|create|pause|resume|fork|delete|timeouts|ports|port-access|rotate-token|logs|quota|metrics|stable-name|egress|secret|ssh|scp|exec|files|template ...
//	phron ipv4 list|create|get|attach|detach|reverse-dns|delete ...
//	phron cost month|workspace ...
//
// ssh-proxy is an SSH ProxyCommand: it opens a WebSocket tunnel to the Server
// through the Phron API and copies bytes between it and standard input and
// output, so SSH works from a network with no IPv6 (a typical CI runner):
//
//	ssh -o ProxyCommand="phron ssh-proxy --server <server id>" user@<server's address>
//
// The server commands power a Server and open its console and screen through
// the same API, signed in the same way.
package main

import (
	"fmt"
	"os"
)

// version is set at release time by goreleaser.
var version = "dev"

const usage = `phron: command-line helper for Phron

Usage:
  phron server start|stop|restart <server> [--force] [--output json]
  phron server console <server>
  phron server vnc <server> [--proxy-only] [--port N]
  phron server ssh [user@]<server> [-- ssh options] [command]
  phron server scp [scp options] <source> ... <target>   (a Server operand is [user@]<server>:<path>)
  phron workspace list|create|rename|delete|suspend|resume|limits ...   (phron workspace help describes them)
  phron sandbox list|get|create|pause|resume|fork|delete|timeouts|ports|port-access|rotate-token|logs|quota|metrics|stable-name|egress|secret|ssh|scp|exec|files|template ...   (phron sandbox help describes them)
  phron ipv4 list|create|get|attach|detach|reverse-dns|delete ...   (phron ipv4 help describes them)
  phron cost month YYYY-MM | workspace ID --from DATE --to DATE   (phron cost help describes them)
  phron ssh-proxy --server <server id> [--port 22]
  phron ssh-proxy --sandbox <sandbox id>
  phron version

The server commands act on a Server by its id or its name. "phron server help"
describes them. ssh-proxy is an SSH ProxyCommand that reaches a Server through
the Phron API, for a network that has no IPv6. Credentials come from the environment:

  PHRON_CLIENT_ID, PHRON_CLIENT_SECRET   the API client (machine user) of your Organization
  PHRON_ENDPOINT                         the API base URL (default https://api.phron.net)
  PHRON_TOKEN_URL                        the OAuth token endpoint (default https://api.phron.net/oauth/token)

Example:
  ssh -o ProxyCommand="phron ssh-proxy --server 0193..." debian@2a01:4f8::2
`

func main() {
	if len(os.Args) < 2 {
		fmt.Fprint(os.Stderr, usage)
		os.Exit(2)
	}
	switch os.Args[1] {
	case "ssh-proxy":
		os.Exit(runSSHProxy(os.Args[2:], os.Stdin, os.Stdout, os.Stderr))
	case "server":
		os.Exit(runServer(os.Args[2:], os.Stdin, os.Stdout, os.Stderr))
	case "workspace":
		os.Exit(runWorkspace(os.Args[2:], os.Stdout, os.Stderr))
	case "sandbox":
		os.Exit(runSandbox(os.Args[2:], os.Stdout, os.Stderr))
	case "ipv4":
		os.Exit(runIPv4(os.Args[2:], os.Stdout, os.Stderr))
	case "cost":
		os.Exit(runCost(os.Args[2:], os.Stdout, os.Stderr))
	case "version", "--version":
		fmt.Println("phron", version)
	case "help", "--help", "-h":
		fmt.Print(usage)
	default:
		fmt.Fprintf(os.Stderr, "phron: unknown command %q\n\n%s", os.Args[1], usage)
		os.Exit(2)
	}
}

// Command phron is the command-line helper for Phron (https://phron.net).
//
//	phron ssh-proxy --server <server id> [--port 22]
//
// ssh-proxy is an SSH ProxyCommand: it opens a WebSocket tunnel to the Server
// through the Phron API and copies bytes between it and standard input and
// output, so SSH works from a network with no IPv6 (a typical CI runner):
//
//	ssh -o ProxyCommand="phron ssh-proxy --server <server id>" user@<server's address>
package main

import (
	"fmt"
	"os"
)

// version is set at release time by goreleaser.
var version = "dev"

const usage = `phron: command-line helper for Phron

Usage:
  phron ssh-proxy --server <server id> [--port 22]
  phron version

ssh-proxy is an SSH ProxyCommand that reaches a Server through the Phron API,
for a network that has no IPv6. Credentials come from the environment:

  PHRON_CLIENT_ID, PHRON_CLIENT_SECRET   the API client (machine user) of your Organization
  PHRON_PROJECT_ID                       the project id shown on the console's API clients page
  PHRON_SCOPE                            the complete OAuth scope instead of PHRON_PROJECT_ID
  PHRON_ENDPOINT                         the API base URL (default https://api.phron.net)
  PHRON_TOKEN_URL                        the OAuth token endpoint (default https://auth.atestum.com/oauth/v2/token)

Example:
  ssh -o ProxyCommand="phron ssh-proxy --server 0193..." root@2a01:4f8::2
`

func main() {
	if len(os.Args) < 2 {
		fmt.Fprint(os.Stderr, usage)
		os.Exit(2)
	}
	switch os.Args[1] {
	case "ssh-proxy":
		os.Exit(runSSHProxy(os.Args[2:], os.Stdin, os.Stdout, os.Stderr))
	case "version", "--version":
		fmt.Println("phron", version)
	case "help", "--help", "-h":
		fmt.Print(usage)
	default:
		fmt.Fprintf(os.Stderr, "phron: unknown command %q\n\n%s", os.Args[1], usage)
		os.Exit(2)
	}
}

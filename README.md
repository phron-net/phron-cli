# phron

Command-line helper for [Phron](https://phron.net).

## `phron ssh-proxy`: SSH to a Server from a network with no IPv6

A Phron Server has an IPv6 address, and an IPv4 address only if you added one. A typical CI runner has IPv4 only, so SSH to a Server without an IPv4 address cannot connect. `phron ssh-proxy` is an SSH `ProxyCommand` that carries the connection through the Phron API (`https://api.phron.net`, which has IPv4 and IPv6): it opens a WebSocket tunnel to the Server's SSH port, signed in as one of your Organization's API clients, and copies bytes between the tunnel and SSH.

```sh
export PHRON_CLIENT_ID=...        # the API client, from the console's API clients page
export PHRON_CLIENT_SECRET=...

ssh -o ProxyCommand="phron ssh-proxy --server <server id>" <login user>@<the Server's address>
```

or in `~/.ssh/config`:

```
Host my-server
  HostName 2a01:4f8:xxxx:xxxx::2
  User <login user>
  ProxyCommand phron ssh-proxy --server <server id>
```

What it needs:

- An API client whose Role may reach the Server's console (the Role that may open the serial console and reboot the Server: Admin or Developer, not Viewer).
- The Server running and not locked.
- The Server's firewall must accept SSH from the tunnel. A Server with no firewall rules, or one that allows port 22 from anywhere, works as it is. If you restrict port 22 to chosen addresses, add the tunnel's source range, which the Phron documentation lists under "The SSH tunnel".
- Only port 22 can be reached through the tunnel.

Configuration, all from the environment (the same names as the [Terraform provider](https://github.com/phron-net/terraform-provider-phron)):

| Variable | Default |
|---|---|
| `PHRON_CLIENT_ID` | required |
| `PHRON_CLIENT_SECRET` | required |
| `PHRON_ENDPOINT` | `https://api.phron.net` |
| `PHRON_TOKEN_URL` | `https://api.phron.net/oauth/token` |

With Packer's `ssh` communicator, pass the same option to SSH: `ssh_extra_args = ["-o", "ProxyCommand=phron ssh-proxy --server <server id>"]`.

The tunnel and the sign-in follow `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`: through an `http://` proxy (with `user:password@` if it needs one) the WebSocket is reached by an HTTP `CONNECT` to the API host on port 443, and with no proxy for the host it connects directly. A `socks5://` or `https://` proxy URL is refused with an error.

A tunnel closes after at most 12 hours, when the Server stops or is locked, and when you end the SSH session. At most 20 tunnels are open at a time per API client.

## `phron workspace` and `phron cost`: Workspaces, their limits and what they cost

A Workspace holds the billable resources of your Organization and is paid by one billing account. The `phron workspace` commands use the same API client and environment variables as the Server commands.

| Command | What it does |
| --- | --- |
| `phron workspace list [--external-ref REF]` | Lists the Workspaces, or only those whose reference is exactly `REF`. |
| `phron workspace create NAME [--external-ref REF]` | Creates a Workspace, with your own reference for it if you give one. |
| `phron workspace rename ID [--name NAME] [--external-ref REF]` | Renames it, changes its reference, or both. `--external-ref ""` clears the reference. |
| `phron workspace delete ID` | Deletes an empty Workspace. The default Workspace cannot be deleted. |

```sh
phron workspace create entity-a --external-ref customer-1042 --output json
phron workspace list --external-ref customer-1042
```

`create`, `rename` and `list` print `id`, `name`, `slug`, `external_ref`, `state`, `is_default`, `max_servers` and `max_vcpus`; `--output json` prints the Workspace as the API describes it.

The same commands suspend and limit a Workspace, and read what it cost:

| Command | What it does |
| --- | --- |
| `phron workspace suspend ID` | Suspends the Workspace: its Servers answer nothing on the network (their disks and addresses are kept), and it takes no new Server, load balancer, File System, Private Network or Object Storage bucket. |
| `phron workspace resume ID` | Resumes a suspended Workspace. |
| `phron workspace limits ID [--max-servers N] [--max-vcpus N]` | Sets the most Servers and the most vCPUs the Workspace may hold; 0 is no limit. A flag left out keeps the current limit. |
| `phron cost month YYYY-MM` | What every Workspace cost in one UTC month, through every page of the list, with the totals and whether the month is complete (`month_complete`). Invoice once it is true. |
| `phron cost workspace ID --from YYYY-MM-DD --to YYYY-MM-DD` | What one Workspace cost per UTC day and Service, both days included. |

```sh
phron workspace limits ws-eu --max-servers 10
phron cost month 2026-11 --output json > november.json
```

`suspend`, `resume` and `limits` print the Workspace as `create` does; `cost` prints a table, and `--output json` prints the API's JSON.

## `phron sandbox`: Sandboxes

A Sandbox is an isolated Linux environment that starts from a Sandbox Template, pauses with its memory and processes kept, and is billed by the second while it runs. The `phron sandbox` commands use the same API client and environment variables as the Server commands. `phron sandbox help` lists every command and flag.

| Command | What it does |
|---|---|
| `phron sandbox list [--workspace ID] [--include-deleted]` | Lists the Sandboxes of your Organization, or of one Workspace, through every page. |
| `phron sandbox get ID` | Shows one Sandbox. |
| `phron sandbox create NAME --template ID --location ID [--vcpus N --memory-gib N] [--idle-timeout S] [--max-lifetime S] [--paused-retention S]` | Starts a Sandbox and returns at once in state `creating`; read it with `get` until it is `running`. A refusal (a quota, a balance) creates nothing. |
| `phron sandbox pause ID`, `resume ID` | Pauses a running Sandbox with its memory and processes kept, or resumes it as it was. |
| `phron sandbox fork ID [--count N]` | Makes 1 to 20 copies of a Sandbox. |
| `phron sandbox delete ID` | Deletes a Sandbox and its state for good. |
| `phron sandbox timeouts ID [--idle-timeout S] [--max-lifetime S] [--paused-retention S]` | Changes the timeouts; a flag left out keeps the value. |
| `phron sandbox ports ID`, `port-access ID PORT private\|public`, `rotate-token ID` | Shows the ports and the access token, makes a port public or private, replaces the access token. |
| `phron sandbox logs ID [--stream stdout\|stderr\|platform]`, `quota [--workspace ID]` | Shows log lines, or a Workspace's Sandbox limits and what it uses of them. |
| `phron sandbox metrics ID [--since 24h]` | Shows CPU, memory and network use, one line per minute. |
| `phron sandbox stable-name ID NAME --auth bearer-token\|api-key` | Gives a Sandbox its name at `https://NAME.phronsandbox.com` (port 8080); `--rotate-token` replaces the name's token. |
| `phron sandbox egress ID --default allow\|deny [--rule allow=api.example.com,443 ...]` | Replaces what the Sandbox's outgoing connections may reach. |
| `phron sandbox secret list\|create\|delete` | Manages the Workspace secrets sent as headers to listed domains. A value is read from a file (`--value-file`, `-` for standard input) and is never printed. |
| `phron sandbox exec ID -- COMMAND [ARG ...]` | Runs a command in a Sandbox, prints its output as it comes, and exits with the command's own status. `--cwd DIR` and `--env NAME=VALUE` set its directory and variables. |
| `phron sandbox files ls\|stat\|cat\|upload\|download\|mkdir\|mv\|rm\|watch ID ...` | Reads, writes, moves and watches the files in a Sandbox. `upload` and `download` take `-` for standard input and output. |
| `phron sandbox template list\|get\|create\|build\|publish\|versions\|build-log\|delete` | Makes Sandbox Templates from an OCI image (`create`) or a Dockerfile (`build`), publishes their versions, and prints a version's build log. A private image's pull password is read from a file (`--registry-password-file`). |

`phron sandbox ssh [user@]ID [command]` and `phron sandbox scp ... ID:path` run your system's `ssh` and `scp` over the API. The Sandbox's host key is read from the API and checked; host key checking is never switched off. With no login named, the Sandbox picks its default account. Port and agent forwarding are not offered. An open connection ends within a minute when your access ends (a role change, or the API client deleted); a new client secret does not end it, so delete a client whose secret leaked. For rsync: `rsync -e "phron sandbox ssh" SRC ID:PATH`.

An open SSH connection counts as use: a Sandbox with a forgotten session keeps running, and is billed, for up to 12 hours. A Sandbox has 4 places for terminals and SSH connections together, and each `ssh`, `scp` or `rsync` takes one. A paused Sandbox is not woken: resume it first. A session ends when the Sandbox pauses or is deleted, when your access ends, after 12 hours, or when the API restarts; the command prints which.

```sh
phron sandbox create agent-1 --template "$TEMPLATE_ID" --location "$LOCATION_ID" --output json
phron sandbox secret create GITHUB_TOKEN --header Authorization --domain api.github.com --value-file token.txt
```

## `phron ipv4`: IPv4 Addresses

An IPv4 Address is held by a Workspace in one Location and billed for every hour it is held, attached or not. While it is attached to a Server it is that Server's IPv4 address. `ADDRESS` in the commands below is the address in dotted form or its ID; `phron ipv4 list` shows both.

| Command | What it does |
|---|---|
| `phron ipv4 list [--workspace ID]` | Lists the IPv4 Addresses, or those of one Workspace. |
| `phron ipv4 create LOCATION [--workspace ID]` | Buys an address in a Location, by its id (as the API's `ListServerLocations` returns it), held by the Workspace given or the default one. A refusal buys nothing. |
| `phron ipv4 get ADDRESS` | Shows one address. |
| `phron ipv4 attach ADDRESS SERVER` | Attaches the address to a Server of its Workspace and Location. The first one attached is the Server's main IPv4. |
| `phron ipv4 detach ADDRESS` | Takes the address off its Server and keeps it. |
| `phron ipv4 reverse-dns ADDRESS [NAME \| --remove]` | Shows, sets or removes the reverse DNS name (PTR record). With no name set, the provider's default name applies. |
| `phron ipv4 delete ADDRESS` | Deletes the address for good. An attached address is refused until it is detached. |

```sh
phron ipv4 create <location id> --output json
phron ipv4 attach 203.0.113.10 web
phron ipv4 reverse-dns 203.0.113.10 mail.example.com
```

The Server takes an attached address at its next restart.

## `phron server`: power a Server, its console and screen, ssh and scp

The `phron server` commands use the same API client and the same environment variables as `phron ssh-proxy` (the table above). A Server is named by its id or by its name in your Organization.

| Command | What it does |
| --- | --- |
| `phron server start <server>` | Powers the Server on. |
| `phron server stop <server> [--force]` | Asks the guest to shut down. `--force` powers it off at once, as pulling the power does; the guest can lose what it has not written to its disk. |
| `phron server restart <server> [--force]` | Asks the guest to restart. `--force` is a hard reboot: power off at once, then on. |
| `phron server console <server>` | Attaches your terminal to the Server's serial console. Press `Ctrl+]` to leave; the terminal is restored when the session ends. |
| `phron server vnc <server> [--proxy-only] [--port N]` | Relays the Server's screen to a listener on `127.0.0.1` and starts `remote-viewer` or `vncviewer`, whichever is on your `PATH`. `--proxy-only` prints the address (`127.0.0.1:<port>`) for any viewer and runs until Ctrl+C. `--port` picks the listening port; 0, the default, picks a free one. |
| `phron server ssh [user@]<server> [-- ssh options] [command]` | Runs `ssh` to the Server's address with `phron ssh-proxy` as its ProxyCommand, so no SSH configuration is needed. |
| `phron server scp [scp options] <source> ... <target>` | Runs `scp` the same way. An operand that names the Server is written `[user@]<server>:<path>`, and its address is filled in. |
| `phron server bmc show\|enable\|rotate\|disable <server> [--output json]` | Manages the Server's virtual BMC, a Redfish endpoint for bare-metal provisioning tools. `enable` turns it on and prints its address, login name and password (shown once); `rotate` issues a new password; `disable` turns it off; `show` prints its state, never a password. |
| `phron server reverse-dns <server> [<name> \| --remove] [--output json]` | Shows, sets or removes the reverse DNS name (PTR record) of the Server's IPv6 address, for example `mail.example.com`: dot-separated labels of 1 to 63 ASCII letters, digits and hyphens, at most 253 characters, not an IP address; one trailing dot is ignored. With no name and no `--remove` it shows the name. An IPv6 address with no name has no PTR record. A new name can take a few minutes to show everywhere, since resolvers cache answers. |

```sh
phron server restart web --force
phron server ssh debian@web -- -L 8080:localhost:80 'systemctl status app'
phron server scp ./backup.tar.gz debian@web:/var/backups/
phron server vnc web --proxy-only --port 5901
```

`start`, `stop` and `restart` take `--output json`, which prints the Server as the API describes it. A refusal is printed as the API words it, with exit status 1: a Server whose balance is used up, for example, cannot start.

What to know:

- `stop` has no grace period, because the API has no setting for one. The default is a graceful stop and `--force` is the only other.
- `restart --force` is two API calls: a stop with force, then a start. If the start is refused, the Server stays powered off and the message says so.
- `console`, `vnc`, `ssh` and `scp` need the Server running. `ssh` and `scp` reach only port 22.
- The API client's Role decides what it may do. An Admin or Developer client can open the console and the screen, as it can the SSH tunnel; a Viewer client is refused, and the API says so.
- The VNC viewer is found by name on your `PATH`. Without one, use `--proxy-only` and connect your viewer to the printed address.
- The VNC listener accepts connections from any process on the machine while it runs, not only from your viewer. Stop it (close the viewer, or Ctrl+C) when you are done.

## Command reference

`phron.usage.kdl` is the command tree in the [usage](https://usage.jdx.dev/spec/) format. The commands are parsed by hand, so it is written with them, and `spec_test.go` fails when a command or flag in the usage text is missing from it. Each release attaches it with its version filled in, and [phron.net](https://phron.net/docs/cli/) builds its command reference from it.

## Go package: `tunnel`

The same tunnel is an importable package, for a tool that wants an SSH connection without an external `ProxyCommand` (the [Packer plugin](https://github.com/phron-net/packer-plugin-phron) uses it):

```go
import "github.com/phron-net/phron-cli/tunnel"

cfg, _ := tunnel.ConfigFromEnv()        // PHRON_CLIENT_ID, PHRON_CLIENT_SECRET, ...
tok, _ := tunnel.FetchToken(ctx, cfg)
conn, _ := tunnel.Dial(ctx, cfg.Endpoint, serverID, 22, tok.AccessToken) // a net.Conn
// the serial console and the screen are the same kind of WebSocket:
// tunnel.Open(ctx, cfg.Endpoint, "/servers/"+serverID+"/console", nil, tok.AccessToken, "the serial console")
// ssh.NewClientConn(conn, addr, sshConfig)
```

## Install

Download the archive for your platform from the [releases page](https://github.com/phron-net/phron-cli/releases), check it against the `SHA256SUMS` file, and put `phron` on your `PATH`.

## License

Apache-2.0.

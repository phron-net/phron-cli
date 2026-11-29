# phron

Command-line helper for [Phron](https://phron.net).

## `phron ssh-proxy`: SSH to a Server from a network with no IPv6

A Phron Server has an IPv6 address and no IPv4 address. A typical CI runner has IPv4 only, so SSH to the Server cannot connect. `phron ssh-proxy` is an SSH `ProxyCommand` that carries the connection through the Phron API (`https://api.phron.net`, which has IPv4 and IPv6): it opens a WebSocket tunnel to the Server's SSH port, signed in as one of your Organization's API clients, and copies bytes between the tunnel and SSH.

```sh
export PHRON_CLIENT_ID=...        # the API client, from the console's API clients page
export PHRON_CLIENT_SECRET=...
export PHRON_PROJECT_ID=...       # shown on the same page

ssh -o ProxyCommand="phron ssh-proxy --server <server id>" root@<the Server's address>
```

or in `~/.ssh/config`:

```
Host my-server
  HostName 2a01:4f8:xxxx:xxxx::2
  User root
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
| `PHRON_PROJECT_ID` | builds the scope; required unless `PHRON_SCOPE` is set |
| `PHRON_SCOPE` | built from `PHRON_PROJECT_ID` |
| `PHRON_ENDPOINT` | `https://api.phron.net` |
| `PHRON_TOKEN_URL` | `https://auth.atestum.com/oauth/v2/token` |

With Packer's `ssh` communicator, pass the same option to SSH: `ssh_extra_args = ["-o", "ProxyCommand=phron ssh-proxy --server <server id>"]`.

The tunnel and the sign-in follow `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`: through an `http://` proxy (with `user:password@` if it needs one) the WebSocket is reached by an HTTP `CONNECT` to the API host on port 443, and with no proxy for the host it connects directly. A `socks5://` or `https://` proxy URL is refused with an error.

A tunnel closes after at most 12 hours, when the Server stops or is locked, and when you end the SSH session. At most 20 tunnels are open at a time per API client.

## Go package: `tunnel`

The same tunnel is an importable package, for a tool that wants an SSH connection without an external `ProxyCommand` (the [Packer plugin](https://github.com/phron-net/packer-plugin-phron) uses it):

```go
import "github.com/phron-net/phron-cli/tunnel"

cfg, _ := tunnel.ConfigFromEnv()        // PHRON_CLIENT_ID, PHRON_CLIENT_SECRET, PHRON_PROJECT_ID, ...
tok, _ := tunnel.FetchToken(ctx, cfg)
conn, _ := tunnel.Dial(ctx, cfg.Endpoint, serverID, 22, tok.AccessToken) // a net.Conn
// ssh.NewClientConn(conn, addr, sshConfig)
```

## Install

Download the archive for your platform from the [releases page](https://github.com/phron-net/phron-cli/releases), check it against the `SHA256SUMS` file, and put `phron` on your `PATH`.

## License

Apache-2.0.

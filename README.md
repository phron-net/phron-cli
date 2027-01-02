# phron

The command line for [Phron](https://phron.net). Every operation of the [public API](https://github.com/phron-net/api) is a command, so a person, a script or an AI agent can do from a terminal what the API does.

## Install

Download the archive for your platform from the [releases page](https://github.com/phron-net/phron-cli/releases), check it against the `SHA256SUMS` file published with it, and put `phron` on your `PATH`.

## Sign up and sign in

A person signs in with their own account, in a browser:

```sh
phron login    # prints a link and a code, and waits until the sign-in is approved
phron logout   # removes the sign-in from this computer
```

No account yet? `phron signup` makes one, without a browser:

```sh
phron signup --email you@example.com          # shows the terms; accept them and an invitation is mailed
phron signup --link '<the link in the mail>'  # signs this computer in and prints a Phron API key, once
```

At a terminal the first command asks you to accept the terms and waits for the link. An AI agent can run both steps and read the mail itself; the person accepts the terms, and the agent then passes `--accept-terms <version>`. A new account creates nothing until its setup is finished, and runs nothing without credit. A refusal says what to do, and `phron api-key create` makes the API key afterwards.

The sign-in is kept in `phron/login.json` in your configuration directory (`~/.config` on Linux and macOS, `%APPDATA%` on Windows), readable by you alone. It lasts while it is used: after 30 days unused, or 90 days at most, sign in again. A Phron API key (`phron api-key create|list|revoke`) is for Sandbox client libraries and inference; the command line itself does not sign in with one.

### API clients, for CI

A script or a pipeline signs in as an API client of your Organization or individual account, made on the console's API clients page. Its variables win over a person's sign-in. The names are the same as the [Terraform provider](https://github.com/phron-net/terraform-provider-phron) reads.

| Variable | Default |
|---|---|
| `PHRON_CLIENT_ID` | required |
| `PHRON_CLIENT_SECRET` | required |
| `PHRON_ENDPOINT` | `https://api.phron.net` |
| `PHRON_TOKEN_URL` | `https://api.phron.net/oauth/token` |

The API client's Role decides what it may do, and a refusal is the API's own.

A client of an individual account works in one Workspace, and a command without `--workspace-id` runs there. It cannot make an API key, a Workspace or another API client, or buy a Server commitment (so it cannot create or change a Lite Server).

Each command signs in once, and the sign-in takes 30 requests a minute from one address: a script that runs more commands than that has to wait and retry.

## Commands

| Group | What it works with |
|---|---|
| `server` | Servers: create, power, resize, back up, delete; console, screen, `ssh` and `scp` |
| `signup`, `login`, `logout`, `api-key` | Your account and its Phron API keys |
| `ipv4`, `private-network`, `ssh-key`, `custom-os` | What a Server uses |
| `file-system`, `load-balancer`, `storage` | Shared File Systems, load balancers, Object Storage |
| `workspace`, `cost` | Workspaces, their limits and what they cost |
| `audit-log` | Who did what to your Servers and Sandboxes, and when |
| `os`, `location`, `commitment-order` | Operating systems, Locations, commitment orders |
| `sandbox` | Sandboxes, their templates and secrets; commands, files, `ssh` and `scp` in one |

```sh
phron server --help          # the commands of a group
phron search "reverse dns"   # find a command
phron server create --schema # what a command takes, field by field
```

```sh
phron os list
phron location list
phron server create web --operating-system-id <id> --location <id> \
  --size '{"tier":"SERVER_TIER_SHARED","vcpus":2,"memoryGib":4,"diskGib":40}'
phron server stop web
phron workspace limits <workspace id> --max-servers 10
```

A Server is named by its ID or by its name in your Organization. An IPv4 Address is named by its ID or the address itself.

**Extra disks.** An A-MTS Server takes up to 8 extra hard disks: `--extra-disk-gib` on `server create`, or `server disk add` and `server disk delete` while the Server is stopped. No backup covers them, and `delete` destroys the disk's data. [Sizes and billing](https://phron.net/docs/servers/extra-disks/).

```sh
phron server stop web
phron server disk add web --gib 500
phron server disk delete web <disk id>
```

## Scripts and agents

**Output.** In a terminal the result is printed to be read. Anywhere else, or with `--output json`, it is JSON: `{"data": …}` holds what the API answered, and a refusal is `{"error": {"code": …, "message": …}}` on standard error. In a terminal a state or another choice reads as a word (`active`); JSON keeps the API's name (`WORKSPACE_STATE_ACTIVE`).

**Cutting a result down.** `--filter` keeps the items of a listed answer that a JMESPath predicate is true for, `--fields` keeps the fields you name, and `--expr` (JMESPath) reshapes the whole answer. `--filter` and `--expr` see the API's names.

```sh
phron server list --filter "state=='SERVER_STATE_RUNNING'" --fields id,name
phron server get web --fields server.id,server.state
```

**Exit status.** `0` on success, `1` when the API refused the call or something failed, `2` when the command was written wrongly.

**Looking before acting.** `--dry-run` on a command that changes something prints the request and sends nothing; a Server typed by its name shows there as `<ID of web>`. `--schema` prints what a command takes and whether it reads, changes or destroys.

**Destructive commands** delete or overwrite data, or take something running away. At a terminal they ask first; anywhere else they need `--yes`. `--schema` shows `destructive` for them: the `delete` commands, `api-key revoke`, `server backup restore` and `unenroll`, `file-system create` (it sets old versions of the bucket's objects to expire), `workspace suspend`, `storage key suspend-by-member` and `sandbox timeouts` (a shorter lifetime deletes the Sandbox).

**The only copy of a disk.** After a restore that did not succeed, a "Before restore" disk backup can be the only copy of the Server's disk. `server backup list` marks it (`Only copy of disk`; `onlyCopyOfDisk` in JSON). `server backup delete` is refused for it, with or without `--yes`, unless you also pass `--discard-only-copy`. The data on that disk is then lost for good.

`--yes` guards against mistakes, it is not a permission. To limit what an agent can do, give it its own API client with a Role that allows only that.

**Repeating a call.** A command that makes something sends a `requestId`, a new one each time it is left out. Give your own with `--request-id` to make a retry safe. `--dry-run` shows `<a new UUID>` where one is to be made.

## Nothing is cleared by leaving a value out

- `workspace limits` keeps the limit you do not give. `0` is no limit.
- `server reverse-dns <server>` and `ipv4 reverse-dns <address>` show the name; give a name to set it, or `--remove`.
- `server firewall replace` needs `--rules` (`'[]'` removes them all), and `private-network update-attachment` needs `--allowed-addresses` (`''` removes them all).

## Power

`server stop` asks the guest to shut down, `--force` powers it off at once. `server restart` asks the guest to restart; `--force` powers it off and starts it again, which is two calls: if the start is refused, the Server stays off.

## The console, the screen, ssh and scp

| Command | What it does |
|---|---|
| `phron server console <server>` | The serial console on your terminal. `Ctrl+]` leaves. |
| `phron server vnc <server> [--proxy-only] [--port N]` | Relays the screen to `127.0.0.1` and starts `remote-viewer` or `vncviewer`. `--proxy-only` prints the address for any viewer. Any process on your machine can connect to it while it runs. |
| `phron server ssh [user@]<server> [-- ssh options] [command]` | `ssh` to the Server's address through the API. |
| `phron server scp [scp options] <source> ... <target>` | `scp` the same way. An operand that names the Server is `[user@]<server>:<path>`. |

```sh
phron server ssh debian@web -- -L 8080:localhost:80 'systemctl status app'
phron server scp ./backup.tar.gz debian@web:/var/backups/
```

Phron's systems install your SSH keys for the system's login user (`debian`, `ubuntu` or `almalinux`), not for `root`.

## Sandboxes

A Sandbox is an isolated Linux environment that starts from a Sandbox Template, pauses with its memory and processes kept, and is billed by the second while it runs.

```sh
phron sandbox template list
phron sandbox create agent-1 --template <template id>
phron sandbox pause "$ID"
phron sandbox resume "$ID"
phron sandbox egress "$ID" --default deny --rule allow=api.example.com,443
phron sandbox metrics "$ID" --since 24h
phron sandbox delete "$ID" --yes
```

A Sandbox of the code class has 1, 2, 4, 8, 16 or 24 vCPUs with 2, 3 or 4 GiB of memory for each, and a disk of 2 to 40 GiB for each vCPU, at most 640 GiB. It takes its template's size unless you give `--vcpus` and `--memory-gib`, and its template's disk unless you also give `--disk-gib` (a disk larger than the vCPUs allow is cut to the largest they allow). A template's disk is 4 GiB unless `template create` or `template build` names another. The whole disk is billed while the Sandbox runs. A Computer Sandbox comes in the sizes `phron sandbox quota` lists, each with a disk included. `--disk-gib` gives it a larger one, up to 33 GiB for each vCPU and 160 GiB, never less than the included one; the GiB above the included disk are billed while it runs.

```sh
phron sandbox create builder --template <template id> --vcpus 4 --memory-gib 8 --disk-gib 40
```

A Sandbox can use your Shared File Systems, so that several Sandboxes work on the same files:

```sh
phron sandbox create agent-2 --template <template id> --file-system "$FS:/shared"
phron sandbox file-systems "$ID" --file-system "$FS:/shared:ro"   # a paused Sandbox
```

A Devbox (a Sandbox from the `computer` template) can run on the Performance tier, which has faster processors and its own price, in Germany. The tier is chosen here and never changes:

```sh
phron sandbox create machine-1 --template <computer template id> --vcpus 4 --memory-gib 8 --cpu performance
```

A Sandbox can be attached to up to 4 Private Networks of its Workspace and Location, and then reaches the Servers on them by their private addresses, over TCP and UDP. Up to 250 Mbit/s each way for one Sandbox, and up to 500 Mbit/s for all the Sandboxes on a network together. Several Sandboxes may have to share 250 Mbit/s. Ports 25 and 465 are closed towards a Private Network too, for TCP and UDP, whatever the policy; port 587 follows the policy. The list is replaced as a whole, on a running or paused Sandbox. After a detach, new connections are refused and open ones are closed within about 10 seconds; if Phron cannot check an open connection, it can take up to 10 minutes.

To attach, replace the list, or detach:

```sh
phron sandbox create agent-3 --template <template id> --private-network "$NET"
phron sandbox private-networks "$ID" --private-network "$NET"
phron sandbox private-networks "$ID" --detach-all
phron sandbox get "$ID" --output json   # the addresses a Server's own firewall must allow
```

Servers and Sandboxes on an attached network can also connect into the Sandbox, on the TCP ports it accepts (at most 16; none until you name one). `sandbox get` then shows the Sandbox's `ipv4Address` there:

```sh
phron sandbox private-network-ports "$ID" "$NET" --port 5432     # replaces the whole list
phron sandbox private-network-ports "$ID" "$NET" --close-all
phron sandbox timeouts "$ID" --wake-on-private-network-connection false --yes
```

A request to a preview URL or the stable name of a paused Sandbox wakes it. To turn that off and keep the addresses:

```sh
phron sandbox timeouts "$ID" --wake-on-request false --yes
```

Anything on the network, other Sandboxes included, can connect to those ports without a token, so protect the app with a password. The app must listen on IPv4 or on all addresses, and does not see the caller's address. A connection wakes a paused Sandbox unless you turn that off, and a running Sandbox is billed, so a health check keeps it running. Ports 25, 80, 465 and 49983 cannot be accepted: port 80 belongs to the Sandbox itself, so serve an app that would use it on another port, such as 8080. There is no charge for accepting connections.

The Sandbox's egress policy applies to the network too: under `--default deny`, allow the range with a `--rule`, such as `allow=10.0.0.0/24,5432`. A Phron API Key cannot attach a network itself, but a Sandbox it creates from a template is attached to the template's networks.

A secret's value and a registry password are read from a file (`-` is standard input), never from the command line:

```sh
phron sandbox secret create GITHUB_TOKEN --header Authorization --domain api.github.com --value-file token.txt
phron sandbox template create agent --image ghcr.io/example/agent:1.4 --vcpus 2 --memory-gib 4 \
  --registry-user deploy --registry-password-file password.txt
phron sandbox template build agent-next --dockerfile Dockerfile --vcpus 2 --memory-gib 4
```

A template can also start from an image you built yourself. Save it with `docker save my-image -o image.tar`, upload the file to a bucket of the Workspace with an S3 tool, and name it as `BUCKET/KEY`:

```sh
phron sandbox template create my-agent --archive my-bucket/image.tar --vcpus 2 --memory-gib 4
phron sandbox template publish <template id> --archive my-bucket/image.tar
```

A computer class template can start from the `devcontainer.json` of a Git repository (for a private one, add `--repository-secret NAME`, a Workspace Secret that holds its token):

```sh
phron sandbox template create my-devbox --repository https://github.com/example/app --class computer --vcpus 2 --memory-gib 4
phron sandbox template publish <template id> --repository https://github.com/example/app --ref main --replace-oldest-unused
```

A template keeps 20 versions. `--replace-oldest-unused` removes the oldest one that nothing uses when the template is full.

`sandbox list`, `logs`, `secret list`, `template list` and `template versions` read every page unless you give `--page-size` or `--page-token`. In a terminal `template build-log` prints the log as it is.

These commands work inside a Sandbox:

```sh
phron sandbox exec "$ID" -- ls -la
phron sandbox files upload "$ID" ./local.txt notes.txt
phron sandbox files cat "$ID" notes.txt
phron sandbox ssh "$ID"
phron sandbox scp "$ID:notes.txt" .
rsync -e "phron sandbox ssh" -r ./src "$ID:src"
```

`phron sandbox ssh-config <sandbox id> --name box` writes an entry of `~/.ssh/config`, so that `ssh box`, VS Code Remote-SSH and Cursor reach the Sandbox; `--remove` takes it away.

`phron sandbox create <name> --template <template id> --checkout https://github.com/your-org/your-repo` clones the repository into the new Sandbox. For a private one, `--checkout-token-env GITHUB_TOKEN` first stores the token in that variable as the Workspace Secret `GITHUB`: Phron adds it to requests to `github.com` on their way out, and it never enters the Sandbox.

`exec` prints the command's output as it comes and exits with the command's status; `--cwd DIR` and `--env NAME=VALUE` set its directory and variables. `files` also has `ls`, `stat`, `download`, `mkdir`, `mv`, `rm` and `watch`. A relative path starts in the Sandbox's home directory. `exec` and `files` need a Role that may act on the Sandbox.

`run`, `files read` and `files write` do the same through Phron's API, for a script: each is one call that answers when it is done. `run` answers the output and the exit code of a shell command that takes at most 50 seconds; `read` answers at most 1 MiB; `write` takes files of this computer or a tar archive, up to 4 MiB a call. `run` and `write` need `--yes`.

```sh
phron sandbox run "$ID" 'ls -la' --yes
phron sandbox files write "$ID" --file ./main.py=app/main.py --yes
phron sandbox files read "$ID" app/main.py
```

`ssh` and `scp` run your system's `ssh` and `scp` over the API. The Sandbox's host key is read from the API and checked; host key checking is never switched off. With no login named, the Sandbox picks its default account. A port forward (`-L`, `-D`) reaches the Sandbox's own `localhost` and nothing else; remote and agent forwarding are not offered. An open connection ends within a minute when your access ends (a role change, or the API client deleted); a new client secret does not end it, so delete a client whose secret leaked.

An open SSH connection counts as use: a Sandbox with a forgotten session keeps running, and is billed, for up to 12 hours. A Sandbox has 4 places for terminals and SSH connections together, and each `ssh`, `scp` or `rsync` takes one. A paused Sandbox is not woken: resume it first. A session ends when the Sandbox pauses or is deleted, when your access ends, after 12 hours, or when the API restarts; the command prints which.

## `phron ssh-proxy`: SSH from a network with no IPv6

A Phron Server has an IPv6 address, and an IPv4 address only if you added one. A typical CI runner has IPv4 only. `phron ssh-proxy` is an SSH `ProxyCommand` that carries the connection through the Phron API:

```sh
ssh -o ProxyCommand="phron ssh-proxy --server <server id>" <login user>@<the Server's address>
```

```
Host my-server
  HostName 2a01:4f8:xxxx:xxxx::2
  User <login user>
  ProxyCommand phron ssh-proxy --server <server id>
```

- The API client needs a Role that may open the Server's console (Admin or Developer, not Viewer).
- The Server must be running and not locked, and its firewall must accept SSH from the tunnel: see "The SSH tunnel" in the Phron documentation.
- Only port 22 can be reached.
- `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` are followed, for an `http://` proxy.

A tunnel closes after at most 12 hours, when the Server stops or is locked, and when the SSH session ends. At most 20 sessions are open at a time per API client.

## Command reference

`phron.usage.kdl` is the command tree in the [usage](https://usage.jdx.dev/spec/) format, generated from the commands; a test fails when it is out of date. [phron.net](https://phron.net/docs/cli/) builds its command reference from it.

## How it is built

Commands are read at startup from the API's description, `api/phron.binpb`, on [cli-engine](https://github.com/godaddy/cli-engine). To take a new API release, run `scripts/update-api.sh <tag>` and give each new operation a row in `src/ops.rs`; a test names any that is missing. Whether an operation reads, changes or destroys is the description's `operation_tier` option; a destructive one needs `--yes`, and so does one that says nothing. Read the request's comments for a value that replaces or clears when left out, and guard it in `src/guard.rs`. A field that holds a secret, or a message a person should not type as JSON, gets its flags in `src/inputs.rs`.

## License

Apache-2.0.

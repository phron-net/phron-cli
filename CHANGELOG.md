# Changelog

## 0.40.0

- `sandbox create` and `sandbox timeouts` take `--wake-on-request true|false`: whether a request to a preview URL or the stable name of a paused Sandbox wakes it (on by default). While it is off the addresses stay as they are, and answer again once you resume the Sandbox.
- Built on the API's v0.202.0.

## 0.39.0

- `storage replication location create` works with dedicated storage: `--source-dedicated-hive-id` copies every bucket of a dedicated storage and `--destination-dedicated-hive-id` copies into one, in place of the location argument. With a dedicated source and a location as destination: `storage replication location create "" hel1 --source-dedicated-hive-id <id>`.
- Copies to a bucket at another S3 provider: `storage replication create` takes `--external-access-key-id` and `--external-secret-access-key-file` beside a `--destination` with `external`, and `storage replication update` takes the same two to give a rule a new key (they replace `--external-key`). The secret is read from a file and is never on the command line.
- Built on the API's v0.201.0.

## 0.38.0

- `storage replication`: copy one bucket into another (`create`), see how far each copy has got (`list`), pause, resume or change one (`update`), and stop it (`delete`). `storage replication location create` copies every bucket of one location into another, and every bucket made there later.
- `server disk add` and `server disk delete`, and `--extra-disk-gib` and `--disk-type` on `server create` and `server quote`: extra hard disks of A-MTS Servers.
- Built on the API's v0.196.0.

## 0.37.0

- A Performance Devbox can have 24 vCPUs, with 48, 72 or 96 GiB of memory.
- The disk of a Devbox can be up to 240 GiB (it was 160), at most 33 GiB for each vCPU.

## 0.36.0

- `sandbox get` shows `stoppedUnexpectedlyAt` for 7 days after a Sandbox stopped unexpectedly, and `filesAsOf` when its files are older than that stop, or `filesMayBeMissing` when some of the latest changes may be gone.
- Built on the API's v0.188.0.

## 0.35.0

- A `code` Sandbox or template can have 24 vCPUs, with 48, 72 or 96 GiB of memory.

## 0.34.0

- Connections into a Sandbox over a Private Network: `sandbox private-network-ports SANDBOX NETWORK --port N` (repeat, at most 16) replaces the TCP ports the Sandbox accepts from that network, `--close-all` closes them. Servers and Sandboxes on the network then connect to the address `sandbox get` shows as `ipv4Address`.
- `sandbox timeouts` takes `--wake-on-private-network-connection true|false`: whether such a connection wakes a paused Sandbox (on by default).
- Built on the API's v0.184.0.

## 0.33.0

- `--disk-gib` of a `code` Sandbox or template can be 2 GiB (it was 4 or more). Left out, it is still 4.
- File Systems are now called Shared File Systems in the help. The command and flag names stay.
- A Sandbox from a `computer` class template is called a Devbox in the help.

## 0.32.0

- `sandbox create` takes `--cpu performance`: a Devbox (a Sandbox from a computer class template) on the Performance tier, which has faster processors and its own price. It is offered in Germany, and it is fixed for the life of the Sandbox. Left out, the Sandbox runs on the Standard tier.
- `sandbox get` and `sandbox list` show the tier (`cpu`).
- Built on the API's v0.180.0.

## 0.31.0

- A Sandbox can be attached to up to 4 Private Networks and reach the Servers on them: `--private-network ID` (repeat for more) on `sandbox create`, `sandbox template create` and `sandbox template build`; `--without-private-networks` on `sandbox create` attaches none, whatever the template names.
- `sandbox private-networks ID` replaces the whole list of a running or paused Sandbox, or empties it with `--detach-all`.

## 0.30.0

- `sandbox get` and `sandbox list` show when a resume that is under way was asked (`resumeStartedAt`), and on a paused Sandbox when its last resume failed (`resumeFailedAt`).
- The help of `sandbox files read` says how to read a file longer than 1 MiB.
- Built on the API's v0.177.0.

## 0.29.0

- A Sandbox of the code class with 16 vCPUs can have a disk of up to 640 GiB: 40 GiB for each vCPU at every size.
- Built on the API's v0.176.0.

## 0.28.0

- `sandbox template create` and `sandbox template publish` take `--repository-secret NAME` with `--repository`, for a private repository: the Workspace Secret that holds its token.
- `sandbox run` runs a shell command in a Sandbox and answers what it wrote, `sandbox files read` reads a file of it and `sandbox files write` writes files or a tar archive into it. `run` and `files write` need `--yes`.
- The help of `sandbox delete` says that the name of a deleted Sandbox is free for another of the Workspace.
- Built on the API's v0.175.0.

## 0.27.1

- The help of `--request-id` says that `phron` makes an ID when the flag is left out (it said "Required"), and `--dry-run` shows that one will be made.

## 0.27.0

- `sandbox template create` and `sandbox template publish` take a public Git repository's `devcontainer.json` as `--repository URL`, with `--ref REF` and `--devcontainer-path PATH`, for a computer class template. These replace `--repository` as JSON.
- Fixed: `--sandbox` on `sandbox template create` and `sandbox template publish` was refused for want of `--image`.

## 0.26.0

- Built on `github.com/phron-net/api` v0.169.0.
- A Devbox can use your File Systems, with the same flags as a Code Sandbox.
- `sandbox template create` and `sandbox template publish` take `--repository '{"url": …}'` (also `ref`, `devcontainerPath`): a public repository's `devcontainer.json` as a version, for a computer class template.
- `sandbox template publish` takes `--replace-oldest-unused`: when the template already keeps 20 versions, the oldest one that nothing uses is removed first.

## 0.25.0

- Built on `github.com/phron-net/api` v0.166.0.
- `sandbox template create` and `sandbox template publish` take `--sandbox '{"sandboxId": …}'`: a version from a Devbox (a Sandbox of the computer class), its disk in place of an image. A new template of this kind takes `--class computer`.
- A Code Sandbox can use your File Systems: `--file-system ID:PATH[:ro]` (repeat for up to 4) on `sandbox create`, `sandbox template create` and `sandbox template build`; `--without-file-systems` on `sandbox create` attaches none, whatever the template names.
- `sandbox file-systems ID --file-system …` replaces the list of a paused Sandbox, and `--detach-all` empties it. `sandbox fork --read-only-file-system ID` gives the copies that File System read-only.
- `sandbox get` shows the attached File Systems, those whose folder does not answer (`disconnectedFileSystemIds`), and the File System that kept the last resume or pause from being done.
- `filesystem delete` is refused while a Sandbox has the File System attached, a paused one included.
- A Sandbox with a File System starts from the template's disk without its saved memory, so the start takes longer.

## 0.24.0

- New `phron sandbox ssh-config ID`: writes an entry of `~/.ssh/config` for a Sandbox, so `ssh` and an editor's remote mode (VS Code Remote-SSH and Cursor) reach it by a name. A port forward to the Sandbox's own `localhost` is offered to a Sandbox created on or after 2026-12-27.
- `phron sandbox create --checkout URL` clones a repository into the new Sandbox. For a private one on github.com, `--checkout-token-env VARIABLE` stores the token as a Workspace Secret; it never enters the Sandbox.

## 0.23.0

- A Sandbox of the code class can have a disk of up to 40 GiB for each vCPU, at most 320 GiB.

## 0.22.0

- A Sandbox of the code class can have 16 vCPUs with 32, 48 or 64 GiB of memory, and a disk of up to 176 GiB.
- A Computer Sandbox can have a larger disk than its size includes (`--disk-gib`), and comes with 8 vCPUs and 32 GiB.

## 0.21.0

- `phron sandbox create`, `template create` and `template build` take `--disk-gib`: the disk of a Sandbox, 4 to 22 GiB for each vCPU. Left out, a template's disk is 4 GiB and a Sandbox has its template's. A Computer Sandbox's disk comes with its size.

## 0.20.0

- `phron sandbox quota` lists the sizes a Computer Sandbox comes in, with the disk and the price of each (public API v0.152.0).

## 0.19.1

- The help and the README say that an individual account has API clients too, and what such a client cannot do.

## 0.19.0

- `phron sandbox template create` and `publish` take `--archive BUCKET/KEY`: a template from an image you saved with `docker save` and uploaded to a bucket.

## 0.18.1

- The help of `phron api-key` says "Sandbox client libraries".

## 0.18.0

- New `phron signup`: makes an account for a person with the mail invitation as the proof of the address, signs in and prints a Phron API key.
- New `phron login` and `phron logout`: a person signs in with their own account. `PHRON_CLIENT_ID` and `PHRON_CLIENT_SECRET` still win.
- New `phron api-key create|list|revoke`.

## 0.17.1

- The changes of 0.16.0 and 0.17.0, which were not published. Both macOS binaries are built in one release job.

## 0.17.0

Not published: its build for macOS got no runner. Its changes are in 0.17.1.

- Built on `github.com/phron-net/api` v0.144.0.
- `server get` shows `resize_given_up_at`: when the last resize did not complete and the Server went on with the size it had before.

## 0.16.0

Not published: its build for macOS got no runner. Its changes are in 0.17.0.

- Built on `github.com/phron-net/api` v0.143.0.
- `server backup create` sends a `request_id`, so a call sent twice takes one disk backup, not two billed ones. `--request-id` sets it, to repeat a call that got no answer.
- `storage availability --dedicated-hive-id` lists the block sizes that can be added to one dedicated storage.

## 0.15.1

- Built on `github.com/phron-net/api` v0.136.0.
- `server backup delete` also takes a failed disk backup of any kind off the list; a finished scheduled one is still refused.

## 0.15.0

- Built on `github.com/phron-net/api` v0.135.0.
- `server backup list` shows `failure_reason` for a disk backup that failed: why, in one sentence.

## 0.14.0

- Built on `github.com/phron-net/api` v0.131.0.
- `server backup list` shows `damaged` for a disk backup whose data was found damaged. Restoring from it, or making a Server or a Custom Operating System from it, is refused.
- `sandbox list` leaves out Sandboxes that are being deleted or are deleted, unless you pass `--include-deleted`; they no longer count against your quota.
- `sandbox quota` also answers the rate of a running Sandbox's disk and the outbound traffic that is free each month.

## 0.13.0

- Built on `github.com/phron-net/api` v0.126.0.
- `sandbox resume --start-fresh` starts a Sandbox whose files Phron could not bring back again, as it was when you created it. Without the flag such a Sandbox is not started.
- `server backup list` leaves out the expiry of the only copy of a Server's disk: it does not expire while it is that.

## 0.12.0

- Built on `github.com/phron-net/api` v0.124.0.
- `server get` shows `diskMissing` and `failedRestore`: whether the Server's disk is missing, and why and when its last restore did not succeed, with the disk backup that holds the disk as it was.

## 0.11.0

- Built on `github.com/phron-net/api` v0.123.0.
- `sandbox create` no longer needs `--location`: without it the Sandbox runs in Falkenstein, and the answer names the Location.

## 0.10.0

- Built on `github.com/phron-net/api` v0.122.0.
- `server backup delete` takes `--discard-only-copy`, needed to delete the only copy of a Server's disk (after a restore that did not succeed). The data on that disk is then lost for good; `--yes` alone does not do it. `server backup list` marks such a copy.
- New `phron audit-log list`: who did what to your Servers and Sandboxes, and when, newest first.
- `sandbox quota` also answers the rates of a running Sandbox and your Organization's limit in each Location.
- Help of the Sandbox commands says when a resumed or forked Sandbox can have its files only, and what a new egress policy, a stable name after a delete and `costSoFar` do.
- The help of `sandbox scp` says to send a folder of many small files as one archive, with the command.
- Help says what is billed: a deleted Sandbox's running time and kept state stop being billed at the delete, and a "Before restore" disk backup is billed only if its restore succeeded.

## 0.9.1

- Built on `github.com/phron-net/api` v0.111.0: a paused Sandbox whose resume could not run says so.
- Help no longer describes an address's default reverse DNS name as a provider's.
- `server restart --force --dry-run` shows the stop and start URLs, not the reboot one.

## 0.9.0

`phron` is rewritten in Rust and has a command for every operation of the public API, built on `github.com/phron-net/api` v0.108.0. The archive names, the sign-in variables and the exit statuses (0, 1 and 2) are those of 0.8.0.

New:

- Commands for Servers (create, list, get, delete, backups, firewall and more), File Systems, load balancers, Object Storage, private networks, SSH keys, custom operating systems, commitment orders, operating systems and Locations. `phron search` finds a command and `--schema` describes it.
- `--dry-run` on a command that changes something.
- `--fields`, `--filter` and `--expr` (JMESPath) cut a result down.

Changes to check before upgrading a script:

- Destructive commands need `--yes` outside a terminal, and ask first in one: among them the `delete` commands (`ipv4 delete`, `workspace delete`, `sandbox delete`, `sandbox secret delete`, `sandbox template delete`), `workspace suspend`, `sandbox files rm` and `sandbox timeouts`.
- Output is JSON whenever it is not a terminal. `--output json` wraps the API's answer in `{"data": …}`, and the answer is the API's whole response (`{"data": {"workspace": …}}` where 0.8 printed the Workspace). `--output text` is gone: it is refused with exit status 2, before anything is sent. `sandbox template build-log` prints the log as it is only in a terminal. The `sandbox files` commands that change the tree print a result where 0.8 printed nothing.
- A refusal is `{"error": {"code": …, "message": …}}` on standard error.
- The Go package `tunnel` is no longer in this repository; it stays at the released versions up to 0.8.0.

## 0.8.0

- New `phron sandbox list|get|create|pause|resume|fork|delete|timeouts|ports|port-access|rotate-token|logs|quota|secret`: creates, lists, reads, pauses, resumes, forks and deletes Sandboxes, changes their timeouts and port access, replaces the access token, reads logs and the Workspace's Sandbox limits, and stores, lists and deletes the Workspace secrets Sandboxes send as headers. Each prints the Sandbox one field per line, or the API's JSON with `--output json`; the lists print tables. A refusal is printed as the API words it, with exit status 1. A secret's value is read from a file with `--value-file` (`-` for standard input), never from the command line.
- New `phron sandbox metrics`, `stable-name` and `egress`: read a Sandbox's use per minute, set its stable name, and replace its egress policy. `template create` and `build` take `--egress allow|deny`.
- New `phron sandbox exec ID -- COMMAND [ARG ...]`: runs a command in a Sandbox and prints its output as it comes, with the command's own exit status (`--cwd` and `--env NAME=VALUE` set its directory and variables; its stdin is empty).
- New `phron sandbox files ls|stat|cat|upload|download|mkdir|mv|rm|watch`: reads, writes, moves and watches the files in a Sandbox. The commands that change the tree print nothing when they succeed. A file moves as bytes: `upload` and `download` take `-` for standard input and output.
- New `phron sandbox template list|get|create|build|publish|versions|build-log|delete`: makes Sandbox Templates from an OCI image (`create`) or a Dockerfile of at most 64 KiB (`build`), with the size and class their Sandboxes start with, publishes versions, and prints a version's build log. A private image's pull password is read from a file with `--registry-password-file`, never from the command line.
- New `phron sandbox ssh` and `scp` (and `ssh-proxy --sandbox`): the system's ssh and scp to a Sandbox over the API, with the Sandbox's host key checked. An open session counts as use of the Sandbox.
- Requires `github.com/phron-net/api` v0.107.0 (the Sandbox calls).

## 0.7.3

- The examples of `phron server ssh`, `phron server scp` and `phron ssh-proxy` (README, `--help` and the command reference) log in as the system's login user (`debian` in the examples; `ubuntu` on Ubuntu, `almalinux` on AlmaLinux) instead of `root`. Phron's systems install your SSH keys for that user and refuse `root`. The commands are unchanged.

## 0.7.2

- The text of `phron ipv4 attach`, `detach` and the README no longer says the guest takes a change at its DHCP renewal: the Server takes an attached address at its next restart. `phron ipv4 reverse-dns` with no name set says that the provider's default name applies (the API reports no name for an address that has none); `--remove` removes the name the same way. No behaviour change.
- Use this version rather than 0.7.1, whose `attach` text names the DHCP renewal.

## 0.7.1

- Fix: the reference of `phron ipv4 create` and its README entry no longer print a Location code: the Location is named by its id as the API's `ListServerLocations` returns it. The command is unchanged.

## 0.7.0

- New `phron ipv4 list|create|get|attach|detach|reverse-dns|delete`: buys, lists, attaches, detaches, names and deletes the IPv4 Addresses of the Organization. `create LOCATION [--workspace ID]` buys one (a refusal buys nothing); `attach ADDRESS SERVER` and `detach ADDRESS` move it in place, and the first address attached is the Server's main IPv4; `reverse-dns ADDRESS [NAME | --remove]` shows, sets or restores its reverse DNS name; `delete ADDRESS` deletes it for good, and an attached address is refused until it is detached. `ADDRESS` is the address in dotted form or its ID; `SERVER` is the Server's id or name. Each prints the address one field per line, or the API's JSON with `--output json`; `list` prints a table. A refusal is printed as the API words it, with exit status 1.
- Requires `github.com/phron-net/api` v0.87.0 (the IPv4 Address calls).
- Minimum version for the IPv4 Address commands: this CLI 0.7.0, with `terraform-provider-phron` 0.40.0 for `phron_ipv4_address` in Terraform and OpenTofu.

## 0.6.0

- New `phron server reverse-dns <server> [<name> | --remove] [--output json]`: shows, sets or removes the reverse DNS name (PTR record) of the Server's IPv6 address, for example `phron server reverse-dns web mail.example.com`. A name is dot-separated labels of 1 to 63 ASCII letters, digits and hyphens, at most 253 characters and not an IP address; one trailing dot is ignored, and the API words a refusal. With no name and no `--remove` the command shows the name; an IPv6 address with no name has no PTR record. A new name can take a few minutes to show everywhere, since resolvers cache answers. A locked or failed Server refuses the change.
- Requires `github.com/phron-net/api` v0.85.0 (`SetServerIpv6ReverseDns`).
- Minimum version for the reverse DNS name: this CLI 0.6.0, with `terraform-provider-phron` 0.39.0 for `ipv6_reverse_dns` in Terraform and OpenTofu.

## 0.5.0

- New `phron workspace suspend ID` and `phron workspace resume ID`: suspend cuts a Workspace off (its Servers answer nothing on the network, and it takes no new Server, load balancer, File System, Private Network or Object Storage bucket) and resume undoes it. Each prints the Workspace with its `state`, or the API's JSON with `--output json`.
- New `phron workspace limits ID [--max-servers N] [--max-vcpus N]`: sets the most Servers and the most vCPUs the Workspace may hold, 0 for no limit. A flag left out keeps the Workspace's current limit, since the API sets both at once.
- New `phron cost month YYYY-MM`: what every Workspace of the Organization cost in one UTC month, read through every page of the list, with the rating instant, whether the month is complete, the totals per currency, one line per Workspace and currency, and the amounts per Service. `--output json` prints the whole month in one message. Invoice once `month_complete` is true.
- New `phron cost workspace ID --from YYYY-MM-DD --to YYYY-MM-DD`: one Workspace's cost per day and Service over the range, both days included.
- A refusal is printed as the API words it, with exit status 1 (the Server cap and a suspended Workspace are refused that way).
- Requires `github.com/phron-net/api` v0.80.0 (`WorkspaceService`, unchanged).

## 0.4.0

- New `phron workspace list|create|rename|delete`: lists, creates, renames and deletes the Workspaces of the Organization. `list --external-ref REF` shows the Workspaces whose reference is exactly REF; `create NAME --external-ref REF` sets the reference; `rename ID --name N --external-ref R` changes either or both, and `--external-ref ""` clears the reference; `delete ID` removes an empty Workspace. Each prints `id`, `name`, `slug`, `external_ref`, `state` (`active` or `suspended`), `is_default`, `max_servers` and `max_vcpus`, one per line (`list` as a table), and `--output json` prints the API's JSON. A refusal is printed as the API words it, with exit status 1.
- Requires `github.com/phron-net/api` v0.80.0 (`WorkspaceService`).
## 0.3.0

- Sign-in: the CLI and the `tunnel` package now sign in at `https://api.phron.net/oauth/token` with only the client ID and secret. `PHRON_PROJECT_ID` and `PHRON_SCOPE` (`tunnel.Config.ProjectID` and `Scope`, `tunnel.ScopeFor`) are removed; a configuration that sets them must drop them. `PHRON_TOKEN_URL` still overrides the endpoint.

## 0.2.0

- `phron server start|stop|restart <server>`: powers a Server through the API, by its id or its name. `stop --force` powers it off at once, and `restart --force` is a hard reboot (a stop with force, then a start). `--output json` prints the Server. A refusal is printed as the API words it, with exit status 1. There is no `--grace-period`: the API has no such setting.
- `phron server console <server>`: attaches the terminal to the serial console; `Ctrl+]` leaves, and the terminal is restored when the session ends.
- `phron server vnc <server> [--proxy-only] [--port N]`: relays the screen to a loopback listener and starts `remote-viewer` or `vncviewer` from the `PATH`; `--proxy-only` prints the address for any viewer.
- `phron server ssh` and `phron server scp`: run the system `ssh` and `scp` with `phron ssh-proxy` as the ProxyCommand and the Server's address filled in; options pass through.
- `phron server bmc show|enable|rotate|disable <server>`: the Server's virtual BMC. `enable` prints the Redfish address, login name and the password the API returns once; `rotate` issues a new password; `disable` turns it off; `show` never prints a password. `--output json` for a script. Requires `github.com/phron-net/api` v0.54.0.
- `tunnel.Open`: a WebSocket to any session route of the API (the console and the screen use it). `tunnel.Dial` is unchanged in what it does; its refusal messages for 403, 404 and 429 now read differently.

## 0.1.1

- `phron ssh-proxy` and `tunnel.Dial`: the WebSocket connection honours `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` (an `http://` proxy via `CONNECT`, with basic auth from the URL); before, only the sign-in request did.

## 0.1.0

- `phron ssh-proxy`: an SSH ProxyCommand that reaches a Server through the Phron API.

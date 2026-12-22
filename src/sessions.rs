//! The commands that hold a terminal or carry bytes (`ssh-proxy`, `server ssh`, `scp`, `console`, `vnc`; those of a
//! Sandbox are in [`crate::sandbox`]). They are listed and documented like every other command, and end the process
//! themselves: nothing of theirs is an API response to print.

use std::ffi::OsString;
use std::future::Future;
use std::io::{IsTerminal as _, Write as _};
use std::process::Stdio;
use std::time::Duration;

use clap::{Arg, ArgAction, value_parser};
use cli_engine::{CommandContext, CommandResult, CommandSpec, RuntimeCommandSpec, Tier};
use serde_json::{Map, Value, json};
use tokio::net::{TcpListener, TcpStream};

use crate::client::{Api, Server, error, usage};
use crate::sandbox;
use crate::tunnel::{self, End, Socket};

/// Ctrl+], the byte that leaves the console (as in telnet).
const LEAVE_CONSOLE: u8 = 0x1d;
/// The options of ssh(1) and scp(1) that take a value, by their letters.
pub const SSH_VALUE_FLAGS: &str = "BbcDEeFIiJLlmOoPpQRSWw";
pub const SCP_VALUE_FLAGS: &str = "cFiJloPS";

/// The command line with a `--` before what goes to ssh or scp: several of their options (`-o`, `-i`) are also flags of
/// phron's own, and must reach them as typed. ssh and scp have no `--long` options, so those stay phron's.
/// The program's own name is always `phron`: the framework takes another one, as of a renamed file, for an unknown command.
pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    if let Some(program) = args.first_mut() {
        *program = "phron".into();
    }
    // Only what stands before a `--` is phron's to read: after it, `server ssh` may be words of a command in a Sandbox.
    let own = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let Some((start, server_ssh)) = args[..own].windows(2).enumerate().find_map(|(i, pair)| {
        let group = pair[0].to_str()?;
        let command = pair[1].to_str()?;
        (matches!(group, "server" | "sandbox") && matches!(command, "ssh" | "scp"))
            .then(|| (i + 2, group == "server" && command == "ssh"))
    }) else {
        return args;
    };
    let word = |i: usize| args.get(i).and_then(|a| a.to_str());
    // After the Server for `server ssh`, which comes first; at once for the others, whose options may come before.
    let at = if !server_ssh {
        start
    } else if word(start).is_some_and(|server| !server.starts_with('-')) {
        start + 1
    } else {
        return args;
    };
    if word(at).is_some_and(|next| next != "-h" && !next.starts_with("--")) {
        args.insert(at, "--".into());
    }
    args
}

/// `phron ssh-proxy`, the SSH `ProxyCommand`.
pub fn ssh_proxy(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "ssh-proxy",
        "Carry SSH to a Server or a Sandbox through the API (an SSH ProxyCommand)",
    )
    .with_arg(
        Arg::new("server")
            .long("server")
            .required_unless_present("sandbox")
            .conflicts_with("sandbox")
            .value_name("SERVER_ID")
            .help("The Server's ID"),
    )
    .with_arg(
        Arg::new("sandbox")
            .long("sandbox")
            .value_name("SANDBOX_ID")
            .help("The Sandbox's ID, instead of --server"),
    )
    .with_arg(
        Arg::new("port")
            .long("port")
            .default_value("22")
            .value_parser(value_parser!(u16))
            .help("The Server's port (the tunnel allows 22)"),
    );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            if context.args.contains_key("sandbox") {
                return sandbox_proxy(&api, &text(&context.args, "sandbox")).await;
            }
            let server = text(&context.args, "server");
            if uuid::Uuid::parse_str(&server).is_err() {
                return Err(usage("--server must be the Server's ID (a UUID)"));
            }
            let port = context
                .args
                .get("port")
                .and_then(Value::as_u64)
                .unwrap_or(22);
            let socket = tunnel::open(
                &api,
                &format!("/servers/{server}/tunnel?port={port}"),
                "a tunnel to a Server",
            )
            .await?;
            tunnel::relay(
                socket,
                tokio::io::stdin(),
                tokio::io::stdout(),
                None,
                Duration::from_secs(2),
            )
            .await?;
            Ok(0)
        }
    })
}

/// SSH to a Sandbox. Every end of the connection says why, as a line a person reads in ssh's output.
async fn sandbox_proxy(api: &Api, id: &str) -> cli_engine::Result<i32> {
    if !sandbox::is_id(id) {
        return Err(usage("--sandbox must be the Sandbox's ID (a UUID)"));
    }
    let socket = tunnel::open(api, &format!("/sandboxes/{id}/ssh"), "SSH to a Sandbox").await?;
    let end = tunnel::relay(
        socket,
        tokio::io::stdin(),
        tokio::io::stdout(),
        None,
        Duration::from_secs(2),
    )
    .await;
    match end {
        Ok(End::Dropped) => {
            eprintln!(
                "phron: the connection was lost, for example because the API restarted. Connect again."
            );
            Ok(1)
        }
        Ok(_) => Ok(0),
        Err(e) => {
            eprintln!("phron: {}", sandbox::with_resume_hint(&e.to_string(), id));
            Ok(1)
        }
    }
}

/// `phron server bmc show`: the virtual BMC as the Server states it, never a password.
pub fn bmc_show(api: Api) -> RuntimeCommandSpec {
    let spec = CommandSpec::new(
        "show",
        "Show a Server's virtual BMC: on or off, its address and login name",
    )
    .with_system("phron")
    .no_auth(true)
    .with_tier(Tier::Read)
    .with_arg(server_arg());
    RuntimeCommandSpec::new_with_context(spec, move |context: CommandContext| {
        let api = api.clone();
        async move {
            let server = api.find_server(&text(&context.args, "server")).await?;
            let found = api
                .call("ServerService/GetServer", &json!({ "serverId": server.id }))
                .await?;
            let bmc = &found["server"]["bmc"];
            Ok::<_, cli_engine::CliCoreError>(CommandResult::new(json!({
                "server_id": server.id,
                "enabled": bmc["enabled"].as_bool().unwrap_or(false),
                "address": bmc["address"].as_str().unwrap_or_default(),
                "username": bmc["username"].as_str().unwrap_or_default(),
            })))
        }
    })
}

/// The session commands of `phron server`.
pub fn server_commands(api: Api) -> Vec<RuntimeCommandSpec> {
    vec![
        console(api.clone()),
        vnc(api.clone()),
        ssh(api.clone()),
        scp(api),
    ]
}

fn console(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "console",
        "Attach your terminal to a Server's serial console; Ctrl+] leaves",
    )
    .with_arg(server_arg());
    session(spec, move |context| {
        let api = api.clone();
        async move {
            if !std::io::stdin().is_terminal() {
                return Err(usage("server console needs a terminal on standard input"));
            }
            let server = running(&api, &text(&context.args, "server")).await?;
            let socket = tunnel::open(
                &api,
                &format!("/servers/{}/console", server.id),
                "the serial console",
            )
            .await?;
            let raw = RawTerminal::enter()?;
            let end = tunnel::relay(
                socket,
                tokio::io::stdin(),
                tokio::io::stdout(),
                Some(LEAVE_CONSOLE),
                Duration::ZERO,
            )
            .await;
            drop(raw);
            if end? == End::Left {
                eprintln!("phron: left the console");
            }
            Ok(0)
        }
    })
}

/// The terminal in raw mode until this is dropped.
struct RawTerminal;

impl RawTerminal {
    fn enter() -> cli_engine::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn vnc(api: Api) -> RuntimeCommandSpec {
    let spec = spec("vnc", "Show a Server's screen in a VNC viewer")
        .with_arg(server_arg())
        .with_arg(
            Arg::new("proxy-only")
                .long("proxy-only")
                .action(ArgAction::SetTrue)
                .help("Listen and print the address for a viewer of your choice, instead of starting one"),
        )
        .with_arg(
            Arg::new("port")
                .long("port")
                .default_value("0")
                .value_parser(value_parser!(u16))
                .help("The loopback port to listen on (0 picks a free one)"),
        );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let server = running(&api, &text(&context.args, "server")).await?;
            let proxy_only = context.args.get("proxy-only").and_then(Value::as_bool) == Some(true);
            let port = context
                .args
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|port| u16::try_from(port).ok())
                .unwrap_or(0);
            show_screen(api, server, proxy_only, port).await
        }
    })
}

async fn show_screen(
    api: Api,
    server: Server,
    proxy_only: bool,
    port: u16,
) -> cli_engine::Result<i32> {
    let path = format!("/servers/{}/vnc", server.id);
    // The first session opens before anything is printed or started: a refusal is an error here, not an address that a
    // viewer then fails to reach.
    let first = tunnel::open(&api, &path, "the screen").await?;
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let address = listener.local_addr()?;
    let (mut viewer, mut first) = if proxy_only {
        println!("{address}");
        eprintln!(
            "phron: relaying the screen of {}; connect a VNC viewer to {address}. Ctrl+C stops it.",
            server.label()
        );
        // Each connection opens its own: one held idle here would be closed before a viewer arrives.
        drop(first);
        (None, None)
    } else {
        let viewer = start_viewer(address.port())?;
        eprintln!(
            "phron: relaying the screen of {} to {address}",
            server.label()
        );
        (Some(viewer), Some(first))
    };
    loop {
        let exited = async {
            match viewer.as_mut() {
                Some(child) => child.wait().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            accepted = listener.accept() => {
                let (local, _) = accepted?;
                let (api, path, ready) = (api.clone(), path.clone(), first.take());
                tokio::spawn(async move {
                    if let Err(e) = carry_screen(api, path, ready, local).await {
                        eprintln!("phron: {e}");
                    }
                });
            }
            status = exited => return Ok(status?.code().unwrap_or(1)),
        }
    }
}

async fn carry_screen(
    api: Api,
    path: String,
    ready: Option<Socket>,
    local: TcpStream,
) -> cli_engine::Result<()> {
    let socket = match ready {
        Some(socket) => socket,
        None => tunnel::open(&api, &path, "the screen").await?,
    };
    let (read, write) = local.into_split();
    tunnel::relay(socket, read, write, None, Duration::ZERO).await?;
    Ok(())
}

/// remote-viewer takes a `vnc://` URL; vncviewer (TigerVNC, RealVNC) takes `host::port` for an absolute port.
fn start_viewer(port: u16) -> cli_engine::Result<tokio::process::Child> {
    let viewers = [
        ("remote-viewer", format!("vnc://127.0.0.1:{port}")),
        ("vncviewer", format!("127.0.0.1::{port}")),
    ];
    for (name, target) in viewers {
        match tokio::process::Command::new(name)
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
        {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(error("unavailable", format!("could not start {name}: {e}")));
            }
        }
    }
    Err(error(
        "not_found",
        "no VNC viewer is on the PATH (remote-viewer or vncviewer); install one, or use --proxy-only and connect your viewer to the address it prints",
    ))
}

fn ssh(api: Api) -> RuntimeCommandSpec {
    let spec = spec("ssh", "Run ssh to a Server, by its ID or name")
        .with_long(
            "phron server ssh [user@]<server> [-- ssh options] [command]\n\nRuns ssh to the Server's address with `phron ssh-proxy` as its ProxyCommand, so no SSH configuration is needed.",
        )
        .with_arg(
            Arg::new("target")
                .required(true)
                .value_name("[USER@]SERVER")
                .help("The Server, by ID or name"),
        )
        .with_arg(
            Arg::new("rest")
                .value_name("ARGS")
                .num_args(0..)
                .trailing_var_arg(true)
                .allow_hyphen_values(true)
                .help("Options of ssh, then the command to run"),
        );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let target = text(&context.args, "target");
            let (login, reference) = split_login(&target);
            let (options, command) =
                split_args(&list(&context.args, "rest"), SSH_VALUE_FLAGS, true);
            let server = reachable(&api, reference).await?;
            let destination = match login {
                Some(login) => format!("{login}@{}", server.ssh_address),
                None => server.ssh_address.clone(),
            };
            let mut argv = vec!["-o".to_string(), proxy_option(&own_path()?, &server.id)];
            argv.extend(options);
            argv.push(destination);
            argv.extend(command);
            run_child("ssh", &argv)
        }
    })
}

fn scp(api: Api) -> RuntimeCommandSpec {
    let spec = spec("scp", "Copy files to or from a Server with scp")
        .with_long(
            "phron server scp [scp options] <source> ... <target>\n\nAn operand that names the Server is written [user@]<server>:<path>, and its address is filled in.",
        )
        .with_arg(
            Arg::new("args")
                .required(true)
                .value_name("ARGS")
                .num_args(1..)
                .trailing_var_arg(true)
                .allow_hyphen_values(true)
                .help("Options of scp, then the sources and the target"),
        );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let (options, mut operands) =
                split_args(&list(&context.args, "args"), SCP_VALUE_FLAGS, false);
            if operands.len() < 2 {
                return Err(usage(
                    "want: phron server scp [scp options] <source> ... <target>",
                ));
            }
            let remotes: Vec<(usize, Remote)> = operands
                .iter()
                .enumerate()
                .filter_map(|(i, operand)| remote_operand(operand).map(|remote| (i, remote)))
                .collect();
            // One ProxyCommand names one Server, so a copy is to or from one Server.
            let mut server: Option<Server> = None;
            for (_, remote) in &remotes {
                let found = reachable(&api, &remote.server).await?;
                if server.as_ref().is_some_and(|s| s.id != found.id) {
                    return Err(usage("scp copies to or from one Server at a time"));
                }
                server = Some(found);
            }
            let Some(server) = server else {
                return Err(usage(
                    "no operand names a Server; write one as [user@]<server>:<path>",
                ));
            };
            for (i, remote) in &remotes {
                operands[*i] = scp_operand(remote, &server.ssh_address);
            }
            let mut argv = vec!["-o".to_string(), proxy_option(&own_path()?, &server.id)];
            argv.extend(options);
            argv.extend(operands);
            run_child("scp", &argv)
        }
    })
}

fn spec(name: &str, short: &str) -> CommandSpec {
    CommandSpec::new(name, short)
        .with_system("phron")
        .no_auth(true)
        .with_tier(Tier::Mutate)
        .mutates(true)
}

/// A command that does its own input and output, then exits with the status `run` gives.
pub fn session<F, Fut>(spec: CommandSpec, run: F) -> RuntimeCommandSpec
where
    F: Fn(CommandContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = cli_engine::Result<i32>> + Send + 'static,
{
    RuntimeCommandSpec::new_with_context(spec, move |context: CommandContext| {
        let running = run(context);
        async move {
            match running.await {
                Ok(code) => {
                    let _ = std::io::stdout().flush();
                    std::process::exit(code)
                }
                Err(e) => Err::<CommandResult, _>(e),
            }
        }
    })
}

fn server_arg() -> Arg {
    Arg::new("server")
        .required(true)
        .value_name("SERVER")
        .help("The Server, by ID or name")
}

pub fn text(args: &Map<String, Value>, name: &str) -> String {
    args.get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// An argument that takes several values: one is given as a string, more as an array.
pub fn list(args: &Map<String, Value>, name: &str) -> Vec<String> {
    match args.get(name) {
        Some(Value::String(one)) => vec![one.clone()],
        Some(Value::Array(many)) => many
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

async fn running(api: &Api, reference: &str) -> cli_engine::Result<Server> {
    let server = api.find_server(reference).await?;
    if server.state == "SERVER_STATE_RUNNING" {
        return Ok(server);
    }
    let state = server
        .state
        .strip_prefix("SERVER_STATE_")
        .unwrap_or("not running")
        .to_ascii_lowercase();
    Err(error(
        "failed_precondition",
        format!(
            "{} is {state}; start it first with: phron server start {reference}",
            server.label()
        ),
    ))
}

async fn reachable(api: &Api, reference: &str) -> cli_engine::Result<Server> {
    let server = running(api, reference).await?;
    if server.ssh_address.is_empty() {
        return Err(error(
            "failed_precondition",
            format!("{} has no address yet", server.label()),
        ));
    }
    Ok(server)
}

pub fn split_login(target: &str) -> (Option<&str>, &str) {
    match target.split_once('@') {
        Some((login, server)) => (Some(login), server),
        None => (None, target),
    }
}

/// The arguments of ssh or scp as their options, each with its value, and the rest. An option may come among the rest.
/// With `command` (ssh), the first operand starts the remote command, and it and everything after it are the rest, as ssh
/// itself reads them. A `--` ends the options.
pub fn split_args(args: &[String], value_flags: &str, command: bool) -> (Vec<String>, Vec<String>) {
    let mut options = Vec::new();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            rest.extend_from_slice(&args[i + 1..]);
            break;
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            if command {
                rest.extend_from_slice(&args[i..]);
                break;
            }
            rest.push(arg.clone());
        } else {
            options.push(arg.clone());
            if needs_value(&arg[1..], value_flags) && i + 1 < args.len() {
                i += 1;
                options.push(args[i].clone());
            }
        }
        i += 1;
    }
    (options, rest)
}

/// Whether the letters of one option argument end with an option whose value is the next argument. A value written after
/// the letter (`-p2222`) is in the same argument.
fn needs_value(flags: &str, value_flags: &str) -> bool {
    flags
        .char_indices()
        .find(|(_, flag)| value_flags.contains(*flag))
        .is_some_and(|(i, flag)| i + flag.len_utf8() == flags.len())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Remote {
    pub user: Option<String>,
    /// The Server, or the Sandbox, as typed.
    pub server: String,
    pub path: String,
}

/// An scp operand that names a Server, `[user@]<server>:<path>`. scp's own rule decides it: a colon before any slash names
/// a host, and any other operand is a local path.
pub fn remote_operand(operand: &str) -> Option<Remote> {
    let (host, path) = operand.split_once(':')?;
    if host.contains('/') {
        return None;
    }
    let (user, server) = split_login(host);
    (!server.is_empty()).then(|| Remote {
        user: user.map(str::to_string),
        server: server.to_string(),
        path: path.to_string(),
    })
}

/// The operand with the Server's address, bracketed as scp reads an IPv6 host.
fn scp_operand(remote: &Remote, address: &str) -> String {
    let host = format!("[{address}]");
    match &remote.user {
        Some(user) => format!("{user}@{host}:{}", remote.path),
        None => format!("{host}:{}", remote.path),
    }
}

pub fn own_path() -> cli_engine::Result<String> {
    Ok(std::env::current_exe()?.to_string_lossy().into_owned())
}

/// The ssh option that runs this program's `ssh-proxy` to the Server. ssh runs a `ProxyCommand` through a shell and
/// expands `%` tokens in it, so the path is quoted for the shell and each `%` doubled.
fn proxy_option(program: &str, server_id: &str) -> String {
    proxy_command(program, &format!("--server {server_id}"))
}

/// The ssh option that runs this program's `ssh-proxy` with `target`.
pub fn proxy_command(program: &str, target: &str) -> String {
    let command = format!("{} ssh-proxy {target}", shell_quote(program));
    format!("ProxyCommand={}", command.replace('%', "%%"))
}

fn shell_quote(word: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", word.replace('"', "\\\""))
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

pub fn run_child(program: &str, argv: &[String]) -> cli_engine::Result<i32> {
    std::process::Command::new(program)
        .args(argv)
        .status()
        .map(|status| status.code().unwrap_or(1))
        .map_err(|e| error("unavailable", format!("could not run {program}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    #[test]
    fn ssh_reads_options_then_the_command() {
        let (options, command) = split_args(
            &args(&["-p", "2222", "-vN", "-oUser=x", "uptime", "-a"]),
            SSH_VALUE_FLAGS,
            true,
        );
        assert_eq!(options, args(&["-p", "2222", "-vN", "-oUser=x"]));
        assert_eq!(command, args(&["uptime", "-a"]));
        let (options, command) = split_args(&args(&["-A", "--", "-x"]), SSH_VALUE_FLAGS, true);
        assert_eq!(options, args(&["-A"]));
        assert_eq!(command, args(&["-x"]));
    }

    #[test]
    fn scp_takes_options_among_the_operands() {
        let (options, operands) = split_args(
            &args(&["-r", "a", "-i", "key", "web:b"]),
            SCP_VALUE_FLAGS,
            false,
        );
        assert_eq!(options, args(&["-r", "-i", "key"]));
        assert_eq!(operands, args(&["a", "web:b"]));
    }

    #[test]
    fn a_colon_before_any_slash_names_a_server() {
        assert_eq!(
            remote_operand("debian@web:/tmp/x"),
            Some(Remote {
                user: Some("debian".to_string()),
                server: "web".to_string(),
                path: "/tmp/x".to_string(),
            })
        );
        assert_eq!(remote_operand("./a:b"), None);
        assert_eq!(remote_operand("plain"), None);
        assert_eq!(
            scp_operand(&remote_operand("web:x").unwrap(), "2001:db8::2"),
            "[2001:db8::2]:x"
        );
    }

    #[test]
    fn options_of_ssh_and_scp_are_kept_from_phrons_own_flags() {
        let line = |words: &[&str]| -> Vec<String> {
            arguments(words.iter().map(OsString::from))
                .into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        for (typed, read) in [
            (
                "phron server ssh web -i key",
                "phron server ssh web -- -i key",
            ),
            (
                "phron server ssh web uptime",
                "phron server ssh web -- uptime",
            ),
            ("phron server ssh web", "phron server ssh web"),
            (
                "phron server ssh web -- -o A=b",
                "phron server ssh web -- -o A=b",
            ),
            ("phron server ssh --help", "phron server ssh --help"),
            (
                "phron server scp -i key a web:",
                "phron server scp -- -i key a web:",
            ),
            ("phron server scp --help", "phron server scp --help"),
            ("phron server list -o json", "phron server list -o json"),
            (
                "phron sandbox ssh id uptime",
                "phron sandbox ssh -- id uptime",
            ),
            (
                "phron sandbox ssh -l root id rsync --server",
                "phron sandbox ssh -- -l root id rsync --server",
            ),
            (
                "phron sandbox scp -r a id:b",
                "phron sandbox scp -- -r a id:b",
            ),
            ("phron sandbox ssh --help", "phron sandbox ssh --help"),
            (
                "phron sandbox exec id -- echo server ssh web -v",
                "phron sandbox exec id -- echo server ssh web -v",
            ),
        ] {
            let typed: Vec<&str> = typed.split(' ').collect();
            assert_eq!(line(&typed).join(" "), read);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn the_proxy_command_survives_the_shell_and_ssh() {
        assert_eq!(
            proxy_option("/opt/it's 100%/phron", "id"),
            r"ProxyCommand='/opt/it'\''s 100%%/phron' ssh-proxy --server id"
        );
    }
}

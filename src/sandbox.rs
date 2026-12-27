//! `phron sandbox exec`, `files`, `ssh`, `scp` and `ssh-config`: what is run in a Sandbox, its files, and ssh to it.
//! These are the commands that are not one operation of the API each. A Sandbox operation of the public API has its
//! command in [`crate::ops`] like every other operation.

use std::collections::BTreeMap;
use std::io::{IsTerminal as _, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use clap::{Arg, ArgAction, value_parser};
use cli_engine::{
    Alignment, CommandContext, CommandResult, CommandSpec, RuntimeCommandSpec, TableColumn, Tier,
};
use serde_json::{Map, Value, json};
use tempfile::TempPath;
use tokio_util::io::ReaderStream;

use crate::client::{Api, error, usage};
use crate::commands::confirm;
use crate::envd::Envd;
use crate::sessions::{
    Remote, SCP_VALUE_FLAGS, SSH_VALUE_FLAGS, list, own_path, proxy_command, remote_operand,
    run_child, session, split_args, split_login, text,
};

const PROCESS: &str = "process.Process";
const FILESYSTEM: &str = "filesystem.Filesystem";
/// The login when the caller names none. ssh would send the local user's name, which a Sandbox does not have; this name
/// asks the Sandbox for its default account.
pub(crate) const DEFAULT_LOGIN: &str = "phron-default";
const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
/// The most of an answer that is read as a host key or a refusal.
const HOST_KEY_ANSWER: usize = 4 * 1024;

/// Whether `id` is a Sandbox's ID as the API writes one. It is put into an address and into a shell command.
pub fn is_id(id: &str) -> bool {
    id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()
}

/// A refusal that asks for the Sandbox to be resumed, with the command that does it.
pub fn with_resume_hint(sentence: &str, id: &str) -> String {
    if sentence.contains("Resume it") {
        format!("{sentence} Run: phron sandbox resume {id}")
    } else {
        sentence.to_string()
    }
}

/// The commands directly under `phron sandbox`.
pub fn commands(api: Api) -> Vec<RuntimeCommandSpec> {
    vec![
        exec(api.clone()),
        ssh(api.clone()),
        scp(api.clone()),
        crate::ssh_config::command(api),
    ]
}

/// The commands of `phron sandbox files`.
pub fn file_commands(api: Api) -> Vec<RuntimeCommandSpec> {
    vec![
        ls(api.clone()),
        stat(api.clone()),
        cat(api.clone()),
        upload(api.clone()),
        download(api.clone()),
        mkdir(api.clone()),
        mv(api.clone()),
        rm(api.clone()),
        watch(api),
    ]
}

pub(crate) fn spec(name: &str, short: &str, tier: Tier) -> CommandSpec {
    CommandSpec::new(name, short)
        .with_system("phron")
        .no_auth(true)
        .with_tier(tier)
        .mutates(tier != Tier::Read)
}

/// A command whose answer is printed as every other command's is.
pub(crate) fn answering<F, Fut>(spec: CommandSpec, run: F) -> RuntimeCommandSpec
where
    F: Fn(CommandContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = cli_engine::Result<Value>> + Send + 'static,
{
    RuntimeCommandSpec::new_with_context(spec, move |context: CommandContext| {
        let running = run(context);
        async move { Ok::<_, cli_engine::CliCoreError>(CommandResult::new(running.await?)) }
    })
}

/// The columns of a change, with those `--dry-run` answers.
fn changed(mut columns: Vec<TableColumn>) -> Vec<TableColumn> {
    for (field, header) in [("command", "Command"), ("action", "Action")] {
        columns.push(TableColumn::new(field, header).hide_when_empty(true));
    }
    columns
}

pub(crate) fn column(field: &str, header: &str) -> TableColumn {
    TableColumn::new(field, header).hide_when_empty(true)
}

fn entry_columns() -> Vec<TableColumn> {
    vec![
        column("type", "Type"),
        column("size", "Size").align(Alignment::Right),
        column("permissions", "Permissions"),
        column("path", "Path").essential(true),
    ]
}

fn entry_view() -> Vec<TableColumn> {
    let mut columns = entry_columns();
    columns.extend([
        column("owner", "Owner"),
        column("group", "Group"),
        column("modifiedTime", "Modified time"),
        column("symlinkTarget", "Symlink target"),
    ]);
    vec![column("entry", "Entry").nested(columns)]
}

pub(crate) fn id_arg() -> Arg {
    Arg::new("sandbox")
        .required(true)
        .value_name("ID")
        .help("The Sandbox's ID")
}

fn path_arg(id: &'static str, name: &'static str, help: &'static str) -> Arg {
    Arg::new(id).required(true).value_name(name).help(help)
}

pub(crate) fn sandbox_id(args: &Map<String, Value>) -> cli_engine::Result<String> {
    let id = text(args, "sandbox");
    if is_id(&id) {
        Ok(id)
    } else {
        Err(usage("want the Sandbox's ID (a UUID)"))
    }
}

async fn open(api: &Api, args: &Map<String, Value>) -> cli_engine::Result<Envd> {
    Envd::open(api, &sandbox_id(args)?).await
}

fn exec(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "exec",
        "Run a command in a Sandbox, print its output as it comes and exit with its status",
        Tier::Mutate,
    )
    .with_long(
        "phron sandbox exec ID [--cwd DIR] [--env NAME=VALUE ...] -- COMMAND [ARG ...]\n\nThe command's standard input is empty. Its exit status is phron's (1 when it was killed). It starts in the Sandbox's home directory unless --cwd names another. It runs in the Sandbox, so stopping phron does not stop it. It needs a Role that may act on the Sandbox.",
    )
    .with_arg(id_arg())
    .with_arg(
        Arg::new("cwd")
            .long("cwd")
            .value_name("DIR")
            .help("The directory the command starts in; the Sandbox's default when left out"),
    )
    .with_arg(
        Arg::new("env")
            .long("env")
            .value_name("NAME=VALUE")
            .action(ArgAction::Append)
            .help("A variable for the command; repeat for more"),
    )
    .with_arg(
        Arg::new("argv")
            .required(true)
            .value_name("COMMAND")
            .num_args(1..)
            .last(true)
            .help("The command and its arguments, after --"),
    );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let process = process_config(
                &list(&context.args, "argv"),
                context.args.get("cwd"),
                &list(&context.args, "env"),
            )?;
            let envd = open(&api, &context.args).await?;
            run_process(
                &envd,
                process,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            )
            .await
        }
    })
}

/// The process to start: the command, the directory it starts in when one is named, and its variables.
pub(crate) fn process_config(
    argv: &[String],
    cwd: Option<&Value>,
    env: &[String],
) -> cli_engine::Result<Value> {
    let Some((program, arguments)) = argv.split_first() else {
        return Err(usage("exec needs -- and the command after it"));
    };
    let mut process = json!({ "cmd": program, "args": arguments, "envs": env_pairs(env)? });
    if let Some(cwd) = cwd {
        process["cwd"] = cwd.clone();
    }
    Ok(process)
}

/// The `--env` values, each `NAME=VALUE`.
fn env_pairs(pairs: &[String]) -> cli_engine::Result<BTreeMap<String, String>> {
    pairs
        .iter()
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) if !name.is_empty() => Ok((name.to_string(), value.to_string())),
            _ => Err(usage(format!("--env {pair:?} is not NAME=VALUE"))),
        })
        .collect()
}

/// Starts `process` with no standard input, carries its output to `stdout` and `stderr`, and gives its exit status.
pub(crate) async fn run_process<O: Write + Send, E: Write + Send>(
    envd: &Envd,
    process: Value,
    stdout: &mut O,
    stderr: &mut E,
) -> cli_engine::Result<i32> {
    let mut messages = envd
        .stream(
            &format!("{PROCESS}/Start"),
            &json!({ "process": process, "stdin": false }),
        )
        .await?;
    let mut end = Value::Null;
    while let Some(message) = messages.next().await? {
        let event = &message["event"];
        let data = &event["data"];
        for output in ["stdout", "pty"] {
            write_bytes(stdout, &data[output])?;
        }
        write_bytes(stderr, &data["stderr"])?;
        if let Some(ended) = event.get("end") {
            end = ended.clone();
        }
    }
    if end["exited"].as_bool() != Some(true) {
        let status = end["status"]
            .as_str()
            .unwrap_or("the stream ended before the command did");
        return Err(error(
            "aborted",
            format!("the command did not exit: {status}"),
        ));
    }
    // An exit code of 0 is left out.
    let code = end["exitCode"].as_i64().unwrap_or(0);
    Ok(u8::try_from(code).map_or(1, i32::from))
}

fn write_bytes<W: Write>(to: &mut W, encoded: &Value) -> cli_engine::Result<()> {
    if let Some(encoded) = encoded.as_str() {
        let bytes = STANDARD.decode(encoded).map_err(|e| {
            error(
                "internal",
                format!("the Sandbox's output cannot be read: {e}"),
            )
        })?;
        to.write_all(&bytes)?;
        to.flush()?;
    }
    Ok(())
}

/// A unary call of the Sandbox's filesystem service.
async fn filesystem(envd: &Envd, method: &str, request: Value) -> cli_engine::Result<Value> {
    envd.call(&format!("{FILESYSTEM}/{method}"), &request).await
}

fn ls(api: Api) -> RuntimeCommandSpec {
    let spec = spec("ls", "List a directory in a Sandbox", Tier::Read)
        .with_view(vec![
            TableColumn::new("entries", "Entries").nested(entry_columns()),
        ])
        .with_arg(id_arg())
        .with_arg(path_arg("path", "PATH", "The directory, in the Sandbox"))
        .with_arg(
            Arg::new("depth")
                .long("depth")
                .default_value("1")
                .value_name("N")
                .value_parser(value_parser!(u32).range(1..=16))
                .help("How many levels to list, 1 to 16; 1 lists the directory's own entries"),
        );
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let depth = context
                .args
                .get("depth")
                .cloned()
                .unwrap_or_else(|| json!(1));
            let path = text(&context.args, "path");
            let mut answer =
                filesystem(&envd, "ListDir", json!({ "path": path, "depth": depth })).await?;
            if let Some(object) = answer.as_object_mut() {
                object.entry("entries").or_insert_with(|| json!([]));
            }
            Ok(answer)
        }
    })
}

fn stat(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "stat",
        "Show one file or directory in a Sandbox",
        Tier::Read,
    )
    .with_view(entry_view())
    .with_arg(id_arg())
    .with_arg(path_arg("path", "PATH", "The entry, in the Sandbox"));
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let path = text(&context.args, "path");
            filesystem(&envd, "Stat", json!({ "path": path })).await
        }
    })
}

fn cat(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "cat",
        "Write a file of a Sandbox to standard output",
        Tier::Read,
    )
    .with_arg(id_arg())
    .with_arg(path_arg("path", "PATH", "The file, in the Sandbox"));
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let response = envd.download(&text(&context.args, "path")).await?;
            copy(response, &mut std::io::stdout()).await?;
            Ok(0)
        }
    })
}

/// Writes the body of `response` to `to`, and gives the number of bytes.
async fn copy<W: Write + Send>(
    mut response: reqwest::Response,
    to: &mut W,
) -> cli_engine::Result<u64> {
    let mut written = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| error("unavailable", format!("the file broke off: {e}")))?
    {
        to.write_all(&chunk)?;
        written += chunk.len() as u64;
    }
    to.flush()?;
    Ok(written)
}

fn upload(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "upload",
        "Send a local file to a Sandbox, replacing what was there",
        Tier::Mutate,
    )
    .with_view(changed(vec![column("path", "Path")]))
    .with_arg(id_arg())
    .with_arg(path_arg(
        "local",
        "LOCAL",
        "The local file; - reads standard input",
    ))
    .with_arg(path_arg("remote", "REMOTE", "The file in the Sandbox"));
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let local = text(&context.args, "local");
            let remote = text(&context.args, "remote");
            // The local file is opened before anything is asked of the API.
            let body = if local == "-" {
                reqwest::Body::wrap_stream(ReaderStream::new(tokio::io::stdin()))
            } else {
                let file = tokio::fs::File::open(&local).await?;
                if file.metadata().await?.is_dir() {
                    return Err(usage(format!(
                        "upload sends one file; {local} is a directory"
                    )));
                }
                reqwest::Body::from(file)
            };
            let envd = open(&api, &context.args).await?;
            envd.upload(&remote, body).await?;
            Ok(json!({ "path": remote }))
        }
    })
}

fn download(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "download",
        "Read a file of a Sandbox into a local file",
        Tier::Read,
    )
    .with_view(vec![
        column("path", "Path"),
        column("bytes", "Bytes").align(Alignment::Right),
    ])
    .with_arg(id_arg())
    .with_arg(path_arg("remote", "REMOTE", "The file in the Sandbox"))
    .with_arg(path_arg(
        "local",
        "LOCAL",
        "The local file; - writes standard output",
    ));
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let local = text(&context.args, "local");
            let envd = open(&api, &context.args).await?;
            let response = envd.download(&text(&context.args, "remote")).await?;
            if local == "-" {
                // The file's bytes are the whole output.
                copy(response, &mut std::io::stdout()).await?;
                std::process::exit(0);
            }
            // Created only once the Sandbox has the file to give.
            let mut file = std::fs::File::create(&local)?;
            let bytes = copy(response, &mut file).await?;
            Ok(json!({ "path": local, "bytes": bytes }))
        }
    })
}

fn mkdir(api: Api) -> RuntimeCommandSpec {
    let spec = spec("mkdir", "Make a directory in a Sandbox", Tier::Mutate)
        .with_view(changed(entry_view()))
        .with_arg(id_arg())
        .with_arg(path_arg("path", "PATH", "The directory, in the Sandbox"));
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let path = text(&context.args, "path");
            filesystem(&envd, "MakeDir", json!({ "path": path })).await
        }
    })
}

fn mv(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "mv",
        "Move or rename a file or directory in a Sandbox",
        Tier::Mutate,
    )
    .with_view(changed(entry_view()))
    .with_arg(id_arg())
    .with_arg(path_arg("from", "FROM", "What to move, in the Sandbox"))
    .with_arg(path_arg("to", "TO", "Where to, in the Sandbox"));
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let source = text(&context.args, "from");
            let destination = text(&context.args, "to");
            filesystem(
                &envd,
                "Move",
                json!({ "source": source, "destination": destination }),
            )
            .await
        }
    })
}

fn rm(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "rm",
        "Remove a file or directory of a Sandbox",
        Tier::Destructive,
    )
    .with_view(changed(Vec::new()))
    .with_arg(id_arg())
    .with_arg(path_arg("path", "PATH", "What to remove, in the Sandbox"))
    .with_arg(
        Arg::new("yes")
            .long("yes")
            .action(ArgAction::SetTrue)
            .help("Do it without asking"),
    );
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let id = sandbox_id(&context.args)?;
            if context.args.get("yes").and_then(Value::as_bool) != Some(true) {
                confirm("sandbox files rm")?;
            }
            let envd = Envd::open(&api, &id).await?;
            let path = text(&context.args, "path");
            filesystem(&envd, "Remove", json!({ "path": path })).await
        }
    })
}

fn watch(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "watch",
        "Print each change under a path of a Sandbox until interrupted",
        Tier::Read,
    )
    .with_arg(id_arg())
    .with_arg(path_arg("path", "PATH", "The directory, in the Sandbox"))
    .with_arg(
        Arg::new("recursive")
            .long("recursive")
            .action(ArgAction::SetTrue)
            .help("Also the entries below the directories under PATH, up to 10,000 entries"),
    );
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let envd = open(&api, &context.args).await?;
            let path = text(&context.args, "path");
            let recursive = context.args.get("recursive").and_then(Value::as_bool) == Some(true);
            let format = context.middleware.output_format.as_str();
            let person =
                format == "human" || (format.is_empty() && std::io::stdout().is_terminal());
            watch_dir(
                &envd,
                json!({ "path": path, "recursive": recursive }),
                person,
                &mut std::io::stdout(),
            )
            .await?;
            Ok(0)
        }
    })
}

/// Prints each change as it comes: a line for a person, else one JSON object a line.
async fn watch_dir<W: Write + Send>(
    envd: &Envd,
    request: Value,
    person: bool,
    out: &mut W,
) -> cli_engine::Result<()> {
    let mut messages = envd
        .stream(&format!("{FILESYSTEM}/WatchDir"), &request)
        .await?;
    while let Some(message) = messages.next().await? {
        // The stream also carries its start and its keep-alives.
        let Some(event) = message.get("filesystem") else {
            continue;
        };
        if person {
            let kind = event["type"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches("EVENT_TYPE_")
                .to_ascii_lowercase();
            let name = event["name"].as_str().unwrap_or_default();
            writeln!(out, "{kind} {name}")?;
        } else {
            writeln!(out, "{event}")?;
        }
        out.flush()?;
    }
    Ok(())
}

/// The arguments of ssh and scp, all taken as typed.
fn passed_arg(help: &'static str) -> Arg {
    Arg::new("args")
        .required(true)
        .value_name("ARGS")
        .num_args(1..)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .help(help)
}

fn ssh(api: Api) -> RuntimeCommandSpec {
    let spec = spec("ssh", "Run ssh to a Sandbox, with its host key checked", Tier::Mutate)
        .with_long(
            "phron sandbox ssh [ssh options] [user@]ID [-- ssh options] [command]\n\nRuns your system's ssh over the API. The Sandbox's host key is read from the API and checked. With no login named, the Sandbox picks its default account. A port forward (-L, -D, -W) reaches the Sandbox's own localhost and nothing else; remote and agent forwarding are not offered. For an editor's remote mode, see `phron sandbox ssh-config`. For rsync: rsync -e \"phron sandbox ssh\" SRC ID:PATH\n\nAn open connection counts as use: a Sandbox with a forgotten session keeps running, and is billed, for up to 12 hours. A Sandbox has 4 places for terminals and SSH connections together. A paused Sandbox is not woken: resume it first. An open connection ends within a minute when your access ends; a new client secret does not end it, so delete a client whose secret leaked.",
        )
        .with_arg(passed_arg("Options of ssh, [user@]ID, then the command to run"));
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let line = SshLine::read(&list(&context.args, "args"))?;
            let known_hosts = pin_host_key(&api, &line.id).await?;
            let argv = ssh_argv(&own_path()?, &known_hosts.to_string_lossy(), line);
            run_child("ssh", &argv)
        }
    })
}

/// What `phron sandbox ssh` was given.
#[derive(Debug, PartialEq, Eq)]
struct SshLine {
    login: Option<String>,
    id: String,
    options: Vec<String>,
    command: Vec<String>,
}

fn drop_separator(args: &[String]) -> &[String] {
    match args.first() {
        Some(first) if first == "--" => &args[1..],
        _ => args,
    }
}

impl SshLine {
    /// ssh options may come before the ID, so that `rsync -e` works.
    fn read(args: &[String]) -> cli_engine::Result<Self> {
        let want = "want: phron sandbox ssh [ssh options] [user@]ID [-- ssh options] [command]";
        let (mut options, rest) = split_args(drop_separator(args), SSH_VALUE_FLAGS, true);
        let Some((target, rest)) = rest.split_first() else {
            return Err(usage(want));
        };
        let (login, id) = split_login(target);
        if !is_id(id) {
            return Err(usage(want));
        }
        let (more, command) = split_args(drop_separator(rest), SSH_VALUE_FLAGS, true);
        options.extend(more);
        Ok(Self {
            login: login.map(str::to_string),
            id: id.to_string(),
            options,
            command,
        })
    }
}

/// The options that reach the Sandbox and trust only its host key. They come first: ssh takes the first value of an
/// option, so neither the caller's options nor a configuration file can switch the check off.
pub(crate) fn pin_options(program: &str, id: &str, known_hosts: &str) -> Vec<String> {
    [
        proxy_command(program, &format!("--sandbox {id}")),
        format!("UserKnownHostsFile=\"{}\"", known_hosts.replace('%', "%%")),
        format!("GlobalKnownHostsFile={NULL_DEVICE}"),
        "StrictHostKeyChecking=yes".to_string(),
        format!("HostKeyAlias={id}"),
        "UpdateHostKeys=no".to_string(),
    ]
    .into_iter()
    .flat_map(|option| ["-o".to_string(), option])
    .collect()
}

/// The arguments of the ssh that reaches the Sandbox. The default login comes after the caller's options, so that their
/// `-l` wins.
fn ssh_argv(program: &str, known_hosts: &str, line: SshLine) -> Vec<String> {
    let mut argv = pin_options(program, &line.id, known_hosts);
    argv.extend(line.options);
    let destination = match line.login {
        Some(login) => format!("{login}@{}", line.id),
        None => {
            argv.extend(["-o".to_string(), format!("User={DEFAULT_LOGIN}")]);
            line.id
        }
    };
    argv.push(destination);
    argv.extend(line.command);
    argv
}

fn scp(api: Api) -> RuntimeCommandSpec {
    let spec = spec("scp", "Copy files to or from a Sandbox with scp", Tier::Mutate)
        .with_long(
            "phron sandbox scp [scp options] [[user@]ID:]path ... [[user@]ID:]path\n\nRuns your system's scp over the API. An operand in the Sandbox is written [user@]ID:path. What `phron sandbox ssh --help` says about the host key, logins and billing holds here too.\n\nFor a folder of many small files, send one archive instead: scp waits for the Sandbox's reply several times for each file. This copies the folder notes into the Sandbox's home folder:\n\n  tar -cz notes | phron sandbox ssh ID 'tar -xz'",
        )
        .with_arg(passed_arg("Options of scp, then the sources and the target"));
    session(spec, move |context| {
        let api = api.clone();
        async move {
            let line = ScpLine::read(&list(&context.args, "args"))?;
            let known_hosts = pin_host_key(&api, &line.id).await?;
            let argv = scp_argv(&own_path()?, &known_hosts.to_string_lossy(), line);
            run_child("scp", &argv)
        }
    })
}

/// What `phron sandbox scp` was given.
#[derive(Debug)]
struct ScpLine {
    id: String,
    /// Whether an operand names a login.
    named: bool,
    options: Vec<String>,
    operands: Vec<String>,
}

impl ScpLine {
    fn read(args: &[String]) -> cli_engine::Result<Self> {
        let (options, operands) = split_args(drop_separator(args), SCP_VALUE_FLAGS, false);
        if operands.len() < 2 {
            return Err(usage(
                "want: phron sandbox scp [scp options] [[user@]ID:]path ... [[user@]ID:]path",
            ));
        }
        let mut id: Option<String> = None;
        let mut named = false;
        for Remote { user, server, .. } in operands.iter().filter_map(|o| remote_operand(o)) {
            if !is_id(&server) {
                return Err(usage("write a Sandbox's file as [user@]ID:path"));
            }
            if id.as_ref().is_some_and(|id| *id != server) {
                return Err(usage("scp copies to or from one Sandbox at a time"));
            }
            named |= user.is_some();
            id = Some(server);
        }
        let Some(id) = id else {
            return Err(usage(
                "no operand names a Sandbox; write one as [user@]ID:path",
            ));
        };
        Ok(Self {
            id,
            named,
            options,
            operands,
        })
    }
}

/// scp passes a user written in an operand after these options, so the default login is given only when no operand names
/// one.
fn scp_argv(program: &str, known_hosts: &str, line: ScpLine) -> Vec<String> {
    let mut argv = pin_options(program, &line.id, known_hosts);
    if !line.named {
        argv.extend(["-o".to_string(), format!("User={DEFAULT_LOGIN}")]);
    }
    argv.extend(line.options);
    argv.extend(line.operands);
    argv
}

/// A `known_hosts` file holding only the Sandbox's host key, read from the API. It is removed when dropped.
async fn pin_host_key(api: &Api, id: &str) -> cli_engine::Result<TempPath> {
    let key = host_key(api, id).await?;
    let mut file = tempfile::Builder::new()
        .prefix("phron-known-hosts-")
        .tempfile()?;
    writeln!(file, "{id} {key}")?;
    // Closed, so that ssh can read it on every system.
    Ok(file.into_temp_path())
}

/// `GET /sandboxes/{id}/ssh/host-key`: one `ssh-ed25519` line, or the refusal's sentence.
pub(crate) async fn host_key(api: &Api, id: &str) -> cli_engine::Result<String> {
    let mut response = api.get(&format!("/sandboxes/{id}/ssh/host-key")).await?;
    let status = response.status();
    let mut body = Vec::new();
    while body.len() < HOST_KEY_ANSWER {
        let chunk = response
            .chunk()
            .await
            .map_err(|e| error("unavailable", format!("could not read the host key: {e}")))?;
        let Some(chunk) = chunk else {
            break;
        };
        body.extend_from_slice(&chunk);
    }
    body.truncate(HOST_KEY_ANSWER);
    let body = String::from_utf8_lossy(&body);
    if status != reqwest::StatusCode::OK {
        let refusal: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let code = refusal["code"].as_str().unwrap_or("unavailable");
        let sentence = refusal["message"].as_str().unwrap_or(body.trim());
        return Err(if sentence.is_empty() {
            error(code, format!("the API refused the host key ({status})"))
        } else {
            error(code, with_resume_hint(sentence, id))
        });
    }
    // One line only: a second would be a second known_hosts entry.
    let line = body.strip_suffix('\n').unwrap_or(&body);
    let is_key = line.strip_prefix("ssh-ed25519 ").is_some_and(|key| {
        !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    });
    if !is_key {
        return Err(error("internal", "the API's answer is not an SSH host key"));
    }
    Ok(line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Config;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const ID: &str = "0199b0a0-0000-7000-8000-000000000001";

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    fn envelope(flags: u8, message: &Value) -> Vec<u8> {
        let message = message.to_string();
        let mut frame = vec![flags];
        frame.extend_from_slice(&u32::try_from(message.len()).unwrap().to_be_bytes());
        frame.extend_from_slice(message.as_bytes());
        frame
    }

    /// The API and a Sandbox's services on one stand-in.
    async fn stand_in() -> (MockServer, Api) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "access_token": "tok" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/zonhoren.phron.v1.SandboxService/ListSandboxPorts"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "accessToken": "token-123" })),
            )
            .mount(&server)
            .await;
        let api = Api::new(Config {
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            endpoint: server.uri(),
            token_url: format!("{}/oauth/token", server.uri()),
        })
        .unwrap()
        .with_sandbox_services_at(server.uri());
        (server, api)
    }

    async fn streams(server: &MockServer, rpc: &str, messages: &[Value], end: Value) {
        let mut body: Vec<u8> = messages.iter().flat_map(|m| envelope(0, m)).collect();
        body.extend(envelope(2, &end));
        Mock::given(method("POST"))
            .and(path(format!("/{rpc}")))
            .and(header("x-access-token", "token-123"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/connect+json"))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn exec_carries_each_stream_and_gives_the_commands_status() {
        let (server, api) = stand_in().await;
        let messages = [
            json!({ "event": { "start": { "pid": 42 } } }),
            json!({ "event": { "data": { "stdout": STANDARD.encode("hello\n") } } }),
            json!({ "event": { "data": { "stderr": STANDARD.encode("warn\n") } } }),
            json!({ "event": { "end": { "exitCode": 3, "exited": true } } }),
        ];
        streams(&server, "process.Process/Start", &messages, json!({})).await;
        let envd = Envd::open(&api, ID).await.unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let process = json!({ "cmd": "sh" });
        let code = run_process(&envd, process, &mut out, &mut err)
            .await
            .unwrap();
        assert_eq!(code, 3);
        assert_eq!(out, b"hello\n");
        assert_eq!(err, b"warn\n");
    }

    #[tokio::test]
    async fn a_stream_that_ends_in_an_error_says_it() {
        let (server, api) = stand_in().await;
        let end = json!({ "error": { "code": "not_found", "message": "no such program" } });
        streams(&server, "process.Process/Start", &[], end).await;
        let envd = Envd::open(&api, ID).await.unwrap();
        let failed = run_process(&envd, json!({}), &mut Vec::new(), &mut Vec::new())
            .await
            .unwrap_err();
        assert!(failed.to_string().contains("no such program"), "{failed}");
    }

    #[tokio::test]
    async fn watch_prints_a_line_for_each_change() {
        let (server, api) = stand_in().await;
        let messages = [
            json!({ "start": {} }),
            json!({ "filesystem": { "name": "a.txt", "type": "EVENT_TYPE_CREATE" } }),
        ];
        streams(
            &server,
            "filesystem.Filesystem/WatchDir",
            &messages,
            json!({}),
        )
        .await;
        let envd = Envd::open(&api, ID).await.unwrap();
        let mut out = Vec::new();
        watch_dir(&envd, json!({ "path": "/home/user" }), true, &mut out)
            .await
            .unwrap();
        assert_eq!(out, b"create a.txt\n");
    }

    #[test]
    fn the_process_carries_the_command_its_directory_and_variables() {
        let argv = words(&["sh", "-c", "echo hi"]);
        let cwd = json!("/work");
        assert_eq!(
            process_config(&argv, Some(&cwd), &words(&["A=1"])).unwrap(),
            json!({ "cmd": "sh", "args": ["-c", "echo hi"], "envs": { "A": "1" }, "cwd": "/work" })
        );
        assert_eq!(
            process_config(&words(&["ls"]), None, &[]).unwrap(),
            json!({ "cmd": "ls", "args": [], "envs": {} })
        );
    }

    #[test]
    fn an_env_value_is_name_and_value() {
        let envs = env_pairs(&words(&["A=1", "B=x=y", "C="])).unwrap();
        assert_eq!(envs["B"], "x=y");
        assert_eq!(envs["C"], "");
        assert!(env_pairs(&words(&["NOEQUALS"])).is_err());
        assert!(env_pairs(&words(&["=1"])).is_err());
    }

    #[test]
    fn ssh_pins_the_host_key_ahead_of_the_callers_options() {
        let typed = words(&["-o", "StrictHostKeyChecking=no", ID, "ls"]);
        let argv = ssh_argv("/bin/phron", "/tmp/known", SshLine::read(&typed).unwrap());
        let at = |want: &str| argv.iter().position(|a| a == want);
        assert!(at("StrictHostKeyChecking=yes").unwrap() < at("StrictHostKeyChecking=no").unwrap());
        for want in [
            "UserKnownHostsFile=\"/tmp/known\"".to_string(),
            format!("HostKeyAlias={ID}"),
            "User=phron-default".to_string(),
        ] {
            assert!(argv.contains(&want), "{want}: {argv:?}");
        }
        assert_eq!(argv[argv.len() - 2..], words(&[ID, "ls"]));

        let named = format!("root@{ID}");
        let argv = ssh_argv(
            "/bin/phron",
            "/tmp/known",
            SshLine::read(std::slice::from_ref(&named)).unwrap(),
        );
        assert_eq!(argv.last(), Some(&named));
        assert!(!argv.contains(&"User=phron-default".to_string()));
    }

    #[test]
    fn scp_gives_the_default_login_only_when_none_is_named() {
        let default = "User=phron-default".to_string();
        for (operand, wanted) in [
            (format!("{ID}:/tmp/a"), true),
            (format!("root@{ID}:/tmp/a"), false),
        ] {
            let line = ScpLine::read(&["a".to_string(), operand]).unwrap();
            let argv = scp_argv("/bin/phron", "/tmp/known", line);
            assert_eq!(argv.contains(&default), wanted, "{argv:?}");
        }
    }

    #[test]
    fn ssh_and_scp_refuse_what_names_no_sandbox() {
        assert!(SshLine::read(&[]).is_err());
        assert!(SshLine::read(&words(&["web"])).is_err());
        assert!(ScpLine::read(&words(&["a", "b"])).is_err());
        assert!(ScpLine::read(&words(&["a", "web:/tmp"])).is_err());
    }

    #[tokio::test]
    async fn a_host_key_is_one_line_or_a_refusal() {
        async fn ask(status: u16, body: &str) -> cli_engine::Result<String> {
            let (server, api) = stand_in().await;
            Mock::given(method("GET"))
                .and(path(format!("/sandboxes/{ID}/ssh/host-key")))
                .and(header("authorization", "Bearer tok"))
                .respond_with(ResponseTemplate::new(status).set_body_string(body))
                .mount(&server)
                .await;
            host_key(&api, ID).await
        }
        assert_eq!(
            ask(200, "ssh-ed25519 AAAA+/=\n").await.unwrap(),
            "ssh-ed25519 AAAA+/="
        );
        assert!(
            ask(200, "ssh-ed25519 AAAA\n* ssh-ed25519 BBBB\n")
                .await
                .is_err()
        );
        let paused = ask(409, "The Sandbox is not running. Resume it to use SSH.")
            .await
            .unwrap_err()
            .to_string();
        assert!(
            paused.contains(&format!("Run: phron sandbox resume {ID}")),
            "{paused}"
        );
        let refused = ask(403, r#"{"code":"permission_denied","message":"No."}"#)
            .await
            .unwrap_err()
            .to_string();
        assert!(refused.contains("No."), "{refused}");
    }
}

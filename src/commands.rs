//! One command per operation, built at startup from the API's description and the rows of [`crate::ops`].

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::sync::Arc;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, value_parser};
use cli_engine::middleware::{Middleware, ValueMap};
use cli_engine::{
    BuildInfo, Cli, CliConfig, CommandContext, CommandResult, CommandSpec, GroupSpec, Module,
    RuntimeCommandSpec, RuntimeGroupSpec, SchemaInfo, TableColumn, Tier,
};
use serde_json::{Map, Value, json};

use crate::account;
use crate::answer;
use crate::checkout;
use crate::client::{Api, error, unconfirmed, usage};
use crate::descriptors::{Field, Kind, Method, methods};
use crate::guard;
use crate::inputs;
use crate::ops::{OPS, Op, group_help};
use crate::sandbox;
use crate::sessions;

/// Flags the framework takes on every command (and `--yes`): a request field of the same name is typed `--request-<name>`.
const RESERVED: &[&str] = &[
    "continue",
    "credential-store",
    "debug",
    "dry-run",
    "expr",
    "fields",
    "filter",
    "help",
    "human",
    "interactive",
    "json",
    "limit",
    "non-interactive",
    "offset",
    "output",
    "reason",
    "schema",
    "timeout",
    "toon",
    "verbose",
    "version",
    "yes",
];

#[derive(Default)]
struct Node {
    commands: Vec<RuntimeCommandSpec>,
    groups: BTreeMap<String, Node>,
}

const ABOUT: &str = "Command-line interface for Phron (https://phron.net).

Every command signs in as the person who ran `phron login` (or `phron signup`), or as an API client when PHRON_CLIENT_ID and PHRON_CLIENT_SECRET are set, and makes the same calls the console makes, so a refusal here is the console's refusal.

Exit status: 0 on success, 1 on a refusal or an error, 2 on a command written wrongly.";

fn version() -> RuntimeCommandSpec {
    let spec = CommandSpec::new("version", "Print the version")
        .with_system("phron")
        .no_auth(true)
        .with_tier(Tier::Read)
        .raw_output(true);
    RuntimeCommandSpec::new(spec, |_credential, _args| async {
        let line = format!("phron {}", env!("CARGO_PKG_VERSION"));
        Ok::<_, cli_engine::CliCoreError>(CommandResult::new(json!(line)))
    })
}

/// The command line over `api`.
pub fn cli(api: Api) -> Result<Cli, String> {
    let methods = methods()?;
    let mut root = Node::default();
    for op in OPS {
        let Some(method) = methods.iter().find(|m| m.name == op.rpc) else {
            return Err(format!(
                "{}: the API description has no such operation",
                op.rpc
            ));
        };
        let words: Vec<&str> = op.command.split(' ').collect();
        let Some((leaf, groups)) = words.split_last() else {
            return Err(format!("{}: no command", op.rpc));
        };
        let node = groups.iter().fold(&mut root, |node, word| {
            node.groups.entry((*word).to_string()).or_default()
        });
        node.commands
            .push(command(api.clone(), Arc::new(method.clone()), *op, leaf));
    }

    let server = root.groups.entry("server".to_string()).or_default();
    server
        .commands
        .extend(sessions::server_commands(api.clone()));
    server
        .groups
        .entry("bmc".to_string())
        .or_default()
        .commands
        .push(sessions::bmc_show(api.clone()));

    let sandboxes = root.groups.entry("sandbox".to_string()).or_default();
    sandboxes.commands.extend(sandbox::commands(api.clone()));
    sandboxes
        .groups
        .entry("files".to_string())
        .or_default()
        .commands
        .extend(sandbox::file_commands(api.clone()));

    root.groups
        .entry("api-key".to_string())
        .or_default()
        .commands
        .extend(account::api_key_commands(&api));

    let answering: HashSet<String> = OPS.iter().map(|op| op.command.replace(' ', ":")).collect();
    let mut config = CliConfig::new("phron", "Command-line interface for Phron", "phron")
        .with_long(ABOUT)
        .with_pre_run(Arc::new(
            move |middleware: &mut Middleware, path: &str, _args: &ValueMap| {
                let answers = answering.contains(path);
                // What `sandbox files` answers is not a list the framework can filter, and it would say so only after the
                // change was made.
                // The same for a person's account and its API keys: a key is printed once, so it must not be made and then lost.
                let unfiltered = path.starts_with("sandbox:")
                    || path.starts_with("api-key:")
                    || matches!(path, "signup" | "login" | "logout");
                if !answers && unfiltered && !middleware.filter.is_empty() {
                    return Err(usage(
                        "--filter keeps items of a list, and this command answers none: use --expr",
                    ));
                }
                answer::before(middleware, answers)
            },
        ))
        .with_build(BuildInfo::new(env!("CARGO_PKG_VERSION")))
        .with_command(sessions::ssh_proxy(api.clone()))
        .with_command(version());
    for command in account::commands(&api) {
        config = config.with_command(command);
    }
    for (name, node) in root.groups {
        let group = group(&name, &name, node);
        config = config.with_module(Module::new("Resources", move |_context| group.clone()));
    }
    Ok(Cli::new(config))
}

fn group(name: &str, path: &str, node: Node) -> RuntimeGroupSpec {
    let mut group = RuntimeGroupSpec::new(GroupSpec::new(name, group_help(path)));
    for command in node.commands {
        group = group.with_command(command);
    }
    for (child, node) in node.groups {
        group = group.with_group(self::group(&child, &format!("{path} {child}"), node));
    }
    group
}

/// The first sentence of a comment.
fn summary(help: &str) -> String {
    let text = help.replace('\n', " ");
    text.split_once(". ")
        .map_or(text.as_str(), |(first, _)| first)
        .trim_end_matches('.')
        .to_string()
}

fn command(api: Api, method: Arc<Method>, op: Op, leaf: &str) -> RuntimeCommandSpec {
    let mut spec = CommandSpec::new(leaf, summary(&method.help))
        .with_view(view(&method))
        .with_long(method.help.clone())
        .with_system("phron")
        .no_auth(true)
        .with_tier(method.tier)
        .mutates(method.tier != Tier::Read)
        .handles_dry_run(true);
    // The fields typed as arguments first, in their order, then every other field as a flag.
    for name in op.args {
        if let Some(field) = method.fields.iter().find(|f| f.name == *name) {
            let mut given = arg(op.rpc, field, true);
            if field.name == "reverse_dns" {
                given = given.required(false).value_name("NAME");
            }
            // A dedicated storage is named by a flag instead of a location; the API asks for one of the two.
            if op.rpc == "StorageService/CreateStorageLocationReplication" {
                given = given.required(false);
            }
            spec = spec.with_arg(given);
        }
    }
    for field in &method.fields {
        let name = field.name.as_str();
        if !op.args.contains(&name) && !inputs::replaced(op.rpc).contains(&name) {
            spec = spec.with_arg(arg(op.rpc, field, false));
        }
    }
    for given in inputs::args(op.rpc) {
        spec = spec.with_arg(given);
    }
    if guard::is_reverse_dns(op.rpc) {
        spec = spec.with_arg(
            Arg::new("remove")
                .long("remove")
                .action(ArgAction::SetTrue)
                .help("Remove the name; with no NAME and without this, the name is shown"),
        );
    }
    if op.rpc == guard::REBOOT {
        spec = spec.with_arg(
            Arg::new("force")
                .long("force")
                .action(ArgAction::SetTrue)
                .help("Restart it hard: power off at once, then on"),
        );
    }
    if op.rpc == checkout::CREATE {
        for given in checkout::args() {
            spec = spec.with_arg(given);
        }
    }
    if method.tier == Tier::Destructive {
        spec = spec.with_arg(
            Arg::new("yes")
                .long("yes")
                .action(ArgAction::SetTrue)
                .help("Do it without asking"),
        );
    }
    spec.output_schema = Some(SchemaInfo {
        command: String::new(),
        fields: Vec::new(),
        schema: Some(request_schema(&method, op)),
    });

    RuntimeCommandSpec::new_with_context(spec, move |context: CommandContext| {
        let api = api.clone();
        let method = method.clone();
        async move { run(api, method, op, context).await }
    })
}

/// What a person is shown of the answer. A read shows its lists even when they are empty; a change also has what `--dry-run` shows and
/// the reverse DNS name [`guard::show_reverse_dns`] reads.
fn view(method: &Method) -> Vec<TableColumn> {
    let mut columns = method.view.clone();
    if method.tier == Tier::Read {
        for column in &mut columns {
            if method.lists.contains(&column.field) {
                column.hide_when_empty = false;
            }
        }
        return columns;
    }
    for (field, header) in [
        ("dry_run", "Dry run"),
        ("method", "Method"),
        ("url", "URL"),
        ("request", "Request"),
        ("serverId", "Server ID"),
        ("ipv6ReverseDns", "IPv6 reverse DNS"),
    ] {
        if !columns.iter().any(|column| column.field == field) {
            columns.push(TableColumn::new(field, header).hide_when_empty(true));
        }
    }
    columns
}

/// Whether the operation takes a request ID and the command line gave none.
fn lacks_request_id(method: &Method, request: &Map<String, Value>) -> bool {
    method.fields.iter().any(|f| f.name == inputs::REQUEST_ID) && !request.contains_key("requestId")
}

/// The id of a field's argument, kept apart from the framework's own ids.
fn arg_id(field: &Field) -> String {
    format!("field_{}", field.name)
}

fn flag(rpc: &str, field: &Field) -> String {
    if let Some(flag) = inputs::renamed(rpc, &field.name) {
        return flag.to_string();
    }
    let flag = field.name.replace('_', "-");
    if RESERVED.contains(&flag.as_str()) {
        format!("request-{flag}")
    } else {
        flag
    }
}

/// The field's comment, and for one typed as JSON the names it takes.
fn arg_help(field: &Field) -> String {
    let mut help = field.help.replace('\n', " ");
    let names = field
        .shape
        .as_ref()
        .and_then(|shape| shape["properties"].as_object())
        .map(|properties| properties.keys().cloned().collect::<Vec<_>>().join(", "));
    if let Some(names) = names {
        help = format!("{help} JSON with: {names} (--schema describes them)")
            .trim_start()
            .to_string();
    }
    help
}

fn arg(rpc: &str, field: &Field, positional: bool) -> Arg {
    let help = inputs::help(rpc, &field.name).map_or_else(|| arg_help(field), str::to_string);
    let mut arg = Arg::new(arg_id(field)).help(help);
    if positional {
        arg = arg
            .required(true)
            .value_name(field.name.to_ascii_uppercase());
    } else {
        arg = arg
            .long(flag(rpc, field))
            .required(inputs::required(rpc, &field.name));
        match field.name.as_str() {
            "workspace_id" => arg = arg.visible_alias("workspace"),
            "from_date" => arg = arg.visible_alias("from"),
            "to_date" => arg = arg.visible_alias("to"),
            _ => {}
        }
    }
    if field.repeated {
        arg = arg.action(ArgAction::Append);
    }
    match &field.kind {
        Kind::Bool if !field.optional && !field.repeated && !positional => {
            arg.action(ArgAction::SetTrue)
        }
        Kind::Bool => arg
            .value_parser(value_parser!(bool))
            .value_name("true|false"),
        Kind::Int32 => arg.value_parser(value_parser!(i32)),
        Kind::Uint32 => arg.value_parser(value_parser!(u32)),
        Kind::Int64 => arg.value_parser(value_parser!(i64)),
        Kind::Uint64 => arg.value_parser(value_parser!(u64)),
        Kind::Float => arg.value_parser(value_parser!(f64)),
        Kind::Enum(choices) => arg.value_parser(PossibleValuesParser::new(
            choices
                .iter()
                .map(|(typed, _)| typed.clone())
                .collect::<Vec<String>>(),
        )),
        Kind::Json => arg.value_name("JSON"),
        Kind::Text => arg,
    }
}

/// What `--schema` shows: the operation, what it does and what it takes.
fn request_schema(method: &Method, op: Op) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in &method.fields {
        if inputs::replaced(op.rpc).contains(&field.name.as_str()) {
            continue;
        }
        let positional = op.args.contains(&field.name.as_str());
        let typed = if positional {
            field.name.to_ascii_uppercase()
        } else {
            format!("--{}", flag(op.rpc, field))
        };
        if positional || inputs::required(op.rpc, &field.name) {
            required.push(Value::String(typed.clone()));
        }
        let kind = match &field.kind {
            Kind::Bool => "boolean",
            Kind::Int32 | Kind::Uint32 | Kind::Int64 | Kind::Uint64 => "integer",
            Kind::Float => "number",
            Kind::Json => "object",
            Kind::Text | Kind::Enum(_) => "string",
        };
        let mut property = field
            .shape
            .clone()
            .unwrap_or_else(|| json!({ "type": kind }));
        property["description"] = json!(
            inputs::help(op.rpc, &field.name).map_or_else(|| field.help.clone(), str::to_string)
        );
        if let Kind::Enum(choices) = &field.kind {
            property["enum"] = choices.iter().map(|(typed, _)| typed.clone()).collect();
        }
        if field.repeated {
            property = json!({ "type": "array", "items": property });
        }
        properties.insert(typed, property);
    }
    for arg in inputs::args(op.rpc) {
        let typed = arg.get_long().map_or_else(
            || arg.get_id().as_str().to_ascii_uppercase(),
            |long| format!("--{long}"),
        );
        if arg.is_required_set() {
            required.push(Value::String(typed.clone()));
        }
        let mut property = json!({ "type": "string" });
        property["description"] = json!(arg.get_help().map(ToString::to_string));
        if matches!(arg.get_action(), ArgAction::Append) {
            property = json!({ "type": "array", "items": property });
        }
        properties.insert(typed, property);
    }
    json!({
        "title": op.rpc,
        "description": method.help,
        "tier": method.tier.as_str(),
        "type": "object",
        "properties": properties,
        "required": required,
    })
}

/// The request message as JSON, from the arguments that were given.
fn request(method: &Method, args: &Map<String, Value>) -> cli_engine::Result<Map<String, Value>> {
    let mut out = Map::new();
    for field in &method.fields {
        let Some(given) = args.get(&arg_id(field)) else {
            continue;
        };
        // A switch that was not passed.
        if field.kind == Kind::Bool && !field.optional && given == &Value::Bool(false) {
            continue;
        }
        let value = if field.repeated {
            let given = match given {
                Value::Array(items) => items.clone(),
                one => vec![one.clone()],
            };
            let mut items = given
                .iter()
                // One empty value is how an empty list is typed.
                .filter(|item| !(given.len() == 1 && item.as_str() == Some("")))
                .map(|item| convert(&method.name, field, item))
                .collect::<cli_engine::Result<Vec<_>>>()?;
            // A repeated message may also be typed once, as a JSON array.
            if field.kind == Kind::Json && items.len() == 1 && items[0].is_array() {
                items.remove(0)
            } else {
                Value::Array(items)
            }
        } else {
            convert(&method.name, field, given)?
        };
        out.insert(field.json.clone(), value);
    }
    Ok(out)
}

fn convert(rpc: &str, field: &Field, given: &Value) -> cli_engine::Result<Value> {
    match (&field.kind, given) {
        (Kind::Enum(choices), Value::String(typed)) => choices
            .iter()
            .find(|(t, _)| t == typed)
            .map(|(_, sent)| Value::String(sent.clone()))
            .ok_or_else(|| usage(format!("--{}: no choice {typed}", flag(rpc, field)))),
        (Kind::Json, Value::String(text)) => serde_json::from_str(text)
            .map_err(|e| usage(format!("--{} is not JSON: {e}", flag(rpc, field)))),
        _ => Ok(given.clone()),
    }
}

/// Asks at the terminal before something destructive; with no terminal to ask on, `--yes` is the only way.
pub fn confirm(command: &str) -> cli_engine::Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return Err(unconfirmed(format!(
            "`phron {command}` deletes or takes something away: pass --yes to do it, or --dry-run to see the request"
        )));
    }
    let mut stderr = std::io::stderr();
    write!(stderr, "`phron {command}`: do it? [y/N] ")?;
    stderr.flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(error("cancelled", "not confirmed; nothing was done"))
    }
}

async fn run(
    api: Api,
    method: Arc<Method>,
    op: Op,
    context: CommandContext,
) -> cli_engine::Result<CommandResult> {
    let mut request = request(&method, &context.args)?;
    let switch = |name: &str| context.args.get(name).and_then(Value::as_bool) == Some(true);
    let mut show = false;
    if guard::is_reverse_dns(op.rpc) {
        if switch("remove") {
            if request.contains_key("reverseDns") {
                return Err(usage("--remove takes no name"));
            }
            request.insert("reverseDns".to_string(), Value::String(String::new()));
        }
        show = !request.contains_key("reverseDns");
    }
    inputs::complete(op.rpc, &context.args, &mut request)?;
    if !show {
        guard::check(op.rpc, &request)?;
    }
    let hard = op.rpc == guard::REBOOT && switch("force");
    let checkout = if op.rpc == checkout::CREATE {
        checkout::Checkout::read(&context.args)?
    } else {
        None
    };
    let preview_only = context.dry_run() && method.tier != Tier::Read && !show;
    // Refused before anything is sent: a change must not be made and then reported as failed.
    let cut = answer::Cut::of(&method, &context, preview_only || show)?;
    if preview_only {
        inputs::redact(&mut request);
        if lacks_request_id(&method, &request) {
            request.insert("requestId".to_string(), json!(inputs::REQUEST_ID_TO_COME));
        }
        let mut preview = json!({
            "dry_run": true,
            "method": op.rpc,
            "url": api.url(op.rpc),
            "request": answer::unresolved(request),
        });
        if hard {
            let (stop, start) = ("ServerService/StopServer", "ServerService/StartServer");
            preview["method"] = json!(format!("{stop} (force), then {start}"));
            preview["url"] = json!(format!("{}, then {}", api.url(stop), api.url(start)));
        }
        return Ok(CommandResult::new(cut.apply(preview)?));
    }
    if method.tier == Tier::Destructive && !switch("yes") {
        confirm(op.command)?;
    }
    // A Server may be typed by its name, wherever a request names one.
    let name = request
        .get("serverId")
        .and_then(Value::as_str)
        .filter(|given| uuid::Uuid::parse_str(given).is_err())
        .map(str::to_string);
    if let Some(name) = name {
        let id = api.find_server(&name).await?.id;
        request.insert("serverId".to_string(), Value::String(id));
    }
    guard::complete(&api, op.rpc, &mut request).await?;
    if show {
        let shown = guard::show_reverse_dns(&api, op.rpc, &request).await?;
        return Ok(CommandResult::new(cut.apply(shown)?));
    }
    if hard {
        let id = request
            .get("serverId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let started = guard::hard_restart(&api, id).await?;
        return Ok(CommandResult::new(cut.apply(started)?));
    }
    // The idempotency key of a call that makes something, when the caller has none of their own.
    if lacks_request_id(&method, &request) {
        request.insert(
            "requestId".to_string(),
            Value::String(uuid::Uuid::new_v4().to_string()),
        );
    }
    // A private repository's token is stored before the Sandbox exists, so no program in it can be there first.
    let workspace = request.get("workspaceId").cloned();
    if let Some(checkout) = &checkout {
        checkout.store_token(&api, workspace.as_ref()).await?;
    }
    let mut response = if guard::is_paged(op.rpc, &request) {
        guard::all_pages(&api, op.rpc, request).await?
    } else {
        api.call(op.rpc, &Value::Object(request)).await?
    };
    if let Some(checkout) = &checkout {
        checkout.clone_into(&api, &mut response).await?;
    }
    // The API leaves an empty list out; whoever reads the answer is told there is one, and that it is empty.
    if let Some(object) = response.as_object_mut() {
        for list in &method.lists {
            object.entry(list.clone()).or_insert_with(|| json!([]));
        }
    }
    let mut response = cut.apply(response)?;
    // A person reads a build log as it is, and its state beside it; `--fields` or `--expr` ask for the answer itself.
    if op.rpc == inputs::BUILD_LOG
        && context.middleware.output_format == "human"
        && context.middleware.expr.is_empty()
        && context
            .raw_matches
            .get_one::<String>("fields")
            .is_none_or(String::is_empty)
    {
        answer::in_words(&mut response, &method.words);
        eprintln!("state: {}", response["state"].as_str().unwrap_or_default());
        if response["truncated"].as_bool() == Some(true) {
            eprintln!("the log is cut at 1 MiB; the first part is shown");
        }
        let log = response["log"].as_str().unwrap_or_default();
        return Ok(CommandResult::new(json!(log)));
    }
    // A person reads `active`; JSON and `--expr` keep the API's names.
    if context.middleware.output_format == "human" && context.middleware.expr.is_empty() {
        answer::in_words(&mut response, &method.words);
    }
    Ok(CommandResult::new(response))
}

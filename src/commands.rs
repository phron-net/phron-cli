//! One command per operation, built at startup from the API's description and the rows of [`crate::ops`].

use std::collections::BTreeMap;
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::sync::Arc;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, value_parser};
use cli_engine::{
    BuildInfo, Cli, CliConfig, CommandContext, CommandResult, CommandSpec, GroupSpec, Module,
    RuntimeCommandSpec, RuntimeGroupSpec, SchemaInfo, Tier,
};
use serde_json::{Map, Value, json};

use crate::client::{Api, error};
use crate::descriptors::{Field, Kind, Method, methods};
use crate::ops::{OPS, Op, group_help};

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

    let mut config = CliConfig::new("phron", "Command-line interface for Phron", "phron")
        .with_build(BuildInfo::new(env!("CARGO_PKG_VERSION")));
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
    let mut short = summary(&method.help);
    if short.is_empty() {
        short = op.command.to_string();
    }
    let mut spec = CommandSpec::new(leaf, short)
        .with_long(method.help.clone())
        .with_system("phron")
        .no_auth(true)
        .with_tier(op.tier)
        .mutates(op.tier != Tier::Read)
        .handles_dry_run(true);
    // The fields typed as arguments first, in their order, then every other field as a flag.
    for name in op.args {
        if let Some(field) = method.fields.iter().find(|f| f.name == *name) {
            spec = spec.with_arg(arg(field, true));
        }
    }
    for field in &method.fields {
        if !op.args.contains(&field.name.as_str()) {
            spec = spec.with_arg(arg(field, false));
        }
    }
    if op.tier == Tier::Destructive {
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

/// The id of a field's argument, kept apart from the framework's own ids.
fn arg_id(field: &Field) -> String {
    format!("field_{}", field.name)
}

fn flag(field: &Field) -> String {
    let flag = field.name.replace('_', "-");
    if RESERVED.contains(&flag.as_str()) {
        format!("request-{flag}")
    } else {
        flag
    }
}

fn arg(field: &Field, positional: bool) -> Arg {
    let mut arg = Arg::new(arg_id(field)).help(field.help.replace('\n', " "));
    if positional {
        arg = arg
            .required(true)
            .value_name(field.name.to_ascii_uppercase());
    } else {
        arg = arg.long(flag(field));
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
        let positional = op.args.contains(&field.name.as_str());
        let typed = if positional {
            field.name.to_ascii_uppercase()
        } else {
            format!("--{}", flag(field))
        };
        if positional {
            required.push(Value::String(typed.clone()));
        }
        let kind = match &field.kind {
            Kind::Bool => "boolean",
            Kind::Int32 | Kind::Uint32 | Kind::Int64 | Kind::Uint64 => "integer",
            Kind::Float => "number",
            Kind::Json => "object",
            Kind::Text | Kind::Enum(_) => "string",
        };
        let mut property = json!({ "type": kind, "description": field.help });
        if let Kind::Enum(choices) = &field.kind {
            property["enum"] = choices.iter().map(|(typed, _)| typed.clone()).collect();
        }
        if field.repeated {
            property = json!({ "type": "array", "items": property });
        }
        properties.insert(typed, property);
    }
    json!({
        "title": op.rpc,
        "description": method.help,
        "tier": op.tier.as_str(),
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
                .map(|item| convert(field, item))
                .collect::<cli_engine::Result<Vec<_>>>()?;
            // A repeated message may also be typed once, as a JSON array.
            if field.kind == Kind::Json && items.len() == 1 && items[0].is_array() {
                items.remove(0)
            } else {
                Value::Array(items)
            }
        } else {
            convert(field, given)?
        };
        out.insert(field.json.clone(), value);
    }
    Ok(out)
}

fn convert(field: &Field, given: &Value) -> cli_engine::Result<Value> {
    match (&field.kind, given) {
        (Kind::Enum(choices), Value::String(typed)) => choices
            .iter()
            .find(|(t, _)| t == typed)
            .map(|(_, sent)| Value::String(sent.clone()))
            .ok_or_else(|| {
                error(
                    "invalid_argument",
                    format!("--{}: no choice {typed}", flag(field)),
                )
            }),
        (Kind::Json, Value::String(text)) => serde_json::from_str(text).map_err(|e| {
            error(
                "invalid_argument",
                format!("--{} is not JSON: {e}", flag(field)),
            )
        }),
        _ => Ok(given.clone()),
    }
}

/// Asks at the terminal before something destructive; with no terminal to ask on, `--yes` is the only way.
fn confirm(command: &str) -> cli_engine::Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return Err(error(
            "confirmation_required",
            format!(
                "`phron {command}` deletes or takes something away: pass --yes to do it, or --dry-run to see the request"
            ),
        ));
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

/// A Server is typed by its ID or its name: the ID the name stands for.
async fn server_id(api: &Api, name: &str) -> cli_engine::Result<String> {
    let list = api.call("ServerService/ListServers", &json!({})).await?;
    let found: Vec<&str> = list["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|server| server["name"].as_str() == Some(name))
        .filter_map(|server| server["id"].as_str())
        .collect();
    match found.as_slice() {
        [id] => Ok((*id).to_string()),
        [] => Err(error("not_found", format!("no Server is named {name}"))),
        _ => Err(error(
            "invalid_argument",
            format!("more than one Server is named {name}; give its ID"),
        )),
    }
}

async fn run(
    api: Api,
    method: Arc<Method>,
    op: Op,
    context: CommandContext,
) -> cli_engine::Result<CommandResult> {
    let mut request = request(&method, &context.args)?;
    if context.dry_run() && op.tier != Tier::Read {
        return Ok(CommandResult::new(json!({
            "dry_run": true,
            "method": op.rpc,
            "url": api.url(op.rpc),
            "request": request,
        })));
    }
    if op.tier == Tier::Destructive
        && context.args.get("yes").and_then(Value::as_bool) != Some(true)
    {
        confirm(op.command)?;
    }
    if op.args.contains(&"server_id") {
        let name = request
            .get("serverId")
            .and_then(Value::as_str)
            .filter(|given| uuid::Uuid::parse_str(given).is_err())
            .map(str::to_string);
        if let Some(name) = name {
            let id = server_id(&api, &name).await?;
            request.insert("serverId".to_string(), Value::String(id));
        }
    }
    // The idempotency key of a call that makes something, when the caller has none of their own.
    if method.fields.iter().any(|f| f.name == "request_id") && !request.contains_key("requestId") {
        request.insert(
            "requestId".to_string(),
            Value::String(uuid::Uuid::new_v4().to_string()),
        );
    }
    let response = api.call(op.rpc, &Value::Object(request)).await?;
    Ok(CommandResult::new(response))
}

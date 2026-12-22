//! What happens to an answer on its way out, where the framework leaves a gap: `--fields` and `--filter` on the list inside an
//! answer, enum names as words for a person, and the exit statuses.

use std::ffi::OsString;

use cli_engine::middleware::Middleware;
use cli_engine::output::{PipelineOpts, apply_pipeline, filter_fields, is_valid_output_format};
use cli_engine::{Cli, CliRunOutput, CommandContext};
use serde_json::{Map, Value};

use crate::client::usage;
use crate::descriptors::{Method, Words};

/// Before a command runs. The framework looks at these flags only once the command has run, so a change would be made and
/// then reported as failed. `answers` says the command prints an answer of the API, which [`Cut`] cuts down.
pub fn before(middleware: &mut Middleware, answers: bool) -> cli_engine::Result<()> {
    let format = &middleware.output_format;
    if !is_valid_output_format(format) {
        return Err(usage(format!(
            "--output {format}: the formats are json, human and toon"
        )));
    }
    for (flag, expression) in [("expr", &middleware.expr), ("filter", &middleware.filter)] {
        if !expression.is_empty() {
            jmespath::compile(expression.trim())
                .map_err(|e| usage(format!("--{flag} is not a JMESPath query: {e}")))?;
        }
    }
    if answers {
        // The framework filters only an answer that is itself a list, and selects only among its top-level keys.
        middleware.filter.clear();
        // With `--expr`, `--fields` names what the expression gives, which the framework does.
        if middleware.expr.is_empty() {
            middleware.fields.clear();
            middleware.fields_explicit = false;
        }
    }
    Ok(())
}

/// What `--filter` and `--fields` ask of one answer.
pub struct Cut {
    /// The list's JSON name and the predicate its items are kept by.
    filter: Option<(String, String)>,
    /// Field paths from the top of the answer.
    fields: Option<String>,
}

impl Cut {
    /// Reads the two flags and checks them against what the operation answers. `other` says something else is printed
    /// (a `--dry-run` preview, a name shown), whose fields are taken as typed.
    pub fn of(method: &Method, context: &CommandContext, other: bool) -> cli_engine::Result<Self> {
        let typed = |flag: &str| {
            context
                .raw_matches
                .get_one::<String>(flag)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let filter = match (typed("filter"), &method.items) {
            (None, _) => None,
            (Some(predicate), Some(items)) => Some((items.field.clone(), predicate)),
            (Some(_), None) => {
                return Err(usage(
                    "--filter keeps items of a list, and this command answers none: use --expr",
                ));
            }
        };
        let fields = typed("fields").filter(|fields| {
            context.middleware.expr.is_empty() && *fields != "all" && *fields != "*"
        });
        let fields = match fields {
            Some(fields) if !other => Some(paths(method, &fields)?),
            fields => fields,
        };
        Ok(Self { filter, fields })
    }

    pub fn apply(&self, mut answer: Value) -> cli_engine::Result<Value> {
        if let Some((list, predicate)) = &self.filter
            && let Some(items) = answer.get_mut(list)
        {
            let options = PipelineOpts {
                filter: predicate.clone(),
                ..PipelineOpts::default()
            };
            apply_pipeline(items, &options).map_err(|e| usage(format!("--filter: {e}")))?;
        }
        Ok(match &self.fields {
            Some(fields) => filter_fields(&answer, fields),
            None => answer,
        })
    }
}

/// `id,name` of a list's items as `servers.id,servers.name`; a field of the answer itself stays as it is.
fn paths(method: &Method, fields: &str) -> cli_engine::Result<String> {
    let mut paths = Vec::new();
    for name in fields.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let head = name.split_once('.').map_or(name, |(head, _)| head);
        let has = |names: &[String]| names.iter().any(|n| n == head);
        if has(&method.answer) {
            paths.push(name.to_string());
            continue;
        }
        match &method.items {
            Some(items) if has(&items.names) => paths.push(format!("{}.{name}", items.field)),
            items => {
                let mut known = method.answer.clone();
                known.extend(items.iter().flat_map(|items| items.names.clone()));
                return Err(usage(format!(
                    "--fields: no field {name}; there are {}",
                    known.join(", ")
                )));
            }
        }
    }
    Ok(paths.join(","))
}

/// A `--dry-run` sends nothing, so a Server typed by its name, or an IPv4 Address typed as itself, has no ID yet: the
/// preview says whose it will be.
pub fn unresolved(mut request: Map<String, Value>) -> Map<String, Value> {
    for field in ["serverId", "ipv4AddressId"] {
        if let Some(value) = request.get_mut(field)
            && let Some(typed) = value.as_str()
            && !typed.is_empty()
            && uuid::Uuid::parse_str(typed).is_err()
        {
            *value = Value::String(format!("<ID of {typed}>"));
        }
    }
    request
}

/// Every enum value of an answer as it is typed in a flag: `WORKSPACE_STATE_ACTIVE` as `active`.
pub fn in_words(answer: &mut Value, words: &Words) {
    match answer {
        Value::Array(items) => {
            for item in items {
                in_words(item, words);
            }
        }
        Value::Object(map) => {
            for (name, value) in map {
                if let Some(names) = words.get(name) {
                    let values: Vec<&mut Value> = match value {
                        Value::Array(items) => items.iter_mut().collect(),
                        one => vec![one],
                    };
                    for value in values {
                        if let Some(word) = value.as_str().and_then(|sent| names.get(sent)) {
                            *value = Value::String(word.clone());
                        }
                    }
                } else {
                    in_words(value, words);
                }
            }
        }
        _ => {}
    }
}

/// Runs a command line and gives what to print, with the documented statuses: 0, 1 on a refusal or an error, 2 on a command
/// written wrongly (130 on a signal). Our own errors carry theirs; the framework guesses others from their words, 3 for an
/// invalid flag, and ends an unknown command with 1.
pub async fn run(cli: &Cli, args: Vec<OsString>) -> CliRunOutput {
    let mut output = cli.run(args.clone()).await;
    output.exit_code = match output.exit_code {
        code @ (0 | 2 | 130) => code,
        1 if cli
            .root_command()
            .clone()
            .try_get_matches_from(args)
            .is_err() =>
        {
            2
        }
        3 => 2,
        _ => 1,
    };
    output
}

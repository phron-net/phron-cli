//! The requests whose fields are not typed as the API has them: a secret value or a registry password comes from a file and
//! never from the command line, a Dockerfile from its path, and a message is typed as a few flags instead of JSON.

use std::io::Read as _;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, value_parser};
use serde_json::{Map, Value, json};

use crate::client::{error, usage};

const CREATE: &str = "SandboxService/CreateSandbox";
const FORK: &str = "SandboxService/ForkSandbox";
const TIMEOUTS: &str = "SandboxService/SetSandboxTimeouts";
const EGRESS: &str = "SandboxService/SetSandboxEgressPolicy";
const FILE_SYSTEMS: &str = "SandboxService/SetSandboxFileSystems";
const PRIVATE_NETWORKS: &str = "SandboxService/SetSandboxPrivateNetworks";
const NETWORK_PORTS: &str = "SandboxService/SetSandboxPrivateNetworkPorts";
const PORT_ACCESS: &str = "SandboxService/SetSandboxPortAccess";
const STABLE_NAME: &str = "SandboxService/SetSandboxStableName";
const METRICS: &str = "SandboxService/GetSandboxMetrics";
const RUN: &str = "SandboxService/RunSandboxCommand";
const WRITE_FILES: &str = "SandboxService/WriteSandboxFiles";
const SECRET: &str = "SandboxService/CreateWorkspaceSecret";
const RULE_CREATE: &str = "StorageService/CreateStorageReplicationRule";
const RULE_UPDATE: &str = "StorageService/UpdateStorageReplicationRule";
const TEMPLATE_CREATE: &str = "SandboxService/CreateSandboxTemplate";
const TEMPLATE_BUILD: &str = "SandboxService/BuildSandboxTemplate";
const TEMPLATE_PUBLISH: &str = "SandboxService/PublishSandboxTemplateVersion";
pub const BUILD_LOG: &str = "SandboxService/GetSandboxTemplateBuildLog";

/// The largest Dockerfile the API takes.
const DOCKERFILE_BYTES: usize = 64 * 1024;

/// The idempotency key of a call that makes something: `phron` fills it in when it is left out.
pub const REQUEST_ID: &str = "request_id";

/// What `--dry-run` shows for a request ID that is left out: the ID is made when the request is sent.
pub const REQUEST_ID_TO_COME: &str = "<a new UUID>";

/// The help of a flag whose field comment does not say enough, or does not hold on the command line.
pub fn help(rpc: &str, field: &str) -> Option<&'static str> {
    match (rpc, field) {
        // The API's comment says "Required", which a command line is not: see [`REQUEST_ID`].
        (_, REQUEST_ID) => Some(
            "A UUID for this attempt. Left out, phron makes a new one; give your own and send it again unchanged to make a retry safe.",
        ),
        (TEMPLATE_CREATE, "sandbox") => Some(
            "A version from a Devbox (a Sandbox of the computer class): its disk, in place of an image; the template then takes --class computer. JSON with: sandboxId (--schema describes them)",
        ),
        (TEMPLATE_PUBLISH, "sandbox") => Some(
            "A version from a Devbox (a Sandbox of the computer class): its disk, in place of an image. JSON with: sandboxId (--schema describes them)",
        ),
        _ => None,
    }
}

/// The flag of a request field that is shorter than the field's name.
pub fn renamed(rpc: &str, field: &str) -> Option<&'static str> {
    if rpc == CREATE && field == "template_id" {
        return Some("template");
    }
    if rpc == FORK && field == "read_only_file_system_ids" {
        return Some("read-only-file-system");
    }
    if rpc == NETWORK_PORTS && field == "ports" {
        return Some("port");
    }
    if rpc == RUN && field == "working_directory" {
        return Some("cwd");
    }
    if rpc == SECRET {
        return match field {
            "header_name" => Some("header"),
            "domains" => Some("domain"),
            _ => None,
        };
    }
    if rpc == CREATE || rpc == TIMEOUTS {
        return match field {
            "idle_timeout_seconds" => Some("idle-timeout"),
            "max_lifetime_seconds" => Some("max-lifetime"),
            "paused_retention_seconds" => Some("paused-retention"),
            _ => None,
        };
    }
    None
}

/// Whether a command line without this field is refused before anything is sent.
pub fn required(rpc: &str, field: &str) -> bool {
    matches!(
        (rpc, field),
        (CREATE, "template_id") | (SECRET, "header_name" | "domains") | (STABLE_NAME, "auth")
    )
}

/// The request fields that have no flag of their own: [`args`] types them.
pub fn replaced(rpc: &str) -> &'static [&'static str] {
    match rpc {
        CREATE => &["size", "file_systems", "private_network_ids"],
        EGRESS => &["policy"],
        FILE_SYSTEMS => &["file_systems"],
        PRIVATE_NETWORKS => &["private_network_ids"],
        SECRET => &["value"],
        RULE_UPDATE => &["external_key"],
        RUN => &["env"],
        WRITE_FILES => &["files", "archive"],
        TEMPLATE_CREATE => &["settings", "image", "archive", "repository"],
        TEMPLATE_BUILD => &["settings", "dockerfile"],
        TEMPLATE_PUBLISH => &["image", "dockerfile", "archive", "repository"],
        _ => &[],
    }
}

fn flag(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    Arg::new(name).long(name).value_name(value).help(help)
}

fn number(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    flag(name, value, help).value_parser(value_parser!(i32))
}

fn choice(name: &'static str, choices: [&'static str; 2], help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_parser(PossibleValuesParser::new(choices))
        .help(help)
}

fn image() -> Arg {
    flag(
        "image",
        "REF",
        "The OCI image the version boots from, such as ghcr.io/example/agent:1.4",
    )
}

fn dockerfile() -> Arg {
    flag(
        "dockerfile",
        "PATH",
        "The Dockerfile the image is built from, at most 64 KiB, with no build context",
    )
}

fn archive() -> Arg {
    flag(
        "archive",
        "BUCKET/KEY",
        "A file in a bucket of the template's Workspace, as `docker save` writes it, instead of --image",
    )
}

/// A repository in place of an image, and what of it is built. clap lets a `requires` pass when the argument it names
/// conflicts with a given one, so `--ref`, `--devcontainer-path` and `--repository-secret` name the other sources too.
fn repository() -> [Arg; 4] {
    let others = ["image", "archive", "field_sandbox"];
    [
        flag(
            "repository",
            "URL",
            "A Git repository whose devcontainer.json is built into the image, as its https:// clone URL, instead of --image; for a computer class template",
        ),
        flag(
            "ref",
            "REF",
            "The branch, tag or full commit hash of --repository to build; its default branch when left out",
        )
        .requires("repository")
        .conflicts_with_all(others),
        flag(
            "devcontainer-path",
            "PATH",
            "The devcontainer.json to build, relative to the root of --repository; .devcontainer/devcontainer.json, else .devcontainer.json, when left out",
        )
        .requires("repository")
        .conflicts_with_all(others),
        flag(
            "repository-secret",
            "NAME",
            "For a private --repository: the Workspace Secret that holds its token, with the repository's host among its domains",
        )
        .requires("repository")
        .conflicts_with_all(others),
    ]
}

fn registry() -> [Arg; 2] {
    [
        flag(
            "registry-user",
            "USER",
            "The user that pulls a private image",
        )
        .requires("registry-password-file"),
        flag(
            "registry-password-file",
            "PATH",
            "A file holding the pull password; - reads standard input",
        )
        .requires("registry-user"),
    ]
}

/// One File System of a Sandbox, typed once for each.
fn file_system() -> Arg {
    flag(
        "file-system",
        "ID:PATH[:ro]",
        "A Shared File System and the folder the Sandbox sees it in, such as <id>:/data; add :ro to refuse writes there; repeat for more, at most 4.",
    )
    .action(ArgAction::Append)
}

/// One Private Network of a Sandbox, typed once for each.
fn private_network() -> Arg {
    flag(
        "private-network",
        "ID",
        "A Private Network whose Servers the Sandbox reaches by their private addresses; repeat for more, at most 4.",
    )
    .action(ArgAction::Append)
}

/// What a new template takes besides its source.
fn template_settings() -> Vec<Arg> {
    vec![
        Arg::new("name")
            .required(true)
            .value_name("NAME")
            .help("The template's name, 1 to 63 characters"),
        choice(
            "class",
            ["code", "computer"],
            "code (a user-space kernel, the default) or computer (a Devbox, with its own kernel; a version from --repository or --sandbox takes this class)",
        ),
        number(
            "vcpus",
            "N",
            "Virtual CPUs of the Sandboxes that start from the template: 1, 2, 4, 8, 16 or 24",
        )
        .required(true),
        number(
            "memory-gib",
            "N",
            "Memory in GiB of those Sandboxes: 2, 3 or 4 for each vCPU",
        )
        .required(true),
        number(
            "disk-gib",
            "N",
            "Disk in GiB of those Sandboxes, 2 to 40 for each vCPU; 4 when left out",
        ),
        number(
            "idle-timeout",
            "SECONDS",
            "Seconds without activity before those Sandboxes are paused; 600 when left out",
        ),
        choice(
            "egress",
            ["allow", "deny"],
            "What outgoing connections of those Sandboxes do by default; allow when left out",
        ),
        file_system(),
        private_network(),
    ]
}

/// The key of a bucket at another provider. The secret comes from a file, as every secret does.
fn external_key() -> [Arg; 2] {
    [
        flag(
            "external-access-key-id",
            "ID",
            "The other provider's access key id, for a destination with external",
        )
        .requires("external-secret-access-key-file"),
        flag(
            "external-secret-access-key-file",
            "PATH",
            "A file holding that key's secret; - reads standard input",
        )
        .requires("external-access-key-id"),
    ]
}

/// The arguments of `rpc` that are not request fields.
pub fn args(rpc: &str) -> Vec<Arg> {
    match rpc {
        CREATE => vec![
            number(
                "vcpus",
                "N",
                "Virtual CPUs, 1, 2, 4, 8, 16 or 24; with --memory-gib, instead of the template's size",
            )
            .requires("memory-gib"),
            number(
                "memory-gib",
                "N",
                "Memory in GiB, 2, 3 or 4 for each vCPU; with --vcpus, instead of the template's size",
            )
            .requires("vcpus"),
            number(
                "disk-gib",
                "N",
                "Disk in GiB, 2 to 40 for each vCPU (a Computer Sandbox: its size's included disk or more, to 33 for each vCPU, at most 240); with --vcpus and --memory-gib; the template's when left out",
            )
            .requires_all(["vcpus", "memory-gib"]),
            file_system().conflicts_with("field_without_file_systems"),
            private_network().conflicts_with("field_without_private_networks"),
        ],
        FILE_SYSTEMS => vec![
            file_system(),
            Arg::new("detach-all")
                .long("detach-all")
                .action(ArgAction::SetTrue)
                .conflicts_with("file-system")
                .help("Detach every Shared File System; no file in them is deleted"),
        ],
        PRIVATE_NETWORKS => vec![
            private_network(),
            Arg::new("detach-all")
                .long("detach-all")
                .action(ArgAction::SetTrue)
                .conflicts_with("private-network")
                .help("Detach every Private Network"),
        ],
        // The list given replaces the whole one; `--port` is the request's own field.
        NETWORK_PORTS => vec![
            Arg::new("close-all")
                .long("close-all")
                .action(ArgAction::SetTrue)
                .conflicts_with("field_ports")
                .help("Accept no port from this Private Network"),
        ],
        EGRESS => vec![
            choice(
                "default",
                ["allow", "deny"],
                "What a connection no rule matches does",
            )
            .required(true),
            flag(
                "rule",
                "ACTION=DESTINATION[,PORT[-PORT]]",
                "allow or deny a domain, a CIDR block or any; repeat for more",
            )
            .action(ArgAction::Append),
        ],
        METRICS => vec![
            flag(
                "since",
                "DURATION",
                "How far back to read, such as 30m or 24h, instead of --start and --end",
            )
            .conflicts_with_all(["field_start", "field_end"]),
        ],
        RULE_CREATE | RULE_UPDATE => external_key().into(),
        SECRET => vec![
            flag(
                "value-file",
                "PATH",
                "A file holding the whole header value, such as Bearer <token>; - reads standard input",
            )
            .required(true),
        ],
        RUN => vec![
            flag(
                "env",
                "NAME=VALUE",
                "A variable for the command; repeat for more",
            )
            .action(ArgAction::Append),
        ],
        WRITE_FILES => vec![
            flag(
                "file",
                "LOCAL=PATH",
                "A file of this computer and where it goes in the Sandbox, such as ./main.py=app/main.py; repeat for more",
            )
            .action(ArgAction::Append)
            .required_unless_present("archive-file"),
            flag(
                "archive-file",
                "PATH",
                "A tar or tar.gz archive to unpack into --directory, instead of --file",
            )
            .conflicts_with("file"),
        ],
        // `field_sandbox` is the flag of the request's own `sandbox` field, a source like the others.
        TEMPLATE_CREATE => {
            let mut args = template_settings();
            args.push(
                image()
                    .required_unless_present_any(["archive", "repository", "field_sandbox"])
                    .conflicts_with_all(["archive", "repository", "field_sandbox"]),
            );
            args.push(archive().conflicts_with_all(["repository", "field_sandbox"]));
            let [url, git_ref, path, secret] = repository();
            args.extend([url.conflicts_with("field_sandbox"), git_ref, path, secret]);
            args.extend(
                registry().map(|arg| {
                    arg.conflicts_with_all(["archive", "repository", "field_sandbox"])
                }),
            );
            args
        }
        TEMPLATE_BUILD => {
            let mut args = template_settings();
            args.push(dockerfile().required(true));
            args
        }
        TEMPLATE_PUBLISH => {
            let others = ["dockerfile", "archive", "repository", "field_sandbox"];
            let mut args = vec![
                image()
                    .required_unless_present_any(others)
                    .conflicts_with_all(others),
                dockerfile().conflicts_with_all(["repository", "field_sandbox"]),
                archive().conflicts_with_all(["dockerfile", "repository", "field_sandbox"]),
            ];
            let [url, git_ref, path, secret] = repository();
            args.extend([
                url.conflicts_with("field_sandbox"),
                git_ref.conflicts_with("dockerfile"),
                path.conflicts_with("dockerfile"),
                secret.conflicts_with("dockerfile"),
            ]);
            args.extend(registry().map(|arg| arg.conflicts_with_all(others)));
            args
        }
        _ => Vec::new(),
    }
}

fn given<'a>(args: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

/// Puts what was typed through [`args`] into the request, and refuses what the API would not be sent.
pub fn complete(
    rpc: &str,
    args: &Map<String, Value>,
    request: &mut Map<String, Value>,
) -> cli_engine::Result<()> {
    match rpc {
        CREATE => {
            if args.contains_key("vcpus") {
                request.insert("size".to_string(), size(args));
            }
            if let Some(list) = file_systems(args)? {
                request.insert("fileSystems".to_string(), list);
            }
            if let Some(list) = private_networks(args) {
                request.insert("privateNetworkIds".to_string(), list);
            }
        }
        // The list given replaces the whole one, so a command without one must say that it detaches.
        FILE_SYSTEMS => {
            let detach = args.get("detach-all").and_then(Value::as_bool) == Some(true);
            match file_systems(args)? {
                Some(list) => request.insert("fileSystems".to_string(), list),
                None if detach => request.insert("fileSystems".to_string(), json!([])),
                None => {
                    return Err(usage(
                        "give the whole new list with --file-system, or --detach-all",
                    ));
                }
            };
        }
        PRIVATE_NETWORKS => {
            let detach = args.get("detach-all").and_then(Value::as_bool) == Some(true);
            match private_networks(args) {
                Some(list) => request.insert("privateNetworkIds".to_string(), list),
                None if detach => request.insert("privateNetworkIds".to_string(), json!([])),
                None => {
                    return Err(usage(
                        "give the whole new list with --private-network, or --detach-all",
                    ));
                }
            };
        }
        NETWORK_PORTS => {
            if !request.contains_key("ports") {
                if args.get("close-all").and_then(Value::as_bool) != Some(true) {
                    return Err(usage("give the whole new list with --port, or --close-all"));
                }
                request.insert("ports".to_string(), json!([]));
            }
        }
        FORK => {
            let count = request.entry("count").or_insert_with(|| json!(1));
            if !count.as_i64().is_some_and(|n| (1..=20).contains(&n)) {
                return Err(usage("--count is 1 to 20"));
            }
        }
        TIMEOUTS => {
            let timeouts = [
                "idleTimeoutSeconds",
                "maxLifetimeSeconds",
                "pausedRetentionSeconds",
                "wakeOnPrivateNetworkConnection",
                "wakeOnRequest",
            ];
            if !timeouts.iter().any(|field| request.contains_key(*field)) {
                return Err(usage(
                    "give --idle-timeout, --max-lifetime, --paused-retention, --wake-on-request, --wake-on-private-network-connection or a combination",
                ));
            }
        }
        PORT_ACCESS => {
            let port = request.get("port").and_then(Value::as_i64);
            if !port.is_some_and(|port| (1..=65535).contains(&port)) {
                return Err(usage("PORT is a number from 1 to 65535"));
            }
        }
        STABLE_NAME => {
            if request.contains_key("rotateToken")
                && request.get("auth") != Some(&json!("STABLE_NAME_AUTH_BEARER_TOKEN"))
            {
                return Err(usage("--rotate-token applies to --auth bearer-token only"));
            }
        }
        EGRESS => {
            let rules = match args.get("rule") {
                Some(Value::Array(rules)) => rules.clone(),
                Some(one) => vec![one.clone()],
                None => Vec::new(),
            };
            let rules = rules
                .iter()
                .filter_map(Value::as_str)
                .map(egress_rule)
                .collect::<cli_engine::Result<Vec<_>>>()?;
            let default = egress_action(given(args, "default").unwrap_or_default());
            let mut policy = json!({ "defaultAction": default });
            if !rules.is_empty() {
                policy["rules"] = Value::Array(rules);
            }
            request.insert("policy".to_string(), policy);
        }
        METRICS => {
            if let Some(since) = given(args, "since") {
                let (start, end) = window(since, SystemTime::now())?;
                request.insert("start".to_string(), Value::String(start));
                request.insert("end".to_string(), Value::String(end));
            }
        }
        RULE_CREATE => {
            let key = typed_external_key(args)?;
            match request
                .get_mut("destination")
                .and_then(|to| to.get_mut("external"))
                .and_then(Value::as_object_mut)
            {
                Some(external) => {
                    if external.contains_key("key") {
                        return Err(usage(
                            "leave key out of --destination: give --external-access-key-id and --external-secret-access-key-file, so that the secret is not on the command line".to_string(),
                        ));
                    }
                    let key = key.ok_or_else(|| {
                        usage("a destination with external needs --external-access-key-id and --external-secret-access-key-file".to_string())
                    })?;
                    external.insert("key".to_string(), key);
                }
                None if key.is_some() => {
                    return Err(usage(
                        "--external-access-key-id is for a --destination with external".to_string(),
                    ));
                }
                None => {}
            }
        }
        RULE_UPDATE => {
            if let Some(key) = typed_external_key(args)? {
                request.insert("externalKey".to_string(), key);
            }
        }
        SECRET => {
            let path = given(args, "value-file").unwrap_or_default();
            request.insert("value".to_string(), Value::String(secret_file(path)?));
        }
        RUN => {
            if let Some(env) = variables(args)? {
                request.insert("env".to_string(), env);
            }
        }
        WRITE_FILES => {
            if let Some(path) = given(args, "archive-file") {
                request.insert(
                    "archive".to_string(),
                    json!(STANDARD.encode(local_file(path)?)),
                );
            } else {
                request.insert("files".to_string(), files(args)?);
            }
        }
        TEMPLATE_CREATE => {
            request.insert("settings".to_string(), settings(args)?);
            if let Some(url) = given(args, "repository") {
                request.insert("repository".to_string(), repository_source(url, args));
            } else if let Some(typed) = given(args, "archive") {
                request.insert("archive".to_string(), archive_source(typed)?);
            } else if !request.contains_key("sandbox") {
                request.insert("image".to_string(), image_source(args)?);
            }
        }
        TEMPLATE_BUILD => {
            request.insert("settings".to_string(), settings(args)?);
            request.insert("dockerfile".to_string(), dockerfile_source(args)?);
        }
        TEMPLATE_PUBLISH => {
            if let Some(url) = given(args, "repository") {
                request.insert("repository".to_string(), repository_source(url, args));
            } else if let Some(typed) = given(args, "archive") {
                request.insert("archive".to_string(), archive_source(typed)?);
            } else if args.contains_key("image") {
                request.insert("image".to_string(), image_source(args)?);
            } else if !request.contains_key("sandbox") {
                request.insert("dockerfile".to_string(), dockerfile_source(args)?);
            }
        }
        _ => {}
    }
    Ok(())
}

fn typed_external_key(args: &Map<String, Value>) -> cli_engine::Result<Option<Value>> {
    let (Some(id), Some(path)) = (
        given(args, "external-access-key-id"),
        given(args, "external-secret-access-key-file"),
    ) else {
        return Ok(None);
    };
    Ok(Some(
        json!({ "accessKeyId": id, "secretAccessKey": secret_file(path)? }),
    ))
}

/// Takes the secrets out of a request that is to be printed (`--dry-run`).
pub fn redact(request: &mut Map<String, Value>) {
    if let Some(value) = request.get_mut("value") {
        *value = json!("<from --value-file>");
    }
    if let Some(password) = request
        .get_mut("image")
        .and_then(|image| image.pointer_mut("/credentials/password"))
    {
        *password = json!("<from --registry-password-file>");
    }
    for pointer in [
        "/destination/external/key/secretAccessKey",
        "/externalKey/secretAccessKey",
    ] {
        let (field, rest) = pointer[1..].split_once('/').unwrap_or_default();
        if let Some(secret) = request
            .get_mut(field)
            .and_then(|value| value.pointer_mut(&format!("/{rest}")))
        {
            *secret = json!("<from --external-secret-access-key-file>");
        }
    }
}

fn size(args: &Map<String, Value>) -> Value {
    let mut size = json!({ "vcpus": args.get("vcpus"), "memoryGib": args.get("memory-gib") });
    if let Some(disk) = args.get("disk-gib") {
        size["diskGib"] = disk.clone();
    }
    size
}

/// Every value of a flag that can be repeated.
fn typed<'a>(args: &'a Map<String, Value>, name: &str) -> Vec<&'a str> {
    match args.get(name) {
        Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
        Some(one) => one.as_str().into_iter().collect(),
        None => Vec::new(),
    }
}

/// Every `--env NAME=VALUE`, or `None` when there is none.
fn variables(args: &Map<String, Value>) -> cli_engine::Result<Option<Value>> {
    let mut env = Map::new();
    for variable in typed(args, "env") {
        match variable.split_once('=') {
            Some((name, value)) if !name.is_empty() => {
                env.insert(name.to_string(), json!(value));
            }
            _ => return Err(usage(format!("--env is NAME=VALUE, not {variable:?}"))),
        }
    }
    Ok((!env.is_empty()).then_some(Value::Object(env)))
}

fn local_file(path: &str) -> cli_engine::Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| usage(format!("cannot read {path}: {e}")))
}

/// Every `--file LOCAL=PATH`, with the local file's content. The first `=` ends LOCAL.
fn files(args: &Map<String, Value>) -> cli_engine::Result<Value> {
    typed(args, "file")
        .into_iter()
        .map(|pair| match pair.split_once('=') {
            Some((local, path)) if !local.is_empty() && !path.is_empty() => {
                Ok(json!({ "path": path, "data": STANDARD.encode(local_file(local)?) }))
            }
            _ => Err(usage(format!("--file is LOCAL=PATH, not {pair:?}"))),
        })
        .collect::<cli_engine::Result<Vec<_>>>()
        .map(Value::Array)
}

/// Every `--private-network`, or `None` when there is none.
fn private_networks(args: &Map<String, Value>) -> Option<Value> {
    let ids = typed(args, "private-network");
    (!ids.is_empty()).then(|| json!(ids))
}

/// Every `--file-system`, or `None` when there is none.
fn file_systems(args: &Map<String, Value>) -> cli_engine::Result<Option<Value>> {
    let typed = match args.get("file-system") {
        Some(Value::Array(typed)) => typed.clone(),
        Some(one) => vec![one.clone()],
        None => return Ok(None),
    };
    typed
        .iter()
        .filter_map(Value::as_str)
        .map(attachment)
        .collect::<cli_engine::Result<Vec<_>>>()
        .map(|list| Some(Value::Array(list)))
}

/// One `--file-system`, `ID:PATH[:ro|:rw]`. A path holds no colon. The API checks the ID and the path.
fn attachment(typed: &str) -> cli_engine::Result<Value> {
    let bad = || {
        usage(format!(
            "--file-system is ID:PATH, with :ro to refuse writes, not {typed:?}"
        ))
    };
    let (id, rest) = typed.split_once(':').ok_or_else(bad)?;
    let (path, access) = match rest.split_once(':') {
        None => (rest, "SANDBOX_FILE_SYSTEM_ACCESS_READ_WRITE"),
        Some((path, "rw")) => (path, "SANDBOX_FILE_SYSTEM_ACCESS_READ_WRITE"),
        Some((path, "ro")) => (path, "SANDBOX_FILE_SYSTEM_ACCESS_READ_ONLY"),
        Some(_) => return Err(bad()),
    };
    if id.is_empty() || path.is_empty() {
        return Err(bad());
    }
    Ok(json!({ "fileSystemId": id, "path": path, "access": access }))
}

fn settings(args: &Map<String, Value>) -> cli_engine::Result<Value> {
    let class = match given(args, "class") {
        Some("computer") => "SANDBOX_CLASS_COMPUTER",
        _ => "SANDBOX_CLASS_CODE",
    };
    let mut settings =
        json!({ "name": args.get("name"), "class": class, "defaultSize": size(args) });
    if let Some(idle) = args.get("idle-timeout") {
        settings["defaultIdleTimeoutSeconds"] = idle.clone();
    }
    if let Some(action) = given(args, "egress") {
        settings["defaultEgressPolicy"] = json!({ "defaultAction": egress_action(action) });
    }
    if let Some(list) = file_systems(args)? {
        settings["fileSystems"] = list;
    }
    if let Some(list) = private_networks(args) {
        settings["privateNetworkIds"] = list;
    }
    Ok(settings)
}

fn egress_action(word: &str) -> &'static str {
    match word {
        "allow" => "EGRESS_ACTION_ALLOW",
        _ => "EGRESS_ACTION_DENY",
    }
}

/// One `--rule`, `ACTION=DESTINATION[,PORT[-PORT]]`. A destination with a `/` is a CIDR block and `any` is none. The ports
/// follow a comma, as an IPv6 block holds colons.
fn egress_rule(typed: &str) -> cli_engine::Result<Value> {
    let bad = || {
        usage(format!(
            "--rule is ACTION=DESTINATION[,PORT[-PORT]] with ACTION allow or deny, not {typed:?}"
        ))
    };
    let (action, rest) = typed.split_once('=').ok_or_else(bad)?;
    if action != "allow" && action != "deny" {
        return Err(bad());
    }
    let (destination, ports) = match rest.split_once(',') {
        Some((destination, ports)) => (destination, Some(ports)),
        None => (rest, None),
    };
    let mut rule = json!({ "action": egress_action(action) });
    match destination {
        "" => return Err(bad()),
        "any" => {}
        cidr if cidr.contains('/') => rule["cidr"] = json!(cidr),
        domain => rule["domain"] = json!(domain),
    }
    if let Some(ports) = ports {
        let (first, last) = ports.split_once('-').unwrap_or((ports, ports));
        let port = |text: &str| text.parse::<u16>().map_err(|_| bad());
        let (first, last) = (port(first)?, port(last)?);
        if first == 0 || last < first {
            return Err(bad());
        }
        rule["portFrom"] = json!(first);
        rule["portTo"] = json!(last);
    }
    Ok(rule)
}

/// The start and end of `--since` before `now`, as the API reads times.
fn window(since: &str, now: SystemTime) -> cli_engine::Result<(String, String)> {
    let start = humantime::parse_duration(since)
        .ok()
        .filter(|span| *span > Duration::ZERO)
        .and_then(|span| now.checked_sub(span))
        .filter(|start| *start >= SystemTime::UNIX_EPOCH)
        .ok_or_else(|| {
            usage(format!(
                "--since is a time span such as 30m or 24h, not {since:?}"
            ))
        })?;
    let text = |at| humantime::format_rfc3339_seconds(at).to_string();
    Ok((text(start), text(now)))
}

/// A whole value from a file, or from standard input for `-`, without its final line break.
fn secret_file(path: &str) -> cli_engine::Result<String> {
    let mut value = String::new();
    let read = if path == "-" {
        std::io::stdin().read_to_string(&mut value).map(drop)
    } else {
        std::fs::read_to_string(path).map(|read| value = read)
    };
    read.map_err(|e| error("failed_precondition", format!("cannot read {path}: {e}")))?;
    let value = value.trim_end_matches(['\r', '\n']);
    if value.is_empty() {
        return Err(usage(format!("the file {path} is empty")));
    }
    Ok(value.to_string())
}

fn image_source(args: &Map<String, Value>) -> cli_engine::Result<Value> {
    let mut image = json!({ "image": args.get("image") });
    if let (Some(user), Some(path)) = (
        given(args, "registry-user"),
        given(args, "registry-password-file"),
    ) {
        image["credentials"] = json!({ "username": user, "password": secret_file(path)? });
    }
    Ok(image)
}

fn repository_source(url: &str, args: &Map<String, Value>) -> Value {
    let mut repository = json!({ "url": url });
    if let Some(typed) = given(args, "ref") {
        repository["ref"] = json!(typed);
    }
    if let Some(path) = given(args, "devcontainer-path") {
        repository["devcontainerPath"] = json!(path);
    }
    if let Some(name) = given(args, "repository-secret") {
        repository["secret"] = json!(name);
    }
    repository
}

/// `--archive BUCKET/KEY`: the bucket ends at the first `/`, as a key may hold more of them.
fn archive_source(typed: &str) -> cli_engine::Result<Value> {
    match typed.split_once('/') {
        Some((bucket, key)) if !bucket.is_empty() && !key.is_empty() => {
            Ok(json!({ "bucket": bucket, "objectKey": key }))
        }
        _ => Err(usage(format!("--archive is BUCKET/KEY, not {typed:?}"))),
    }
}

fn dockerfile_source(args: &Map<String, Value>) -> cli_engine::Result<Value> {
    let path = given(args, "dockerfile").unwrap_or_default();
    let text = std::fs::read_to_string(path)
        .map_err(|e| usage(format!("cannot read the Dockerfile {path}: {e}")))?;
    if text.is_empty() {
        return Err(usage(format!("the Dockerfile {path} is empty")));
    }
    if text.len() > DOCKERFILE_BYTES {
        return Err(usage(format!("the Dockerfile {path} is over 64 KiB")));
    }
    Ok(json!({ "dockerfile": text }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_names_an_action_a_destination_and_ports() {
        assert_eq!(
            egress_rule("allow=api.example.com,443").unwrap(),
            json!({"action": "EGRESS_ACTION_ALLOW", "domain": "api.example.com", "portFrom": 443, "portTo": 443})
        );
        assert_eq!(
            egress_rule("deny=2001:db8::/32,1000-2000").unwrap(),
            json!({"action": "EGRESS_ACTION_DENY", "cidr": "2001:db8::/32", "portFrom": 1000, "portTo": 2000})
        );
        assert_eq!(
            egress_rule("deny=any").unwrap(),
            json!({"action": "EGRESS_ACTION_DENY"})
        );
        for bad in [
            "allow",
            "drop=a.example",
            "allow=",
            "allow=a.example,0",
            "allow=a.example,9-8",
            "allow=a.example,65536",
        ] {
            assert!(egress_rule(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_system_names_an_id_a_path_and_maybe_that_it_is_read_only() {
        assert_eq!(
            attachment("fs-1:/data").unwrap(),
            json!({"fileSystemId": "fs-1", "path": "/data", "access": "SANDBOX_FILE_SYSTEM_ACCESS_READ_WRITE"})
        );
        assert_eq!(
            attachment("fs-1:/data:ro").unwrap()["access"],
            "SANDBOX_FILE_SYSTEM_ACCESS_READ_ONLY"
        );
        assert_eq!(
            attachment("fs-1:/data:rw").unwrap()["access"],
            "SANDBOX_FILE_SYSTEM_ACCESS_READ_WRITE"
        );
        for bad in [
            "",
            "fs-1",
            ":/data",
            "fs-1:",
            "fs-1:/data:x",
            "fs-1:/a:b:ro",
        ] {
            assert!(attachment(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_archive_is_a_bucket_and_a_key_with_its_slashes() {
        assert_eq!(
            archive_source("images/team/app.tar").unwrap(),
            json!({"bucket": "images", "objectKey": "team/app.tar"})
        );
        for bad in ["", "images", "images/", "/app.tar"] {
            assert!(archive_source(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_key_of_another_provider_comes_from_a_file_and_is_not_printed() {
        let path = std::env::temp_dir().join(format!("phron-external-key-{}", std::process::id()));
        std::fs::write(&path, "s3cr3t\n").unwrap();
        let typed: Map<String, Value> = [
            ("external-access-key-id".to_string(), json!("AKID")),
            (
                "external-secret-access-key-file".to_string(),
                json!(path.to_str().unwrap()),
            ),
        ]
        .into_iter()
        .collect();
        let request = |destination: Value| {
            let mut request = Map::new();
            request.insert("destination".to_string(), destination);
            request
        };

        let mut outside = request(json!({"bucketName": "b", "external": {"region": "r"}}));
        complete(RULE_CREATE, &typed, &mut outside).unwrap();
        assert_eq!(
            outside["destination"]["external"]["key"],
            json!({"accessKeyId": "AKID", "secretAccessKey": "s3cr3t"})
        );
        redact(&mut outside);
        assert!(!serde_json::to_string(&outside).unwrap().contains("s3cr3t"));

        let mut resumed = Map::new();
        complete(RULE_UPDATE, &typed, &mut resumed).unwrap();
        redact(&mut resumed);
        assert_eq!(resumed["externalKey"]["accessKeyId"], "AKID");
        assert!(!serde_json::to_string(&resumed).unwrap().contains("s3cr3t"));

        // Typed inline, without a key, or for a bucket of Phron's: refused.
        let inline = json!({"external": {"key": {"secretAccessKey": "typed"}}});
        assert!(complete(RULE_CREATE, &typed, &mut request(inline)).is_err());
        let none = Map::new();
        assert!(complete(RULE_CREATE, &none, &mut request(json!({"external": {}}))).is_err());
        assert!(
            complete(
                RULE_CREATE,
                &typed,
                &mut request(json!({"bucketName": "b"}))
            )
            .is_err()
        );
        assert!(complete(RULE_CREATE, &none, &mut request(json!({"bucketName": "b"}))).is_ok());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn since_is_a_span_before_now() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(172_800);
        assert_eq!(
            window("24h", now).unwrap(),
            (
                "1970-01-02T00:00:00Z".to_string(),
                "1970-01-03T00:00:00Z".to_string()
            )
        );
        assert_eq!(window("1h30m", now).unwrap().0, "1970-01-02T22:30:00Z");
        for bad in ["", "0s", "-1h", "soon", "9000000h"] {
            assert!(window(bad, now).is_err(), "{bad}");
        }
    }
}

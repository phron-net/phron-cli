//! What the generated commands must not leave to the API: a value left out that would clear one, an address typed as an
//! address, and a list that comes in pages.

use std::collections::HashSet;
use std::net::IpAddr;

use serde_json::{Map, Value, json};

use crate::client::{Api, error, usage};

const SERVER_PTR: &str = "ServerService/SetServerIpv6ReverseDns";
const IPV4_PTR: &str = "ServerService/SetIpv4AddressReverseDns";
const LIMITS: &str = "WorkspaceService/SetWorkspaceLimits";
pub const REBOOT: &str = "ServerService/RebootServer";

/// The calls that replace a list: left out, the flag would empty it.
const REPLACES: &[(&str, &str, &str)] = &[
    (
        "ServerService/ReplaceServerFirewall",
        "rules",
        "give --rules: it replaces every rule ('[]' removes them all)",
    ),
    (
        "ServerService/UpdatePrivateNetworkAttachment",
        "allowedAddresses",
        "give --allowed-addresses: it replaces the whole list ('' removes them all)",
    ),
];

/// The operations that answer a list in pages: the list's name and the largest page.
const PAGED: &[(&str, &str, u32)] = &[
    ("WorkspaceService/ListWorkspaceCosts", "workspaces", 1000),
    ("WorkspaceService/ListAuditLog", "entries", 200),
    ("SandboxService/ListSandboxes", "sandboxes", 200),
    ("SandboxService/ListSandboxTemplates", "templates", 200),
    (
        "SandboxService/ListSandboxTemplateVersions",
        "versions",
        200,
    ),
    ("SandboxService/ListWorkspaceSecrets", "secrets", 200),
    ("SandboxService/GetSandboxLogs", "lines", 1000),
];

/// Whether `rpc` sets a reverse DNS name, which is shown when no name is given and removed only with `--remove`.
pub fn is_reverse_dns(rpc: &str) -> bool {
    rpc == SERVER_PTR || rpc == IPV4_PTR
}

/// Refuses a request that says nothing about what it would replace.
pub fn check(rpc: &str, request: &Map<String, Value>) -> cli_engine::Result<()> {
    for (operation, field, message) in REPLACES {
        if rpc == *operation && !request.contains_key(*field) {
            return Err(usage(*message));
        }
    }
    if rpc == LIMITS && !request.contains_key("maxServers") && !request.contains_key("maxVcpus") {
        return Err(usage(
            "give --max-servers, --max-vcpus or both (0 is no limit)",
        ));
    }
    Ok(())
}

/// Shows the reverse DNS name instead of setting one.
pub async fn show_reverse_dns(
    api: &Api,
    rpc: &str,
    request: &Map<String, Value>,
) -> cli_engine::Result<Value> {
    if rpc == IPV4_PTR {
        let id = request.get("ipv4AddressId").cloned().unwrap_or_default();
        return api
            .call(
                "ServerService/GetIpv4Address",
                &json!({ "ipv4AddressId": id }),
            )
            .await;
    }
    let id = request.get("serverId").cloned().unwrap_or_default();
    let found = api
        .call("ServerService/GetServer", &json!({ "serverId": id }))
        .await?;
    Ok(json!({
        "serverId": id,
        "ipv6ReverseDns": found["server"]["ipv6ReverseDns"].as_str().unwrap_or_default(),
    }))
}

/// Fills in what a request would otherwise clear, and turns a dotted IPv4 address into its ID.
pub async fn complete(
    api: &Api,
    rpc: &str,
    request: &mut Map<String, Value>,
) -> cli_engine::Result<()> {
    let typed = request
        .get("ipv4AddressId")
        .and_then(Value::as_str)
        .filter(|given| given.parse::<IpAddr>().is_ok())
        .map(str::to_string);
    if let Some(address) = typed {
        let list = api
            .call("ServerService/ListIpv4Addresses", &json!({}))
            .await?;
        let id = list["ipv4Addresses"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["address"].as_str() == Some(address.as_str()))
            .and_then(|a| a["id"].as_str())
            .ok_or_else(|| {
                error(
                    "not_found",
                    format!("no IPv4 Address {address} in your Organization"),
                )
            })?;
        request.insert("ipv4AddressId".to_string(), Value::String(id.to_string()));
    }
    // A limit not given keeps the one the Workspace has: the API replaces both.
    if rpc == LIMITS && !(request.contains_key("maxServers") && request.contains_key("maxVcpus")) {
        let id = request.get("workspaceId").cloned().unwrap_or_default();
        let list = api
            .call("WorkspaceService/ListWorkspaces", &json!({}))
            .await?;
        let workspace = list["workspaces"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|w| w["id"] == id)
            .ok_or_else(|| error("not_found", "no Workspace with that ID"))?;
        for field in ["maxServers", "maxVcpus"] {
            if !request.contains_key(field) {
                // A field at its zero value is left out of the answer.
                let kept = workspace.get(field).cloned().unwrap_or_else(|| json!(0));
                request.insert(field.to_string(), kept);
            }
        }
    }
    Ok(())
}

/// Whether `request` asks for a whole list that the API gives in pages.
pub fn is_paged(rpc: &str, request: &Map<String, Value>) -> bool {
    PAGED.iter().any(|(operation, ..)| *operation == rpc)
        && !request.contains_key("pageSize")
        && !request.contains_key("pageToken")
}

/// Every page of a list as one answer: the first page's figures and the lines of all.
pub async fn all_pages(
    api: &Api,
    rpc: &str,
    mut request: Map<String, Value>,
) -> cli_engine::Result<Value> {
    let (list, size) = PAGED
        .iter()
        .find(|(operation, ..)| *operation == rpc)
        .map(|(_, list, size)| (*list, *size))
        .ok_or_else(|| error("internal", format!("{rpc} does not come in pages")))?;
    request.insert("pageSize".to_string(), json!(size));
    let mut answer = api.call(rpc, &Value::Object(request.clone())).await?;
    let mut lines = answer[list].as_array().cloned().unwrap_or_default();
    let mut seen = HashSet::new();
    let mut next = answer["nextPageToken"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    while !next.is_empty() {
        if !seen.insert(next.clone()) {
            return Err(error(
                "internal",
                "the API repeated a page token; the list cannot be read to its end",
            ));
        }
        request.insert("pageToken".to_string(), Value::String(next));
        let page = api.call(rpc, &Value::Object(request.clone())).await?;
        lines.extend(page[list].as_array().cloned().unwrap_or_default());
        next = page["nextPageToken"]
            .as_str()
            .unwrap_or_default()
            .to_string();
    }
    if let Some(object) = answer.as_object_mut() {
        object.remove("nextPageToken");
        object.insert(list.to_string(), Value::Array(lines));
    }
    Ok(answer)
}

/// `restart --force`: the API has no hard reboot, so the power is cut and the Server started. A Server that is not running
/// is refused first: the stop would do nothing and the start would turn it on.
pub async fn hard_restart(api: &Api, server_id: &str) -> cli_engine::Result<Value> {
    let server = api.find_server(server_id).await?;
    if server.state != "SERVER_STATE_RUNNING" {
        return Err(error(
            "failed_precondition",
            format!("{}: a hard restart needs a running Server", server.label()),
        ));
    }
    api.call(
        "ServerService/StopServer",
        &json!({ "serverId": server.id, "force": true }),
    )
    .await?;
    api.call(
        "ServerService/StartServer",
        &json!({ "serverId": server.id }),
    )
    .await
}

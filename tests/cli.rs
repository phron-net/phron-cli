//! The commands driven end to end against a stand-in API.

use std::process::Stdio;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use phron::{Api, Config, arguments, cli};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use wiremock::matchers::{body_json, body_string, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID: &str = "01930000-0000-7000-8000-000000000001";

async fn server() -> (MockServer, Api) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": "t"})))
        .mount(&server)
        .await;
    let api = Api::new(Config {
        client_id: "id".to_string(),
        client_secret: "secret".to_string(),
        endpoint: server.uri(),
        token_url: format!("{}/oauth/token", server.uri()),
    })
    .unwrap();
    (server, api)
}

async fn answer(server: &MockServer, rpc: &str, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/zonhoren.phron.v1.{rpc}")))
        .and(header("authorization", "Bearer t"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn run(api: &Api, args: &[&str]) -> (i32, String) {
    run_as(api, args, "json").await
}

async fn run_as(api: &Api, args: &[&str], format: &str) -> (i32, String) {
    let mut line = vec!["phron"];
    line.extend(args);
    line.extend(["--output", format]);
    let line = line.into_iter().map(Into::into).collect();
    let output = phron::run(&cli(api.clone()).unwrap(), line).await;
    (output.exit_code, output.rendered)
}

/// The requests the stand-in got, other than sign-ins.
async fn calls(server: &MockServer) -> Vec<(String, Value)> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() != "/oauth/token")
        .map(|r| {
            (
                r.url.path().to_string(),
                serde_json::from_slice(&r.body).unwrap_or(Value::Null),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_read_command_prints_what_the_api_answers() {
    let (server, api) = server().await;
    let list = json!({"servers": [{"id": ID, "name": "web"}]});
    answer(&server, "ServerService/ListServers", 200, list).await;
    let (code, out) = run(&api, &["server", "list"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("web"), "{out}");
}

#[tokio::test]
async fn a_person_is_shown_a_list_as_a_table() {
    let (server, api) = server().await;
    let key = json!({"id": ID, "name": "laptop", "fingerprint": "SHA256:x", "publicKey": "ssh-ed25519 AAAA"});
    answer(
        &server,
        "ServerService/ListSshKeys",
        200,
        json!({"sshKeys": [key]}),
    )
    .await;
    let (code, shown) = run_as(&api, &["ssh-key", "list"], "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(!shown.contains('{'), "{shown}");
    let lines: Vec<&str> = shown.lines().collect();
    let heads = lines
        .iter()
        .position(|l| l.contains("ID") && l.contains("NAME"));
    let row = lines
        .iter()
        .position(|l| l.contains(ID) && l.contains("laptop"));
    assert!(heads.is_some() && heads < row, "{shown}");
}

#[tokio::test]
async fn an_empty_list_is_an_empty_list() {
    let (server, api) = server().await;
    answer(&server, "ServerService/ListServers", 200, json!({})).await;
    let (_, printed) = run(&api, &["server", "list"]).await;
    let printed: Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(printed["data"]["servers"], json!([]));
    let (_, shown) = run_as(&api, &["server", "list"], "human").await;
    assert!(shown.contains("(no results)"), "{shown}");
}

#[tokio::test]
async fn a_person_is_shown_what_a_dry_run_would_send() {
    let (_server, api) = server().await;
    let args = ["ssh-key", "delete", ID, "--dry-run"];
    let (code, shown) = run_as(&api, &args, "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("ServerService/DeleteSshKey"), "{shown}");
    assert!(shown.contains(ID), "{shown}");
}

#[tokio::test]
async fn a_destructive_command_does_nothing_without_yes() {
    let (server, api) = server().await;
    let (code, out) = run(&api, &["server", "delete", "web"]).await;
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("--yes"), "{out}");
    assert!(calls(&server).await.is_empty());
}

#[tokio::test]
async fn with_yes_it_runs_on_the_server_the_name_stands_for() {
    let (server, api) = server().await;
    let list = json!({"servers": [{"id": ID, "name": "web"}]});
    answer(&server, "ServerService/ListServers", 200, list).await;
    Mock::given(method("POST"))
        .and(path("/zonhoren.phron.v1.ServerService/DeleteServer"))
        .and(body_json(json!({"serverId": ID})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let (code, out) = run(&api, &["server", "delete", "web", "--yes"]).await;
    assert_eq!(code, 0, "{out}");
}

#[tokio::test]
async fn the_only_copy_of_a_disk_is_deleted_only_when_that_is_said() {
    let (server, api) = server().await;
    let delete = "/zonhoren.phron.v1.ServerService/DeleteServerDiskBackup";
    let refusal =
        json!({"code": "failed_precondition", "message": "this is the only copy of the disk"});
    Mock::given(method("POST"))
        .and(path(delete))
        .and(body_json(json!({"serverId": ID, "diskBackupId": "b1"})))
        .respond_with(ResponseTemplate::new(400).set_body_json(refusal))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(delete))
        .and(body_json(
            json!({"serverId": ID, "diskBackupId": "b1", "discardOnlyCopy": true}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let line = ["server", "backup", "delete", ID, "b1"];

    // --yes answers the question every delete asks, and nothing more: the API's refusal is printed.
    let (code, out) = run(&api, &[&line[..], &["--yes"]].concat()).await;
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("failed_precondition"), "{out}");
    assert!(out.contains("this is the only copy of the disk"), "{out}");

    // The flag alone does not answer that question.
    let (code, out) = run(&api, &[&line[..], &["--discard-only-copy"]].concat()).await;
    assert_eq!(code, 2, "{out}");
    assert_eq!(calls(&server).await.len(), 1);

    let both = ["--discard-only-copy", "--yes"];
    let (code, out) = run(&api, &[&line[..], &both].concat()).await;
    assert_eq!(code, 0, "{out}");
}

#[tokio::test]
async fn a_backup_list_marks_the_only_copy_of_a_disk() {
    let (server, api) = server().await;
    let backup = |only: bool| {
        let mut backup = json!({"id": ID, "name": "Before restore", "state": "SERVER_DISK_BACKUP_STATE_READY",
            "kind": "SERVER_DISK_BACKUP_KIND_PRE_RESTORE", "serverId": ID, "diskGib": 40,
            "createdAt": "2026-01-02T03:04:05Z", "expiresAt": "2026-01-09T03:04:05Z"});
        if only {
            backup["onlyCopyOfDisk"] = json!(true);
        }
        json!({"diskBackups": [backup]})
    };
    let rpc = "/zonhoren.phron.v1.ServerService/ListServerDiskBackups";
    for only in [true, false] {
        Mock::given(method("POST"))
            .and(path(rpc))
            .respond_with(ResponseTemplate::new(200).set_body_json(backup(only)))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    // A table too wide for the terminal loses columns, never this one.
    let (code, shown) = run_as(&api, &["server", "backup", "list", ID], "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("ONLY COPY OF DISK"), "{shown}");
    assert!(shown.contains("yes"), "{shown}");
    let (code, shown) = run_as(&api, &["server", "backup", "list", ID], "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(!shown.contains("ONLY COPY"), "{shown}");
}

#[tokio::test]
async fn the_audit_log_is_read_page_by_page() {
    let (server, api) = server().await;
    let rpc = "/zonhoren.phron.v1.WorkspaceService/ListAuditLog";
    let entry = |action: &str| json!({"id": ID, "action": action});
    Mock::given(method("POST"))
        .and(path(rpc))
        .and(body_json(json!({"pageSize": 200})))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"entries": [entry("server.create")], "nextPageToken": "p2"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(rpc))
        .and(body_json(json!({"pageSize": 200, "pageToken": "p2"})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"entries": [entry("server.stop")]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (code, out) = run(&api, &["audit-log", "list"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("server.create") && out.contains("server.stop"),
        "{out}"
    );
}

#[tokio::test]
async fn a_dry_run_shows_the_request_and_sends_nothing() {
    let (server, api) = server().await;
    let (code, out) = run(&api, &["server", "delete", "web", "--dry-run"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("ServerService/DeleteServer"), "{out}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_refusal_keeps_the_apis_code_and_message() {
    let (server, api) = server().await;
    let refusal = json!({"code": "permission_denied", "message": "not for this role"});
    answer(&server, "ServerService/ListServers", 403, refusal).await;
    let (code, out) = run(&api, &["server", "list"]).await;
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("permission_denied"), "{out}");
    assert!(out.contains("not for this role"), "{out}");
}

#[tokio::test]
async fn a_call_that_makes_something_carries_an_idempotency_key() {
    let (server, api) = server().await;
    answer(&server, "WorkspaceService/CreateWorkspace", 200, json!({})).await;
    let (code, out) = run(&api, &["workspace", "create", "entity-a"]).await;
    assert_eq!(code, 0, "{out}");
    let calls = calls(&server).await;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1["name"], "entity-a");
    assert_eq!(calls[0].1["requestId"].as_str().unwrap().len(), 36);
}

#[tokio::test]
async fn a_dry_run_shows_that_an_idempotency_key_will_be_made() {
    let (server, api) = server().await;
    let create = ["workspace", "create", "entity-a", "--dry-run"];
    let (code, out) = run(&api, &create).await;
    assert_eq!(code, 0, "{out}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        shown["data"]["request"]["requestId"], "<a new UUID>",
        "{out}"
    );

    // One that is given is shown as it is.
    let (code, out) = run(&api, &[&create[..], &["--request-id", ID]].concat()).await;
    assert_eq!(code, 0, "{out}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(shown["data"]["request"]["requestId"], ID, "{out}");
    assert!(calls(&server).await.is_empty());

    // Its help and its schema say the same, and that it may be left out.
    let (code, out) = run(&api, &["workspace", "create", "--schema"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Left out, phron makes a new one"), "{out}");
}

#[tokio::test]
async fn schema_describes_a_command_without_calling_anything() {
    let (server, api) = server().await;
    let (code, out) = run(&api, &["server", "delete", "--schema"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("SERVER_ID"), "{out}");
    assert!(out.contains("destructive"), "{out}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn every_command_builds_its_help() {
    let (_server, api) = server().await;
    for args in [
        &["--help"][..],
        &["server", "--help"],
        &["server", "create", "--help"],
        &["server", "mail-ports", "request", "--help"],
        &["load-balancer", "create", "--help"],
        &["storage", "key", "create", "--help"],
        &["ssh-proxy", "--help"],
        &["server", "ssh", "--help"],
        &["server", "scp", "--help"],
        &["server", "console", "--help"],
        &["server", "vnc", "--help"],
        &["sandbox", "--help"],
        &["sandbox", "exec", "--help"],
        &["sandbox", "ssh", "--help"],
        &["sandbox", "scp", "--help"],
        &["sandbox", "files", "watch", "--help"],
    ] {
        let (code, out) = run(&api, args).await;
        assert_eq!(code, 0, "{args:?}: {out}");
    }
}

#[tokio::test]
async fn ssh_and_scp_options_that_phron_also_has_do_not_stop_at_phron() {
    let (server, api) = server().await;
    answer(&server, "ServerService/ListServers", 200, json!({})).await;
    for words in [
        "server ssh ghost -o StrictHostKeyChecking=no",
        "server scp -o StrictHostKeyChecking=no file ghost:/tmp/",
    ] {
        let line = ["phron", "--output", "json"]
            .into_iter()
            .chain(words.split(' '))
            .map(Into::into);
        let output = cli(api.clone()).unwrap().run(arguments(line)).await;
        assert!(
            output.rendered.contains("no Server is named ghost"),
            "{words}: {}",
            output.rendered
        );
    }
}

/// The program itself, as ssh runs it: what it reads on standard input comes back on standard output through the tunnel.
#[tokio::test]
async fn ssh_proxy_carries_bytes_between_standard_input_and_the_tunnel() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        if let Some(Ok(message)) = socket.next().await {
            socket.send(message).await.unwrap();
        }
        let _ = socket.close(None).await;
        while socket.next().await.is_some() {}
    });
    let (tokens, _) = server().await;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_phron"))
        .args(["ssh-proxy", "--server", ID])
        .env("PHRON_CLIENT_ID", "id")
        .env("PHRON_CLIENT_SECRET", "secret")
        .env("PHRON_ENDPOINT", format!("http://{address}"))
        .env("PHRON_TOKEN_URL", format!("{}/oauth/token", tokens.uri()))
        .env("NO_PROXY", "127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"SSH-2.0-test").await.unwrap();
    drop(stdin);
    let output = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
        .await
        .expect("ssh-proxy did not end")
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    assert_eq!(output.stdout, b"SSH-2.0-test", "{errors}");
}

/// The API replaces both limits: the one not given is read and sent back.
#[tokio::test]
async fn a_limit_left_out_is_kept() {
    let (server, api) = server().await;
    let list = json!({"workspaces": [{"id": ID, "maxServers": 3, "maxVcpus": 16}]});
    answer(&server, "WorkspaceService/ListWorkspaces", 200, list).await;
    answer(
        &server,
        "WorkspaceService/SetWorkspaceLimits",
        200,
        json!({}),
    )
    .await;
    let (code, out) = run(&api, &["workspace", "limits", ID, "--max-servers", "10"]).await;
    assert_eq!(code, 0, "{out}");
    let calls = calls(&server).await;
    assert_eq!(
        calls[1].1,
        json!({"workspaceId": ID, "maxServers": 10, "maxVcpus": 16})
    );
}

#[tokio::test]
async fn reverse_dns_is_removed_only_when_asked() {
    let (server, api) = server().await;
    let found = json!({"server": {"id": ID, "ipv6ReverseDns": "mail.example.com"}});
    answer(&server, "ServerService/GetServer", 200, found).await;
    answer(
        &server,
        "ServerService/SetServerIpv6ReverseDns",
        200,
        json!({}),
    )
    .await;
    let (code, out) = run(&api, &["server", "reverse-dns", ID]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("mail.example.com"), "{out}");
    let (code, out) = run(&api, &["server", "reverse-dns", ID, "--remove"]).await;
    assert_eq!(code, 0, "{out}");
    let calls = calls(&server).await;
    assert_eq!(calls.len(), 2);
    assert!(calls[0].0.ends_with("GetServer"), "{calls:?}");
    assert_eq!(calls[1].1, json!({"serverId": ID, "reverseDns": ""}));
}

#[tokio::test]
async fn a_replaced_list_must_be_given() {
    let (server, api) = server().await;
    let (code, out) = run(&api, &["server", "firewall", "replace", ID]).await;
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("--rules"), "{out}");
    assert!(calls(&server).await.is_empty());
}

#[tokio::test]
async fn an_ipv4_address_is_typed_as_itself() {
    let (server, api) = server().await;
    let list = json!({"ipv4Addresses": [{"id": ID, "address": "203.0.113.10"}]});
    answer(&server, "ServerService/ListIpv4Addresses", 200, list).await;
    answer(&server, "ServerService/DetachIpv4Address", 200, json!({})).await;
    let (code, out) = run(&api, &["ipv4", "detach", "203.0.113.10"]).await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(calls(&server).await[1].1, json!({"ipv4AddressId": ID}));
}

#[tokio::test]
async fn a_forced_restart_cuts_the_power_then_starts() {
    let (server, api) = server().await;
    let found = json!({"server": {"id": ID, "state": "SERVER_STATE_RUNNING"}});
    answer(&server, "ServerService/GetServer", 200, found).await;
    answer(&server, "ServerService/StopServer", 200, json!({})).await;
    answer(&server, "ServerService/StartServer", 200, json!({})).await;
    let (code, out) = run(&api, &["server", "restart", ID, "--force"]).await;
    assert_eq!(code, 0, "{out}");
    let sent: Vec<String> = calls(&server).await.into_iter().map(|c| c.0).collect();
    assert!(
        sent[1].ends_with("StopServer") && sent[2].ends_with("StartServer"),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_forced_restart_previews_the_stop_and_the_start() {
    let (_server, api) = server().await;
    let (code, out) = run(&api, &["server", "restart", ID, "--force", "--dry-run"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("ServerService/StartServer"), "{out}");
    assert!(!out.contains("RebootServer"), "{out}");
}

/// The documented statuses: 1 for a refusal, 2 for a command written wrongly, whatever the message says.
#[tokio::test]
async fn exit_statuses_do_not_depend_on_the_words_of_a_refusal() {
    let (server, api) = server().await;
    let refusal =
        json!({"code": "not_found", "message": "Workspace not found; authentication invalid"});
    answer(&server, "ServerService/ListServers", 404, refusal).await;
    assert_eq!(run(&api, &["server", "list"]).await.0, 1);
    assert_eq!(run(&api, &["server", "delete", "web"]).await.0, 2);
    assert_eq!(run(&api, &["server", "get"]).await.0, 2);
    assert_eq!(run(&api, &["workspace", "limits", ID]).await.0, 2);
}

#[tokio::test]
async fn it_runs_under_whatever_name_its_file_has() {
    let (_server, api) = server().await;
    for file in ["phron-0.9.0", "/opt/tools/phron_linux", "phron.exe"] {
        let line = arguments([file, "version"].map(Into::into));
        let output = cli(api.clone()).unwrap().run(line).await;
        assert_eq!(output.exit_code, 0, "{file}: {}", output.rendered);
    }
}

#[tokio::test]
async fn version_prints_the_version_alone() {
    let (_server, api) = server().await;
    let (code, out) = run(&api, &["version"]).await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.trim(), format!("phron {}", env!("CARGO_PKG_VERSION")));
}

/// An agent builds a `--size` from the schema alone.
#[tokio::test]
async fn the_schema_says_what_a_json_field_takes() {
    let (_server, api) = server().await;
    let (code, out) = run(&api, &["server", "create", "--schema"]).await;
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("memoryGib") && out.contains("SERVER_TIER_"),
        "{out}"
    );
}

/// What 0.7 scripts pass, and a bad query: written wrongly, and nothing is sent, least of all a change.
#[tokio::test]
async fn a_flag_written_wrongly_exits_2_before_anything_is_sent() {
    let (server, api) = server().await;
    let delete = ["server", "delete", "web", "--yes"];
    for (flags, format) in [
        (&[][..], "text"),
        (&["--expr", "servers["][..], "json"),
        (&["--filter", "a =="][..], "json"),
        (&["--timeout", "soon"][..], "json"),
        (&["--fields", "nothing"][..], "json"),
    ] {
        let line = [&delete[..], flags].concat();
        let (code, out) = run_as(&api, &line, format).await;
        assert_eq!(code, 2, "{flags:?} {format}: {out}");
    }
    let (_, out) = run_as(&api, &["server", "list"], "text").await;
    assert!(out.contains("invalid_argument"), "{out}");
    assert_eq!(run(&api, &["server", "lsit"]).await.0, 2);
    assert_eq!(
        run(&api, &["ssh-key", "delete", ID, "--filter", "id"])
            .await
            .0,
        2
    );
    assert!(calls(&server).await.is_empty());
}

#[tokio::test]
async fn filter_and_fields_cut_a_list_down() {
    let (server, api) = server().await;
    let list = json!({"servers": [
        {"id": ID, "name": "web", "state": "SERVER_STATE_RUNNING"},
        {"id": ID, "name": "db", "state": "SERVER_STATE_STOPPED"},
    ]});
    answer(&server, "ServerService/ListServers", 200, list).await;
    let line = [
        "server",
        "list",
        "--filter",
        "state=='SERVER_STATE_RUNNING'",
        "--fields",
        "id,name",
    ];
    let (code, out) = run(&api, &line).await;
    assert_eq!(code, 0, "{out}");
    let printed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        printed["data"],
        json!({"servers": [{"id": ID, "name": "web"}]})
    );
    let (code, shown) = run_as(&api, &line, "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("web") && !shown.contains("db"), "{shown}");
    assert!(!shown.contains("STATE"), "{shown}");
}

#[tokio::test]
async fn a_table_at_80_columns_keeps_what_a_row_is_read_for() {
    let (server, api) = server().await;
    let address = json!({"id": ID, "workspaceId": ID, "location": "fsn1", "address": "203.0.113.10",
        "serverId": ID, "state": "IPV4_ADDRESS_STATE_ACTIVE"});
    let list = json!({"ipv4Addresses": [address]});
    answer(&server, "ServerService/ListIpv4Addresses", 200, list).await;
    let line = json!({"workspaceId": ID, "name": "a Workspace with quite a long name", "externalRef": "customer-000000001",
        "deleted": true, "currency": "EUR", "amount": "12.3456"});
    let costs = json!({"month": "2026-01", "workspaces": [line]});
    answer(&server, "WorkspaceService/ListWorkspaceCosts", 200, costs).await;
    let (code, shown) = run_as(&api, &["ipv4", "list"], "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("203.0.113.10"), "{shown}");
    let (code, shown) = run_as(&api, &["cost", "month", "2026-01"], "human").await;
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("12.3456"), "{shown}");
}

#[tokio::test]
async fn a_person_reads_a_state_as_a_word_and_a_script_as_the_apis_name() {
    let (server, api) = server().await;
    let list =
        json!({"workspaces": [{"id": ID, "name": "acme", "state": "WORKSPACE_STATE_ACTIVE"}]});
    answer(&server, "WorkspaceService/ListWorkspaces", 200, list).await;
    let (_, shown) = run_as(&api, &["workspace", "list"], "human").await;
    assert!(
        shown.contains("active") && !shown.contains("WORKSPACE_STATE"),
        "{shown}"
    );
    let (_, printed) = run(&api, &["workspace", "list"]).await;
    assert!(printed.contains("WORKSPACE_STATE_ACTIVE"), "{printed}");
}

#[tokio::test]
async fn a_dry_run_does_not_show_a_name_as_an_id() {
    let (server, api) = server().await;
    let (code, out) = run(&api, &["server", "delete", "web", "--dry-run"]).await;
    assert_eq!(code, 0, "{out}");
    let printed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        printed["data"]["request"],
        json!({"serverId": "<ID of web>"})
    );
    assert!(calls(&server).await.is_empty());
}

const SANDBOX: &str = "0199b0a0-0000-7000-8000-000000000001";

/// The stand-in is also every Sandbox's own services. `token` is the access token the API gives; empty is a Role that may
/// not act on the Sandbox.
async fn sandbox(token: &str) -> (MockServer, Api) {
    let (server, api) = server().await;
    answer(
        &server,
        "SandboxService/ListSandboxPorts",
        200,
        json!({"accessToken": token}),
    )
    .await;
    let api = api.with_sandbox_services_at(server.uri());
    (server, api)
}

async fn filesystem(server: &MockServer, rpc: &str, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/filesystem.Filesystem/{rpc}")))
        .and(header("x-access-token", "token-123"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn files_are_listed_and_changed_by_the_sandboxs_own_service() {
    let (server, api) = sandbox("token-123").await;
    let entry = json!({"type": "FILE_TYPE_FILE", "path": "/home/user/a.txt", "size": "6"});
    filesystem(&server, "ListDir", 200, json!({"entries": [entry]})).await;
    filesystem(&server, "Stat", 200, json!({"entry": entry})).await;
    for rpc in ["MakeDir", "Move", "Remove"] {
        filesystem(&server, rpc, 200, json!({})).await;
    }
    for args in [
        &["ls", SANDBOX, "/home/user"][..],
        &["stat", SANDBOX, "/home/user/a.txt"],
        &["mkdir", SANDBOX, "/home/user/d"],
        &["mv", SANDBOX, "/home/user/a.txt", "/home/user/b.txt"],
        &["rm", SANDBOX, "/home/user/b.txt", "--yes"],
    ] {
        let line: Vec<&str> = ["sandbox", "files"].iter().chain(args).copied().collect();
        let (code, out) = run(&api, &line).await;
        assert_eq!(code, 0, "{args:?}: {out}");
    }
    let sent: Vec<Value> = calls(&server)
        .await
        .into_iter()
        .filter(|(path, _)| path.starts_with("/filesystem."))
        .map(|(_, body)| body)
        .collect();
    assert_eq!(
        sent,
        [
            json!({"path": "/home/user", "depth": 1}),
            json!({"path": "/home/user/a.txt"}),
            json!({"path": "/home/user/d"}),
            json!({"source": "/home/user/a.txt", "destination": "/home/user/b.txt"}),
            json!({"path": "/home/user/b.txt"}),
        ]
    );
    let (_, shown) = run_as(
        &api,
        &["sandbox", "files", "ls", SANDBOX, "/home/user"],
        "human",
    )
    .await;
    assert!(shown.contains("/home/user/a.txt"), "{shown}");
}

#[tokio::test]
async fn a_file_goes_up_and_down_as_its_bytes() {
    let (server, api) = sandbox("token-123").await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .and(query_param("path", "/home/user/new.txt"))
        .and(header("x-access-token", "token-123"))
        .and(body_string("abc"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files"))
        .and(query_param("path", "/home/user/a.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string("hello\n"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files"))
        .respond_with(ResponseTemplate::new(404).set_body_string("file not found"))
        .mount(&server)
        .await;
    let folder = tempfile::tempdir().unwrap();
    let local = folder.path().join("local.txt");
    let down = folder.path().join("down.txt");
    let absent = folder.path().join("absent");
    std::fs::write(&local, "abc").unwrap();
    let (local, down) = (local.to_str().unwrap(), down.to_str().unwrap());

    let up = [
        "sandbox",
        "files",
        "upload",
        SANDBOX,
        local,
        "/home/user/new.txt",
    ];
    let (code, out) = run(&api, &up).await;
    assert_eq!(code, 0, "{out}");
    let get = [
        "sandbox",
        "files",
        "download",
        SANDBOX,
        "/home/user/a.txt",
        down,
    ];
    let (code, out) = run(&api, &get).await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(down).unwrap(), "hello\n");

    let missing = absent.to_str().unwrap();
    let get = ["sandbox", "files", "download", SANDBOX, "/no", missing];
    let (code, out) = run(&api, &get).await;
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("file not found"), "{out}");
    assert!(!absent.exists());
}

#[tokio::test]
async fn a_role_that_may_not_act_on_a_sandbox_does_not_reach_it() {
    let (server, api) = sandbox("").await;
    let (code, out) = run(&api, &["sandbox", "files", "ls", SANDBOX, "/home/user"]).await;
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("may not act on this Sandbox"), "{out}");
    assert_eq!(calls(&server).await.len(), 1);
}

#[tokio::test]
async fn a_sandbox_command_written_wrongly_reaches_no_api() {
    let (server, api) = sandbox("token-123").await;
    for words in [
        format!("sandbox exec {SANDBOX} ls"),
        format!("sandbox exec {SANDBOX}"),
        "sandbox exec not-an-id -- ls".to_string(),
        format!("sandbox files ls {SANDBOX}"),
        format!("sandbox files ls {SANDBOX} /tmp --depth 99"),
        format!("sandbox files rm {SANDBOX} /tmp/x"),
        "sandbox files stat not-an-id /tmp".to_string(),
        format!("sandbox files mkdir {SANDBOX} /tmp/d --filter path"),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 2, "{words}: {out}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// The requests to one operation of the Sandbox service.
async fn sent(server: &MockServer, method: &str) -> Vec<Value> {
    let path = format!("/zonhoren.phron.v1.SandboxService/{method}");
    calls(server)
        .await
        .into_iter()
        .filter(|(to, _)| *to == path)
        .map(|(_, body)| body)
        .collect()
}

#[tokio::test]
async fn a_command_and_files_go_to_the_api_as_typed() {
    let (server, api) = server().await;
    let id = "0190f0a0-0000-7000-8000-000000000000";
    for method in ["RunSandboxCommand", "ReadSandboxFile", "WriteSandboxFiles"] {
        answer(&server, &format!("SandboxService/{method}"), 200, json!({})).await;
    }
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "hi\n").unwrap();
    let pair = format!("{}=app/hi.txt", file.path().to_str().unwrap());

    let run_it = [
        "sandbox", "run", id, "ls -la", "--cwd", "/tmp", "--env", "A=b=c", "--yes",
    ];
    let (code, out) = run(&api, &run_it).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "RunSandboxCommand").await[0];
    assert_eq!(body["command"], "ls -la");
    assert_eq!(body["workingDirectory"], "/tmp");
    assert_eq!(body["env"], json!({"A": "b=c"}));

    let (code, out) = run(&api, &["sandbox", "files", "read", id, "app/hi.txt"]).await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        sent(&server, "ReadSandboxFile").await[0]["path"],
        "app/hi.txt"
    );

    let write = ["sandbox", "files", "write", id, "--file", &pair, "--yes"];
    let (code, out) = run(&api, &write).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "WriteSandboxFiles").await[0];
    assert_eq!(
        body["files"],
        json!([{"path": "app/hi.txt", "data": "aGkK"}])
    );

    let (code, out) = run(&api, &["sandbox", "files", "write", id, "--yes"]).await;
    assert_eq!(code, 2, "{out}");
}

#[tokio::test]
async fn a_secrets_value_comes_from_a_file_and_is_never_printed() {
    let (server, api) = server().await;
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "Bearer s3cret\n").unwrap();
    let path = file.path().to_str().unwrap();
    let mut args = vec![
        "sandbox",
        "secret",
        "create",
        "TOKEN",
        "--header",
        "Authorization",
    ];
    args.extend(["--domain", "a.example", "--domain", "b.example"]);

    let (code, out) = run(&api, &[&args[..], &["--value", "s3cret"]].concat()).await;
    assert_eq!(code, 2, "{out}");
    let (code, out) = run(&api, &args).await;
    assert_eq!(code, 2, "{out}");
    args.extend(["--value-file", path]);
    let (code, out) = run(&api, &[&args[..], &["--dry-run"]].concat()).await;
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("s3cret"), "{out}");
    assert!(calls(&server).await.is_empty());

    answer(
        &server,
        "SandboxService/CreateWorkspaceSecret",
        200,
        json!({}),
    )
    .await;
    let (code, out) = run(&api, &args).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "CreateWorkspaceSecret").await[0];
    assert_eq!(body["value"], "Bearer s3cret");
    assert_eq!(body["headerName"], "Authorization");
    assert_eq!(body["domains"], json!(["a.example", "b.example"]));
    assert_eq!(body["requestId"].as_str().unwrap().len(), 36);
}

#[tokio::test]
async fn a_template_takes_its_password_from_a_file_and_its_dockerfile_from_its_path() {
    let (server, api) = server().await;
    answer(
        &server,
        "SandboxService/CreateSandboxTemplate",
        200,
        json!({}),
    )
    .await;
    answer(
        &server,
        "SandboxService/BuildSandboxTemplate",
        200,
        json!({}),
    )
    .await;
    answer(
        &server,
        "SandboxService/PublishSandboxTemplateVersion",
        200,
        json!({}),
    )
    .await;
    let password = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(password.path(), "s3cret\n").unwrap();
    let password = password.path().to_str().unwrap().to_string();
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "FROM debian\n").unwrap();
    let dockerfile = file.path().to_str().unwrap().to_string();

    let create = [
        "sandbox",
        "template",
        "create",
        "agent",
        "--image",
        "r.example/a:1",
        "--vcpus",
        "2",
        "--memory-gib",
        "4",
        "--egress",
        "deny",
        "--registry-user",
        "deploy",
        "--registry-password-file",
        &password,
    ];
    let (code, out) = run(&api, &[&create[..], &["--dry-run"]].concat()).await;
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("s3cret"), "{out}");
    let (code, out) = run(&api, &create).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "CreateSandboxTemplate").await[0];
    assert_eq!(
        body["settings"],
        json!({"name": "agent", "class": "SANDBOX_CLASS_CODE", "defaultSize": {"vcpus": 2, "memoryGib": 4},
            "defaultEgressPolicy": {"defaultAction": "EGRESS_ACTION_DENY"}})
    );
    assert_eq!(
        body["image"],
        json!({"image": "r.example/a:1", "credentials": {"username": "deploy", "password": "s3cret"}})
    );

    let build = [
        "sandbox",
        "template",
        "build",
        "agent",
        "--dockerfile",
        &dockerfile,
        "--vcpus",
        "1",
        "--memory-gib",
        "2",
        "--class",
        "computer",
        "--idle-timeout",
        "120",
    ];
    let (code, out) = run(&api, &build).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "BuildSandboxTemplate").await[0];
    assert_eq!(body["dockerfile"], json!({"dockerfile": "FROM debian\n"}));
    assert_eq!(body["settings"]["class"], "SANDBOX_CLASS_COMPUTER");
    assert_eq!(body["settings"]["defaultIdleTimeoutSeconds"], 120);

    let (code, out) = run(
        &api,
        &[
            "sandbox",
            "template",
            "publish",
            ID,
            "--dockerfile",
            &dockerfile,
        ],
    )
    .await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "PublishSandboxTemplateVersion").await[0];
    assert_eq!(body["templateId"], ID);
    assert_eq!(body["dockerfile"], json!({"dockerfile": "FROM debian\n"}));
    assert!(body.get("image").is_none(), "{body}");

    let from_file = [
        "sandbox",
        "template",
        "publish",
        ID,
        "--archive",
        "images/team/app.tar",
    ];
    let (code, out) = run(&api, &from_file).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "PublishSandboxTemplateVersion").await[1];
    assert_eq!(
        body["archive"],
        json!({"bucket": "images", "objectKey": "team/app.tar"})
    );
    assert!(body.get("image").is_none(), "{body}");

    let (code, out) = run(
        &api,
        &[
            "sandbox",
            "template",
            "create",
            "agent",
            "--archive",
            "images/app.tar",
            "--vcpus",
            "1",
            "--memory-gib",
            "2",
        ],
    )
    .await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "CreateSandboxTemplate").await[1];
    assert_eq!(
        body["archive"],
        json!({"bucket": "images", "objectKey": "app.tar"})
    );
    assert!(body.get("image").is_none(), "{body}");

    let both = [&from_file[..], &["--image", "r.example/a:1"]].concat();
    let (code, out) = run(&api, &both).await;
    assert_ne!(code, 0, "{out}");
}

#[tokio::test]
async fn a_template_version_comes_from_a_repository_or_a_devbox() {
    let (server, api) = server().await;
    for method in ["CreateSandboxTemplate", "PublishSandboxTemplateVersion"] {
        answer(&server, &format!("SandboxService/{method}"), 200, json!({})).await;
    }
    let sandbox = format!(r#"{{"sandboxId":"{ID}"}}"#);
    for words in [
        vec![
            "sandbox",
            "template",
            "publish",
            ID,
            "--repository",
            "https://git.example/a",
            "--ref",
            "v1",
            "--devcontainer-path",
            ".devcontainer/a.json",
            "--repository-secret",
            "GITHUB",
            "--replace-oldest-unused",
        ],
        vec!["sandbox", "template", "publish", ID, "--sandbox", &sandbox],
        vec![
            "sandbox",
            "template",
            "create",
            "agent",
            "--class",
            "computer",
            "--vcpus",
            "2",
            "--memory-gib",
            "4",
            "--repository",
            "https://git.example/a",
        ],
    ] {
        let (code, out) = run(&api, &words).await;
        assert_eq!(code, 0, "{words:?}: {out}");
    }

    let publish = sent(&server, "PublishSandboxTemplateVersion").await;
    assert_eq!(
        publish[0]["repository"],
        json!({"url": "https://git.example/a", "ref": "v1", "devcontainerPath": ".devcontainer/a.json", "secret": "GITHUB"})
    );
    assert_eq!(publish[0]["replaceOldestUnused"], true);
    assert_eq!(publish[1]["sandbox"], json!({"sandboxId": ID}));
    for body in &publish {
        assert!(
            body.get("image").is_none() && body.get("dockerfile").is_none(),
            "{body}"
        );
    }
    let create = &sent(&server, "CreateSandboxTemplate").await[0];
    assert_eq!(
        create["repository"],
        json!({"url": "https://git.example/a"})
    );
    assert!(create.get("image").is_none(), "{create}");
}

#[tokio::test]
async fn sandbox_flags_become_the_apis_request() {
    let (server, api) = server().await;
    for method in [
        "CreateSandbox",
        "ForkSandbox",
        "SetSandboxEgressPolicy",
        "SetSandboxPortAccess",
        "ResumeSandbox",
    ] {
        answer(&server, &format!("SandboxService/{method}"), 200, json!({})).await;
    }
    for words in [
        format!(
            "sandbox create agent-1 --template {ID} --location fsn --vcpus 2 --memory-gib 4 --disk-gib 20 --idle-timeout 60"
        ),
        format!("sandbox fork {ID}"),
        format!(
            "sandbox egress {ID} --default deny --rule allow=api.example.com,443 --rule deny=192.0.2.0/24"
        ),
        format!("sandbox port-access {ID} 8080 public"),
        format!("sandbox resume {ID}"),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 0, "{words}: {out}");
    }
    let create = &sent(&server, "CreateSandbox").await[0];
    assert_eq!(create["templateId"], ID);
    assert_eq!(
        create["size"],
        json!({"vcpus": 2, "memoryGib": 4, "diskGib": 20})
    );
    assert_eq!(create["idleTimeoutSeconds"], 60);
    assert_eq!(sent(&server, "ForkSandbox").await[0]["count"], 1);
    assert_eq!(
        sent(&server, "SetSandboxEgressPolicy").await[0]["policy"],
        json!({"defaultAction": "EGRESS_ACTION_DENY", "rules": [
            {"action": "EGRESS_ACTION_ALLOW", "domain": "api.example.com", "portFrom": 443, "portTo": 443},
            {"action": "EGRESS_ACTION_DENY", "cidr": "192.0.2.0/24"},
        ]})
    );
    assert_eq!(
        sent(&server, "SetSandboxPortAccess").await[0],
        json!({"sandboxId": ID, "port": 8080, "access": "PORT_ACCESS_PUBLIC"})
    );
    assert_eq!(
        sent(&server, "ResumeSandbox").await[0],
        json!({"sandboxId": ID})
    );
}

#[tokio::test]
async fn file_systems_are_typed_once_each() {
    let (server, api) = server().await;
    for method in [
        "CreateSandbox",
        "ForkSandbox",
        "SetSandboxFileSystems",
        "CreateSandboxTemplate",
    ] {
        answer(&server, &format!("SandboxService/{method}"), 200, json!({})).await;
    }
    for words in [
        format!(
            "sandbox create agent-1 --template {ID} --file-system a:/data --file-system b:/ref:ro"
        ),
        format!("sandbox fork {ID} --read-only-file-system a --read-only-file-system b"),
        format!("sandbox file-systems {ID} --file-system a:/data:ro"),
        format!("sandbox file-systems {ID} --detach-all"),
        "sandbox template create agent --image r.example/a:1 --vcpus 1 --memory-gib 1 --file-system a:/data"
            .to_string(),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 0, "{words}: {out}");
    }
    let rw = "SANDBOX_FILE_SYSTEM_ACCESS_READ_WRITE";
    let ro = "SANDBOX_FILE_SYSTEM_ACCESS_READ_ONLY";
    assert_eq!(
        sent(&server, "CreateSandbox").await[0]["fileSystems"],
        json!([
            {"fileSystemId": "a", "path": "/data", "access": rw},
            {"fileSystemId": "b", "path": "/ref", "access": ro},
        ])
    );
    assert_eq!(
        sent(&server, "ForkSandbox").await[0]["readOnlyFileSystemIds"],
        json!(["a", "b"])
    );
    let set = sent(&server, "SetSandboxFileSystems").await;
    assert_eq!(
        set[0]["fileSystems"],
        json!([{"fileSystemId": "a", "path": "/data", "access": ro}])
    );
    assert_eq!(set[1], json!({"sandboxId": ID, "fileSystems": []}));
    assert_eq!(
        sent(&server, "CreateSandboxTemplate").await[0]["settings"]["fileSystems"],
        json!([{"fileSystemId": "a", "path": "/data", "access": rw}])
    );

    // Nothing named is not "detach everything".
    let (code, _) = run(&api, &["sandbox", "file-systems", ID]).await;
    assert_eq!(code, 2);
    let (code, _) = run(
        &api,
        &[
            "sandbox",
            "create",
            "a",
            "--template",
            ID,
            "--file-system",
            "a:/data",
            "--without-file-systems",
        ],
    )
    .await;
    assert_eq!(code, 2);
    assert_eq!(sent(&server, "SetSandboxFileSystems").await.len(), 2);
}

#[tokio::test]
async fn private_networks_are_typed_once_each() {
    let (server, api) = server().await;
    for method in [
        "CreateSandbox",
        "SetSandboxPrivateNetworks",
        "CreateSandboxTemplate",
    ] {
        answer(&server, &format!("SandboxService/{method}"), 200, json!({})).await;
    }
    for words in [
        format!("sandbox create agent-1 --template {ID} --private-network a --private-network b"),
        format!("sandbox private-networks {ID} --private-network a"),
        format!("sandbox private-networks {ID} --detach-all"),
        "sandbox template create agent --image r.example/a:1 --vcpus 1 --memory-gib 1 --private-network a"
            .to_string(),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 0, "{words}: {out}");
    }
    assert_eq!(
        sent(&server, "CreateSandbox").await[0]["privateNetworkIds"],
        json!(["a", "b"])
    );
    let set = sent(&server, "SetSandboxPrivateNetworks").await;
    assert_eq!(set[0], json!({"sandboxId": ID, "privateNetworkIds": ["a"]}));
    assert_eq!(set[1], json!({"sandboxId": ID, "privateNetworkIds": []}));
    assert_eq!(
        sent(&server, "CreateSandboxTemplate").await[0]["settings"]["privateNetworkIds"],
        json!(["a"])
    );

    // Nothing named is not "detach everything".
    let (code, _) = run(&api, &["sandbox", "private-networks", ID]).await;
    assert_eq!(code, 2);
    let (code, _) = run(
        &api,
        &[
            "sandbox",
            "create",
            "a",
            "--template",
            ID,
            "--private-network",
            "a",
            "--without-private-networks",
        ],
    )
    .await;
    assert_eq!(code, 2);
    assert_eq!(sent(&server, "SetSandboxPrivateNetworks").await.len(), 2);
}

#[tokio::test]
async fn accepted_ports_are_replaced_as_a_whole_and_the_wake_switch_is_a_timeout_setting() {
    let (server, api) = server().await;
    answer(
        &server,
        "SandboxService/SetSandboxPrivateNetworkPorts",
        200,
        json!({}),
    )
    .await;
    answer(&server, "SandboxService/SetSandboxTimeouts", 200, json!({})).await;
    for words in [
        format!("sandbox private-network-ports {ID} net --port 5432 --port 8000"),
        format!("sandbox private-network-ports {ID} net --close-all"),
        format!("sandbox timeouts {ID} --wake-on-private-network-connection false --yes"),
        format!("sandbox timeouts {ID} --wake-on-request false --yes"),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 0, "{words}: {out}");
    }
    let set = sent(&server, "SetSandboxPrivateNetworkPorts").await;
    assert_eq!(
        set[0],
        json!({"sandboxId": ID, "privateNetworkId": "net", "ports": [5432, 8000]})
    );
    assert_eq!(
        set[1],
        json!({"sandboxId": ID, "privateNetworkId": "net", "ports": []})
    );
    let timeouts = sent(&server, "SetSandboxTimeouts").await;
    assert_eq!(timeouts[0]["wakeOnPrivateNetworkConnection"], false);
    assert_eq!(
        timeouts[1],
        json!({"sandboxId": ID, "wakeOnRequest": false})
    );

    // Nothing named is not "close everything".
    let (code, _) = run(&api, &["sandbox", "private-network-ports", ID, "net"]).await;
    assert_eq!(code, 2);
    assert_eq!(
        sent(&server, "SetSandboxPrivateNetworkPorts").await.len(),
        2
    );
}

#[tokio::test]
async fn a_sandbox_create_asks_for_a_tier_only_when_one_is_named() {
    let (server, api) = server().await;
    answer(&server, "SandboxService/CreateSandbox", 200, json!({})).await;
    let create = ["sandbox", "create", "agent-1", "--template", ID];
    for tier in [None, Some("performance"), Some("standard")] {
        let mut args = create.to_vec();
        args.extend(tier.iter().flat_map(|tier| ["--cpu", *tier]));
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 0, "{tier:?}: {out}");
    }
    let sent = sent(&server, "CreateSandbox").await;
    assert_eq!(sent[0].get("cpu"), None);
    assert_eq!(sent[1]["cpu"], json!("SANDBOX_CPU_PERFORMANCE"));
    assert_eq!(sent[2]["cpu"], json!("SANDBOX_CPU_STANDARD"));

    let mut unknown = create.to_vec();
    unknown.extend(["--cpu", "fastest"]);
    assert_eq!(run(&api, &unknown).await.0, 2);
}

#[tokio::test]
async fn a_sandbox_create_without_a_location_sends_none() {
    let (server, api) = server().await;
    answer(&server, "SandboxService/CreateSandbox", 200, json!({})).await;

    let (code, out) = run(&api, &["sandbox", "create", "agent-1", "--template", ID]).await;
    assert_eq!(code, 0, "{out}");

    let create = &sent(&server, "CreateSandbox").await[0];
    assert_eq!(create["templateId"], ID);
    assert!(create.get("location").is_none(), "{create}");
}

#[tokio::test]
async fn a_sandbox_operation_written_wrongly_reaches_no_api() {
    let (server, api) = server().await;
    for words in [
        "sandbox create a --location fsn".to_string(),
        format!("sandbox create a --template {ID} --location fsn --vcpus 2"),
        format!("sandbox create a --template {ID} --location fsn --disk-gib 20"),
        format!("sandbox fork {ID} --count 21"),
        format!("sandbox timeouts {ID} --yes"),
        format!("sandbox timeouts {ID} --idle-timeout 60"),
        format!("sandbox delete {ID}"),
        format!("sandbox egress {ID}"),
        format!("sandbox egress {ID} --default deny --rule allow"),
        format!("sandbox port-access {ID} 70000 public"),
        format!("sandbox metrics {ID} --since soon"),
        format!("sandbox stable-name {ID} my-agent"),
        format!("sandbox stable-name {ID} my-agent --auth api-key --rotate-token"),
        format!("sandbox template publish {ID}"),
        format!("sandbox template publish {ID} --image a --dockerfile b"),
        "sandbox template build a --vcpus 1 --memory-gib 2".to_string(),
        format!("sandbox template publish {ID} --ref main --image a"),
        format!("sandbox template publish {ID} --ref main --dockerfile b"),
        format!("sandbox template publish {ID} --repository https://git.example/a --image a"),
        format!("sandbox template publish {ID} --repository https://git.example/a --dockerfile b"),
        "sandbox template create a --vcpus 1 --memory-gib 2 --repository https://git.example/a --archive b/c"
            .to_string(),
        "sandbox template create a --vcpus 1 --memory-gib 2 --devcontainer-path a.json".to_string(),
    ] {
        let args: Vec<&str> = words.split(' ').collect();
        let (code, out) = run(&api, &args).await;
        assert_eq!(code, 2, "{words}: {out}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_paged_sandbox_list_is_read_to_its_end() {
    let (server, api) = server().await;
    for (token, body) in [
        (
            None,
            json!({"sandboxes": [{"name": "one"}], "nextPageToken": "p2"}),
        ),
        (Some("p2"), json!({"sandboxes": [{"name": "two"}]})),
    ] {
        let mut request = json!({"pageSize": 200});
        if let Some(token) = token {
            request["pageToken"] = json!(token);
        }
        Mock::given(method("POST"))
            .and(path("/zonhoren.phron.v1.SandboxService/ListSandboxes"))
            .and(body_json(request))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    let (code, out) = run(&api, &["sandbox", "list"]).await;
    assert_eq!(code, 0, "{out}");
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        out["data"]["sandboxes"],
        json!([{"name": "one"}, {"name": "two"}])
    );
}

#[tokio::test]
async fn metrics_since_asks_for_that_window() {
    let (server, api) = server().await;
    answer(&server, "SandboxService/GetSandboxMetrics", 200, json!({})).await;
    let (code, out) = run(&api, &["sandbox", "metrics", ID, "--since", "24h"]).await;
    assert_eq!(code, 0, "{out}");
    let body = &sent(&server, "GetSandboxMetrics").await[0];
    let at = |name: &str| humantime::parse_rfc3339(body[name].as_str().unwrap()).unwrap();
    assert_eq!(
        at("end").duration_since(at("start")).unwrap(),
        Duration::from_secs(24 * 3600)
    );
}

#[tokio::test]
async fn a_person_reads_a_build_log_as_it_is() {
    let (server, api) = server().await;
    let log = "step 1/2 : FROM debian\nstep 2/2 : RUN a-rather-long-command --with many --flags --that --would --not --fit --in --a --table --cell\n";
    let body = json!({"state": "SANDBOX_TEMPLATE_VERSION_STATE_PUBLISHED", "log": log});
    answer(
        &server,
        "SandboxService/GetSandboxTemplateBuildLog",
        200,
        body,
    )
    .await;
    let args = ["sandbox", "template", "build-log", ID];
    let (code, shown) = run_as(&api, &args, "human").await;
    assert_eq!(code, 0, "{shown}");
    assert_eq!(shown.trim_end(), log.trim_end());
}

#[tokio::test]
async fn a_sandbox_command_says_what_it_takes() {
    let (_server, api) = server().await;
    let (code, out) = run(&api, &["sandbox", "secret", "create", "--schema"]).await;
    assert_eq!(code, 0, "{out}");
    for typed in ["--value-file", "--header", "--domain"] {
        assert!(out.contains(typed), "{typed}: {out}");
    }
    assert!(!out.contains("\"--value\""), "{out}");
}

#[tokio::test]
async fn ssh_config_writes_one_entry_and_takes_it_away_again() {
    let (server, api) = server().await;
    Mock::given(method("GET"))
        .and(path(format!("/sandboxes/{ID}/ssh/host-key")))
        .respond_with(ResponseTemplate::new(200).set_body_string("ssh-ed25519 AAAAC3Nz\n"))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("config");
    std::fs::write(&file, "Host *\n  User someone\n").unwrap();
    let file_arg = file.to_str().unwrap();

    for _ in 0..2 {
        let (code, out) = run(
            &api,
            &[
                "sandbox",
                "ssh-config",
                ID,
                "--name",
                "box",
                "--file",
                file_arg,
            ],
        )
        .await;
        assert_eq!(code, 0, "{out}");
    }
    let config = std::fs::read_to_string(&file).unwrap();
    assert_eq!(config.matches("Host box\n").count(), 1, "{config}");
    assert!(
        config.contains(&format!("ssh-proxy --sandbox {ID}\n")),
        "{config}"
    );
    assert!(config.contains("  StrictHostKeyChecking yes\n"), "{config}");
    assert!(config.ends_with("Host *\n  User someone\n"), "{config}");
    let known_hosts = directory
        .path()
        .join("phron")
        .join(format!("{ID}.known_hosts"));
    assert_eq!(
        std::fs::read_to_string(&known_hosts).unwrap(),
        format!("{ID} ssh-ed25519 AAAAC3Nz\n")
    );

    let (code, out) = run(
        &api,
        &["sandbox", "ssh-config", ID, "--remove", "--file", file_arg],
    )
    .await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Host *\n  User someone\n"
    );
    assert!(!known_hosts.exists());
}

#[tokio::test]
async fn a_checkout_stores_the_token_before_the_sandbox_and_keeps_the_sandbox_it_cannot_clone_into()
{
    let (server, api) = server().await;
    answer(
        &server,
        "SandboxService/CreateWorkspaceSecret",
        200,
        json!({}),
    )
    .await;
    answer(
        &server,
        "SandboxService/CreateSandbox",
        200,
        json!({"sandbox": {"id": ID, "state": "SANDBOX_STATE_PAUSED"}}),
    )
    .await;
    let (code, out) = run(
        &api,
        &[
            "sandbox",
            "create",
            "box",
            "--template",
            ID,
            "--checkout",
            "https://github.com/o/r",
            "--checkout-token-env",
            "PATH",
        ],
    )
    .await;
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("was created and is kept"), "{out}");
    let calls = calls(&server).await;
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].0.ends_with("CreateWorkspaceSecret"), "{calls:?}");
    assert_eq!(calls[0].1["domains"], json!(["github.com"]));
    assert!(calls[0].1["value"].as_str().unwrap().starts_with("Basic "));
    assert!(calls[1].0.ends_with("CreateSandbox"), "{calls:?}");
    assert!(calls[1].1.get("checkout").is_none(), "{calls:?}");
}

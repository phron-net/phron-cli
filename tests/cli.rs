//! The commands driven end to end against a stand-in API.

use phron::{Api, Config, cli};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, method, path};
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
    let mut line = vec!["phron"];
    line.extend(args);
    line.extend(["--output", "json"]);
    let output = cli(api.clone()).unwrap().run(line).await;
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
    ] {
        let (code, out) = run(&api, args).await;
        assert_eq!(code, 0, "{args:?}: {out}");
    }
}

//! The WebSockets to a Server: how the API is reached (directly or through an HTTP proxy), what the handshake asks for,
//! and what a refusal says.

use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use phron::{Api, Config, cli};
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID: &str = "01930000-0000-7000-8000-000000000001";

/// A stand-in API that signs in.
async fn signing_in() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": "t"})))
        .mount(&server)
        .await;
    server
}

/// A tunnel that says "hello" and closes. Its `http://` address.
async fn greeting() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket
                .send(Message::binary(b"hello".to_vec()))
                .await
                .unwrap();
            let _ = socket.close(None).await;
            while socket.next().await.is_some() {}
        }
    });
    format!("http://{address}")
}

/// The heads of the requests a proxy got.
type Seen = Arc<Mutex<Vec<String>>>;

/// An HTTP proxy that takes CONNECT only: it tunnels, or answers `refusal`. Its `host:port` and what it was asked.
async fn proxy(refusal: Option<&'static str>) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let seen = Seen::default();
    let record = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let record = record.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = client.read_u8().await else {
                        return;
                    };
                    head.push(byte);
                }
                let head = String::from_utf8(head).unwrap();
                let target = head.split_whitespace().nth(1).unwrap().to_string();
                record.lock().unwrap().push(head);
                if let Some(status) = refusal {
                    let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
                    let _ = client.write_all(answer.as_bytes()).await;
                    return;
                }
                let mut upstream = TcpStream::connect(target).await.unwrap();
                client
                    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            });
        }
    });
    (address, seen)
}

/// `phron ssh-proxy` against `endpoint` with `HTTP_PROXY` and `NO_PROXY` as given. The program is run, not the library,
/// so that the variables are read as a person sets them. It signs in at `localhost`, which `no_proxy` must name.
async fn ssh_proxy(endpoint: &str, http_proxy: &str, no_proxy: &str) -> Output {
    let tokens = signing_in().await;
    let token_url = format!("http://localhost:{}/oauth/token", tokens.address().port());
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_phron"));
    for name in [
        "ALL_PROXY",
        "all_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
        "REQUEST_METHOD",
    ] {
        command.env_remove(name);
    }
    let child = command
        .args(["ssh-proxy", "--server", ID])
        .env("PHRON_CLIENT_ID", "id")
        .env("PHRON_CLIENT_SECRET", "secret")
        .env("PHRON_ENDPOINT", endpoint)
        .env("PHRON_TOKEN_URL", token_url)
        .env("HTTP_PROXY", http_proxy)
        .env("NO_PROXY", no_proxy)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
        .await
        .expect("ssh-proxy did not end")
        .unwrap()
}

fn errors(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[tokio::test]
async fn the_api_is_reached_through_an_http_proxy_with_its_credentials_decoded() {
    let endpoint = greeting().await;
    let (address, seen) = proxy(None).await;
    let http_proxy = format!("http://user:p%40ss@{address}");
    let output = ssh_proxy(&endpoint, &http_proxy, "localhost").await;
    assert!(output.status.success(), "{}", errors(&output));
    assert_eq!(output.stdout, b"hello", "{}", errors(&output));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let target = endpoint.strip_prefix("http://").unwrap();
    assert!(
        seen[0].starts_with(&format!("CONNECT {target} HTTP/1.1\r\n")),
        "{seen:?}"
    );
    // user:p@ss
    assert!(
        seen[0].contains("\r\nProxy-Authorization: Basic dXNlcjpwQHNz\r\n"),
        "{seen:?}"
    );
}

#[tokio::test]
async fn the_api_is_reached_directly_when_no_proxy_applies() {
    let endpoint = greeting().await;
    let (address, seen) = proxy(None).await;
    let output = ssh_proxy(
        &endpoint,
        &format!("http://{address}"),
        "localhost,127.0.0.1",
    )
    .await;
    assert!(output.status.success(), "{}", errors(&output));
    assert_eq!(output.stdout, b"hello", "{}", errors(&output));
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_proxy_that_refuses_is_named_with_its_status() {
    let endpoint = greeting().await;
    let (address, _) = proxy(Some("407 Proxy Authentication Required")).await;
    let output = ssh_proxy(&endpoint, &format!("http://{address}"), "localhost").await;
    let told = errors(&output);
    assert_eq!(output.status.code(), Some(1), "{told}");
    assert!(told.contains("the proxy refused to connect"), "{told}");
    assert!(told.contains("407"), "{told}");
    assert!(output.stdout.is_empty());
}

#[tokio::test]
async fn a_proxy_of_another_scheme_is_refused_and_not_gone_around() {
    let endpoint = greeting().await;
    for (http_proxy, named) in [
        ("socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080"),
        ("socks://127.0.0.1:1080", "socks://127.0.0.1:1080"),
        ("ftp://user:secret@127.0.0.1:21", "ftp://127.0.0.1:21"),
    ] {
        let output = ssh_proxy(&endpoint, http_proxy, "localhost").await;
        let told = errors(&output);
        assert_eq!(output.status.code(), Some(1), "{http_proxy}: {told}");
        assert!(told.contains(named), "{http_proxy}: {told}");
        assert!(told.contains("is not supported"), "{http_proxy}: {told}");
        assert!(!told.contains("secret"), "{told}");
        assert!(output.stdout.is_empty(), "{http_proxy}");
    }
}

#[tokio::test]
async fn no_proxy_also_covers_a_proxy_of_another_scheme() {
    let endpoint = greeting().await;
    let output = ssh_proxy(&endpoint, "ftp://127.0.0.1:21", "localhost,127.0.0.1").await;
    assert!(output.status.success(), "{}", errors(&output));
    assert_eq!(output.stdout, b"hello", "{}", errors(&output));
}

/// Runs `args` against a stand-in that refuses the WebSocket at `route` with a 403. What was printed, and the handshake.
async fn refused(route: &str, args: &[&str]) -> (String, wiremock::Request) {
    let server = signing_in().await;
    let found = json!({"server": {"id": ID, "state": "SERVER_STATE_RUNNING"}});
    Mock::given(method("POST"))
        .and(path("/zonhoren.phron.v1.ServerService/GetServer"))
        .respond_with(ResponseTemplate::new(200).set_body_json(found))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let api = Api::new(Config {
        client_id: "id".to_string(),
        client_secret: "secret".to_string(),
        endpoint: server.uri(),
        token_url: format!("{}/oauth/token", server.uri()),
    })
    .unwrap();
    let line = ["phron"]
        .iter()
        .chain(args)
        .chain(&["--output", "json"])
        .map(Into::into)
        .collect();
    let output = phron::run(&cli(api).unwrap(), line).await;
    assert_eq!(output.exit_code, 1, "{}", output.rendered);
    let handshake = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|request| request.url.path() == route)
        .expect("no handshake was sent");
    (output.rendered, handshake)
}

#[tokio::test]
async fn the_handshake_asks_for_the_servers_port_signed_in() {
    let route = format!("/servers/{ID}/tunnel");
    let (_, handshake) = refused(&route, &["ssh-proxy", "--server", ID, "--port", "2222"]).await;
    assert_eq!(handshake.url.query(), Some("port=2222"));
    assert_eq!(handshake.headers["authorization"], "Bearer t");
    assert_eq!(handshake.headers["upgrade"], "websocket");
}

#[tokio::test]
async fn a_refused_handshake_names_the_session() {
    let tunnel = format!("/servers/{ID}/tunnel");
    let screen = format!("/servers/{ID}/vnc");
    for (route, args, session) in [
        (
            &tunnel,
            &["ssh-proxy", "--server", ID][..],
            "a tunnel to a Server",
        ),
        (&screen, &["server", "vnc", ID][..], "the screen"),
    ] {
        let (told, _) = refused(route, args).await;
        assert!(told.contains("permission_denied"), "{told}");
        assert!(
            told.contains(&format!("its Role may not open {session}")),
            "{told}"
        );
    }
}

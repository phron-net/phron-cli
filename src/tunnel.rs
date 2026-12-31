//! The API's WebSockets to a Server (SSH tunnel, serial console, screen): a stream of bytes, through an HTTP proxy when the
//! environment names one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cli_engine::CliCoreError;
use futures_util::{SinkExt as _, StreamExt as _};
use hyper_util::client::proxy::matcher::Matcher;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, client_async_tls};

use crate::client::{Api, USER_AGENT, error};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const PING_EVERY: Duration = Duration::from_secs(25);
const HANDSHAKE: Duration = Duration::from_secs(60);
/// The most one frame carries.
const CHUNK: usize = 16 * 1024;
/// The most a proxy's answer to CONNECT may take.
const PROXY_ANSWER: usize = 8 * 1024;

/// How a session ended without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The API closed it.
    Closed,
    /// The leave key was typed.
    Left,
    /// There was nothing more to send.
    InputEnded,
    /// The connection was cut: the API said nothing about closing it.
    Dropped,
}

/// Opens the WebSocket at `path` of the API, signed in. `what` names it in a refusal.
pub async fn open(api: &Api, path: &str, what: &str) -> cli_engine::Result<Socket> {
    let token = api.token().await?;
    let invalid = || {
        error(
            "configuration",
            format!("the endpoint {} must be an https:// URL", api.endpoint()),
        )
    };
    let endpoint: http::Uri = api.endpoint().parse().map_err(|_| invalid())?;
    let secure = match endpoint.scheme_str() {
        Some("https") => true,
        Some("http") => false,
        _ => return Err(invalid()),
    };
    let authority = endpoint.authority().ok_or_else(invalid)?;
    let scheme = if secure { "wss" } else { "ws" };
    let mut request = format!("{scheme}://{authority}{path}")
        .into_client_request()
        .map_err(|e| error("internal", format!("the request cannot be built: {e}")))?;
    let bearer = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| error("internal", "the access token cannot be sent"))?;
    request.headers_mut().insert("authorization", bearer);
    request
        .headers_mut()
        .insert("user-agent", HeaderValue::from_static(USER_AGENT));

    let handshake = async {
        let stream = connect(&endpoint, secure).await?;
        match client_async_tls(request, stream).await {
            Ok((socket, _)) => Ok(socket),
            Err(WsError::Http(response)) => Err(refusal(
                response.status().as_u16(),
                response.body().as_deref().unwrap_or_default(),
                what,
            )),
            Err(e) => Err(error("unavailable", format!("the API did not answer: {e}"))),
        }
    };
    tokio::time::timeout(HANDSHAKE, handshake)
        .await
        .map_err(|_| error("unavailable", "the API did not answer in time"))?
}

fn refusal(status: u16, body: &[u8], what: &str) -> CliCoreError {
    match status {
        401 => error(
            "unauthenticated",
            "the API refused the sign-in (401); check the client ID and secret",
        ),
        403 => error(
            "permission_denied",
            format!(
                "the API refused this API client (403); its Role may not open {what}, or the token carries no Organization"
            ),
        ),
        429 => error(
            "resource_exhausted",
            "too many sessions are open (429); close one and try again",
        ),
        404 => error("not_found", "the API has no such address (404)"),
        _ => {
            let text: String = String::from_utf8_lossy(body).chars().take(200).collect();
            error(
                "unavailable",
                format!("the API refused {what} ({status}): {text}"),
            )
        }
    }
}

/// A TCP connection to the endpoint, direct or through `HTTPS_PROXY` / `HTTP_PROXY` unless `NO_PROXY` names the host.
async fn connect(endpoint: &http::Uri, secure: bool) -> cli_engine::Result<TcpStream> {
    let host = endpoint.host().unwrap_or_default();
    let port = endpoint.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let unreachable =
        |e: std::io::Error| error("unavailable", format!("could not reach the API: {e}"));
    if let Some(proxy) = unread_proxy(endpoint, secure) {
        return Err(unsupported(&proxy));
    }
    let Some(proxy) = Matcher::from_env().intercept(endpoint) else {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        return TcpStream::connect((bare, port)).await.map_err(unreachable);
    };

    let uri = proxy.uri();
    if uri.scheme_str() != Some("http") {
        return Err(unsupported(&uri.to_string()));
    }
    let proxy_host = uri
        .host()
        .unwrap_or_default()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let mut stream = TcpStream::connect((proxy_host, uri.port_u16().unwrap_or(80)))
        .await
        .map_err(|e| {
            error(
                "unavailable",
                format!("could not reach the proxy {uri}: {e}"),
            )
        })?;
    let target = format!("{host}:{port}");
    let mut request =
        format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nUser-Agent: {USER_AGENT}\r\n");
    if let Some(Ok(credentials)) = proxy.basic_auth().map(|value| value.to_str()) {
        request.push_str(&format!("Proxy-Authorization: {credentials}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(unreachable)?;

    // One byte at a time, so that nothing past the proxy's answer is read.
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() >= PROXY_ANSWER || stream.read(&mut byte).await.map_err(unreachable)? == 0 {
            return Err(error("unavailable", "the proxy did not answer"));
        }
        answer.push(byte[0]);
    }
    let status = String::from_utf8_lossy(&answer)
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_string();
    if status != "200" {
        return Err(error(
            "unavailable",
            format!("the proxy refused to connect to {target} ({status})"),
        ));
    }
    Ok(stream)
}

/// The proxy set for `endpoint` that hyper-util cannot read (`socks://`, `ftp://`), without its credentials. It would be
/// dropped and the API dialed directly, around the proxy the person asked for.
fn unread_proxy(endpoint: &http::Uri, secure: bool) -> Option<String> {
    let names = if secure {
        ["HTTPS_PROXY", "https_proxy"]
    } else {
        ["HTTP_PROXY", "http_proxy"]
    };
    // As hyper-util reads them: the first that is set, and `NO_PROXY` the same way.
    let first = |names: [&str; 2]| names.iter().find_map(|name| std::env::var(name).ok());
    let value = first(names).filter(|value| !value.is_empty())?;
    let applies = |proxy: &str, excluded: String| {
        let matcher = Matcher::builder().all(proxy).no(excluded).build_lossy();
        matcher.intercept(endpoint).is_some()
    };
    let excluded = first(["NO_PROXY", "no_proxy"]).unwrap_or_default();
    // A proxy that can be read stands in to ask whether `NO_PROXY` names the host.
    if applies(&value, String::new()) || !applies("http://proxy.invalid", excluded) {
        return None;
    }
    let (scheme, rest) = match value.split_once("://") {
        Some((scheme, rest)) => (format!("{scheme}://"), rest),
        None => (String::new(), value.as_str()),
    };
    let address = rest.rsplit('@').next().unwrap_or_default();
    Some(format!("{scheme}{address}"))
}

fn unsupported(proxy: &str) -> CliCoreError {
    let variables = "HTTPS_PROXY or HTTP_PROXY";
    error(
        "configuration",
        format!("the proxy {proxy} is not supported; use an http:// proxy URL in {variables}"),
    )
}

fn closed(frame: Option<&CloseFrame>) -> cli_engine::Result<End> {
    let Some(frame) = frame else {
        return Ok(End::Closed);
    };
    match u16::from(frame.code) {
        1000 | 1005 => Ok(End::Closed),
        code => Err(error(
            "session_closed",
            format!("{} (code {code})", frame.reason),
        )),
    }
}

/// Carries `input` to the socket and the socket to `output` until either side ends.
///
/// `leave` is a byte of `input` that ends the session instead of being sent. When `input` ends, the API has `linger` to
/// close the session itself.
pub async fn relay<I, O>(
    socket: Socket,
    mut input: I,
    mut output: O,
    leave: Option<u8>,
    linger: Duration,
) -> cli_engine::Result<End>
where
    I: AsyncRead + Unpin,
    O: AsyncWrite + Unpin,
{
    let (mut sink, mut stream) = socket.split();
    // A cut after everything was sent is the end of a finished session.
    let input_ended = AtomicBool::new(false);

    let send = async {
        let mut ping = tokio::time::interval(PING_EVERY);
        // The first tick is at once.
        ping.tick().await;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            tokio::select! {
                read = input.read(&mut buffer) => match read {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut chunk = &buffer[..n];
                        let left = leave.and_then(|key| chunk.iter().position(|b| *b == key));
                        if let Some(at) = left {
                            chunk = &chunk[..at];
                        }
                        if !chunk.is_empty() && sink.send(Message::binary(chunk.to_vec())).await.is_err() {
                            break;
                        }
                        if left.is_some() {
                            let _ = sink.close().await;
                            return End::Left;
                        }
                    }
                },
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Default::default())).await.is_err() {
                        break;
                    }
                }
            }
        }
        input_ended.store(true, Ordering::Relaxed);
        tokio::time::sleep(linger).await;
        let _ = sink.close().await;
        End::InputEnded
    };

    let receive = async {
        while let Some(message) = stream.next().await {
            let bytes: &[u8] = match &message {
                Ok(Message::Binary(bytes)) => bytes,
                Ok(Message::Text(text)) => text.as_bytes(),
                Ok(Message::Close(frame)) => return closed(frame.as_ref()),
                Ok(_) => continue,
                Err(WsError::ConnectionClosed) => break,
                Err(WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake)) => {
                    let finished = input_ended.load(Ordering::Relaxed);
                    return Ok(if finished {
                        End::InputEnded
                    } else {
                        End::Dropped
                    });
                }
                Err(e) => return Err(error("unavailable", format!("the session broke: {e}"))),
            };
            output.write_all(bytes).await?;
            output.flush().await?;
        }
        Ok(End::Closed)
    };

    tokio::select! {
        end = receive => end,
        end = send => Ok(end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Config;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A stand-in tunnel: it echoes the first message, then closes with `code`.
    async fn tunnel(code: u16, reason: &'static str) -> (MockServer, Api) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            if let Some(Ok(message)) = socket.next().await {
                socket.send(message).await.unwrap();
            }
            let frame = CloseFrame {
                code: CloseCode::from(code),
                reason: reason.into(),
            };
            let _ = socket.close(Some(frame)).await;
            while socket.next().await.is_some() {}
        });
        let tokens = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"access_token": "t"})),
            )
            .mount(&tokens)
            .await;
        let api = Api::new(Config {
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            endpoint: format!("http://{address}"),
            token_url: format!("{}/oauth/token", tokens.uri()),
        })
        .unwrap();
        (tokens, api)
    }

    async fn carry(api: &Api) -> (cli_engine::Result<End>, Vec<u8>) {
        let socket = open(api, "/servers/x/tunnel?port=22", "a tunnel")
            .await
            .unwrap();
        let mut output = Vec::new();
        let input: &[u8] = b"SSH-2.0-test";
        let end = relay(socket, input, &mut output, None, Duration::from_secs(5)).await;
        (end, output)
    }

    #[tokio::test]
    async fn bytes_go_both_ways_and_a_normal_close_is_no_error() {
        let (_tokens, api) = tunnel(1000, "").await;
        let (end, output) = carry(&api).await;
        assert_eq!(end.unwrap(), End::Closed);
        assert_eq!(output, b"SSH-2.0-test");
    }

    /// The TLS setup is built only for an https endpoint, so it is run here.
    #[tokio::test]
    async fn an_https_endpoint_is_dialed_with_tls() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        });
        let (tokens, _) = tunnel(1000, "").await;
        let api = Api::new(Config {
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            endpoint: format!("https://{address}"),
            token_url: format!("{}/oauth/token", tokens.uri()),
        })
        .unwrap();
        let Err(failed) = open(&api, "/servers/x/console", "the serial console").await else {
            panic!("a plain answer to a TLS handshake was taken");
        };
        assert!(failed.to_string().contains("did not answer"), "{failed}");
    }

    #[tokio::test]
    async fn a_cut_connection_is_told_apart_from_a_close() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            // Dropped with no close frame.
            drop(tokio_tungstenite::accept_async(stream).await.unwrap());
        });
        let (tokens, _) = tunnel(1000, "").await;
        let api = Api::new(Config {
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            endpoint: format!("http://{address}"),
            token_url: format!("{}/oauth/token", tokens.uri()),
        })
        .unwrap();
        let socket = open(&api, "/sandboxes/x/ssh", "SSH").await.unwrap();
        // Input that has not ended: its other end is held.
        let (_held, input) = tokio::io::duplex(64);
        let end = relay(socket, input, &mut Vec::new(), None, Duration::ZERO).await;
        assert_eq!(end.unwrap(), End::Dropped);
    }

    #[tokio::test]
    async fn a_refusal_in_the_close_frame_is_told() {
        let (_tokens, api) = tunnel(4001, "the Server is locked").await;
        let (end, _) = carry(&api).await;
        let message = end.unwrap_err().to_string();
        assert!(message.contains("the Server is locked"), "{message}");
        assert!(message.contains("4001"), "{message}");
    }
}

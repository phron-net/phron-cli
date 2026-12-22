//! A Sandbox's own services, at its own address: E2B's envd protocol, which is the Connect services `process.Process` and
//! `filesystem.Filesystem` (the protos of `spec/envd` in e2b-dev/E2B at `75a7d664`) and the `/files` route for bytes.
//! Every request carries the Sandbox's access token, which the API gives only to a caller whose Role may act on the Sandbox.
//!
//! The messages are Connect JSON, so a field at its zero value is left out, a 64-bit number is a string and bytes are
//! base64.

use std::time::Duration;

use cli_engine::CliCoreError;
use serde_json::{Value, json};

use crate::client::{Api, error};

/// The most a unary call may take. Streams and file transfers have no deadline.
const CALL: Duration = Duration::from_secs(120);
/// The flags of a frame of a Connect stream.
const COMPRESSED: u8 = 0b01;
const END_OF_STREAM: u8 = 0b10;
/// A frame's flags and the length of its message.
const HEADER: usize = 5;

/// The services of one Sandbox.
#[derive(Debug)]
pub struct Envd {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Envd {
    /// Reads the Sandbox's access token. A caller the API gives none is refused here, before the Sandbox is called.
    pub async fn open(api: &Api, sandbox_id: &str) -> cli_engine::Result<Self> {
        let ports = api
            .call(
                "SandboxService/ListSandboxPorts",
                &json!({ "sandboxId": sandbox_id }),
            )
            .await?;
        let token = ports["accessToken"].as_str().unwrap_or_default();
        if token.is_empty() {
            return Err(error(
                "permission_denied",
                "your role may not act on this Sandbox, so it cannot run commands or read files in it",
            ));
        }
        Ok(Self {
            http: api.sandbox_http().clone(),
            base: api.sandbox_services(sandbox_id),
            token: token.to_string(),
        })
    }

    fn post(&self, rpc: &str, content_type: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/{rpc}", self.base))
            .header("x-access-token", &self.token)
            .header("connect-protocol-version", "1")
            .header("content-type", content_type)
    }

    /// A unary call of `package.Service/Method`.
    pub async fn call(&self, rpc: &str, request: &Value) -> cli_engine::Result<Value> {
        let response = self
            .post(rpc, "application/json")
            .timeout(CALL)
            .body(request.to_string())
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(broke_off)?;
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            Ok(body)
        } else {
            Err(refusal(&body, status))
        }
    }

    /// A call whose answer is a stream of messages.
    pub async fn stream(&self, rpc: &str, request: &Value) -> cli_engine::Result<Messages> {
        let response = self
            .post(rpc, "application/connect+json")
            .body(frame(0, request.to_string().as_bytes())?)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if !status.is_success() {
            let bytes = response.bytes().await.map_err(broke_off)?;
            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            return Err(refusal(&body, status));
        }
        Ok(Messages {
            response,
            buffer: Vec::new(),
        })
    }

    fn files(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> cli_engine::Result<reqwest::RequestBuilder> {
        let url =
            reqwest::Url::parse_with_params(&format!("{}/files", self.base), [("path", path)])
                .map_err(|e| error("internal", format!("the request cannot be built: {e}")))?;
        Ok(self
            .http
            .request(method, url)
            .header("x-access-token", &self.token))
    }

    /// The file at `path`; its bytes are read from the response.
    pub async fn download(&self, path: &str) -> cli_engine::Result<reqwest::Response> {
        answered(self.files(reqwest::Method::GET, path)?.send().await).await
    }

    /// Writes `body` to `path`, replacing what was there.
    pub async fn upload(&self, path: &str, body: reqwest::Body) -> cli_engine::Result<()> {
        let request = self
            .files(reqwest::Method::POST, path)?
            .header("content-type", "application/octet-stream")
            .body(body);
        let response = answered(request.send().await).await?;
        response.bytes().await.map_err(broke_off)?;
        Ok(())
    }
}

/// An answer of the `/files` route that is not 2xx is an error carrying the Sandbox's own sentence.
async fn answered(
    sent: Result<reqwest::Response, reqwest::Error>,
) -> cli_engine::Result<reqwest::Response> {
    let response = sent.map_err(unreachable)?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let code = match status.as_u16() {
        401 | 403 => "permission_denied",
        404 => "not_found",
        _ => "unavailable",
    };
    let text = response.text().await.unwrap_or_default();
    let sentence: String = text.trim().chars().take(4096).collect();
    Err(error(
        code,
        format!("the Sandbox answered {status}: {sentence}"),
    ))
}

fn unreachable(e: reqwest::Error) -> CliCoreError {
    error("unavailable", format!("the Sandbox did not answer: {e}"))
}

fn broke_off(e: reqwest::Error) -> CliCoreError {
    error(
        "unavailable",
        format!("the Sandbox's answer broke off: {e}"),
    )
}

/// A Connect error, under its own code.
fn refusal(body: &Value, status: reqwest::StatusCode) -> CliCoreError {
    let code = body["code"].as_str().unwrap_or("unknown");
    let message = body["message"]
        .as_str()
        .map_or_else(|| format!("the Sandbox answered {status}"), str::to_string);
    error(code, message)
}

/// One message of a Connect stream: a flags byte, the length in four bytes, and the message.
fn frame(flags: u8, message: &[u8]) -> cli_engine::Result<Vec<u8>> {
    let length = u32::try_from(message.len())
        .map_err(|_| error("invalid_argument", "the request is too long"))?;
    let mut frame = Vec::with_capacity(HEADER + message.len());
    frame.push(flags);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(message);
    Ok(frame)
}

/// Takes the first whole frame off `buffer`, as its flags and message.
fn take_frame(buffer: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    let length: [u8; 4] = buffer.get(1..HEADER)?.try_into().ok()?;
    let end = HEADER.checked_add(usize::try_from(u32::from_be_bytes(length)).ok()?)?;
    let message = buffer.get(HEADER..end)?.to_vec();
    let flags = buffer[0];
    buffer.drain(..end);
    Some((flags, message))
}

/// The messages of a stream, as they arrive.
#[derive(Debug)]
pub struct Messages {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl Messages {
    /// The next message; `None` when the stream ended well. A stream that ends with an error, or without saying it ended,
    /// is an error.
    pub async fn next(&mut self) -> cli_engine::Result<Option<Value>> {
        loop {
            if let Some((flags, message)) = take_frame(&mut self.buffer) {
                if flags & COMPRESSED != 0 {
                    return Err(error("internal", "the Sandbox sent a compressed message"));
                }
                let message: Value = serde_json::from_slice(&message).map_err(|e| {
                    error(
                        "internal",
                        format!("the Sandbox's answer cannot be read: {e}"),
                    )
                })?;
                if flags & END_OF_STREAM == 0 {
                    return Ok(Some(message));
                }
                let Some(failed) = message.get("error") else {
                    return Ok(None);
                };
                return Err(error(
                    failed["code"].as_str().unwrap_or("unknown"),
                    failed["message"]
                        .as_str()
                        .unwrap_or("the Sandbox ended the stream with an error"),
                ));
            }
            match self.response.chunk().await.map_err(broke_off)? {
                Some(chunk) => self.buffer.extend_from_slice(&chunk),
                None => {
                    return Err(error(
                        "unavailable",
                        "the Sandbox's stream was cut before its end",
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_read_only_when_it_is_whole() {
        let mut bytes = frame(0, b"{\"a\":1}").unwrap();
        bytes.extend(frame(END_OF_STREAM, b"{}").unwrap());
        let mut buffer = Vec::new();
        let mut read = Vec::new();
        for byte in bytes {
            buffer.push(byte);
            read.extend(take_frame(&mut buffer));
        }
        assert_eq!(
            read,
            vec![(0, b"{\"a\":1}".to_vec()), (END_OF_STREAM, b"{}".to_vec())]
        );
        assert!(buffer.is_empty());
    }
}

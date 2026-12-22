//! Signing in as an API client, and one Connect JSON request.

use std::sync::Arc;
use std::time::Duration;

use cli_engine::CliCoreError;
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::descriptors::PACKAGE;

const DEFAULT_ENDPOINT: &str = "https://api.phron.net";
const DEFAULT_TOKEN_URL: &str = "https://api.phron.net/oauth/token";

/// An error with a code a script can act on.
pub fn error(code: &str, message: impl Into<String>) -> CliCoreError {
    CliCoreError::SystemMessage {
        message: message.into(),
        system: "phron".to_string(),
        code: code.to_string(),
        request_id: String::new(),
    }
}

/// The API client to sign in as, and where.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub client_id: String,
    pub client_secret: String,
    pub endpoint: String,
    pub token_url: String,
}

impl Config {
    /// `PHRON_CLIENT_ID`, `PHRON_CLIENT_SECRET`, `PHRON_ENDPOINT` and `PHRON_TOKEN_URL`, the names the Terraform provider takes.
    pub fn from_env() -> Self {
        let read = |name: &str| std::env::var(name).unwrap_or_default().trim().to_string();
        let or = |value: String, fallback: &str| {
            if value.is_empty() {
                fallback.to_string()
            } else {
                value
            }
        };
        Self {
            client_id: read("PHRON_CLIENT_ID"),
            client_secret: read("PHRON_CLIENT_SECRET"),
            endpoint: or(read("PHRON_ENDPOINT"), DEFAULT_ENDPOINT),
            token_url: or(read("PHRON_TOKEN_URL"), DEFAULT_TOKEN_URL),
        }
    }
}

/// The API, signed in to at the first call.
#[derive(Debug, Clone)]
pub struct Api {
    config: Arc<Config>,
    http: reqwest::Client,
    token: Arc<OnceCell<String>>,
}

impl Api {
    pub fn new(config: Config) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("phron-cli/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| format!("the HTTP client cannot be set up: {e}"))?;
        Ok(Self {
            config: Arc::new(config),
            http,
            token: Arc::new(OnceCell::new()),
        })
    }

    /// The URL of the operation `Service/Method`.
    pub fn url(&self, rpc: &str) -> String {
        format!(
            "{}/{PACKAGE}.{rpc}",
            self.config.endpoint.trim_end_matches('/')
        )
    }

    async fn sign_in(&self) -> Result<String, CliCoreError> {
        if self.config.client_id.is_empty() || self.config.client_secret.is_empty() {
            return Err(error(
                "unauthenticated",
                "set PHRON_CLIENT_ID and PHRON_CLIENT_SECRET to an API client's ID and secret",
            ));
        }
        let encode =
            |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        let response = self
            .http
            .post(&self.config.token_url)
            .basic_auth(
                encode(&self.config.client_id),
                Some(encode(&self.config.client_secret)),
            )
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(|e| error("unavailable", format!("the token request failed: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            return Err(error(
                "unauthenticated",
                format!("the sign-in was refused ({status}); check the client ID and secret"),
            ));
        }
        let body: Value = response.json().await.map_err(|e| {
            error(
                "internal",
                format!("the token response cannot be read: {e}"),
            )
        })?;
        body["access_token"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| error("internal", "the token response held no access token"))
    }

    /// Calls `Service/Method` with `request` and gives the response, or the API's refusal under its own code.
    pub async fn call(&self, rpc: &str, request: &Value) -> Result<Value, CliCoreError> {
        let token = self.token.get_or_try_init(|| self.sign_in()).await?;
        let response = self
            .http
            .post(self.url(rpc))
            .bearer_auth(token)
            .header("connect-protocol-version", "1")
            .json(request)
            .send()
            .await
            .map_err(|e| error("unavailable", format!("the request failed: {e}")))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| error("unavailable", format!("the response broke off: {e}")))?;
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(body);
        }
        let code = body["code"].as_str().unwrap_or("unknown");
        let message = body["message"]
            .as_str()
            .map_or_else(|| format!("the API answered {status}"), str::to_string);
        Err(error(code, message))
    }
}

//! Signing in, as an API client or as the person who ran `phron login`, and one Connect JSON request.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cli_engine::CliCoreError;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::descriptors::PACKAGE;
use crate::login;

pub const USER_AGENT: &str = concat!("phron-cli/", env!("CARGO_PKG_VERSION"));
const DEFAULT_ENDPOINT: &str = "https://api.phron.net";
const DEFAULT_TOKEN_URL: &str = "https://api.phron.net/oauth/token";
/// Where a person's account is made (`phron signup`).
const SIGNUP_ENDPOINT: &str = "https://hub.zonhoren.com";
/// A Sandbox's own services are at this port of its address.
const SANDBOX_DOMAIN: &str = "phronsandbox.com";
const ENVD_PORT: u16 = 49983;

/// A refusal or a failure, with a code a script can act on: exit status 1.
pub fn error(code: &str, message: impl Into<String>) -> CliCoreError {
    coded(1, code, message.into())
}

/// A command written wrongly: exit status 2.
pub fn usage(message: impl Into<String>) -> CliCoreError {
    coded(2, "invalid_argument", message.into())
}

/// Something destructive with nobody to ask and no `--yes`: exit status 2.
pub fn unconfirmed(message: impl Into<String>) -> CliCoreError {
    coded(2, "confirmation_required", message.into())
}

/// The exit status is set here: the framework would otherwise guess it from the words of the message.
fn coded(status: i32, code: &str, message: String) -> CliCoreError {
    CliCoreError::ExitCode {
        code: status,
        source: Box::new(CliCoreError::SystemMessage {
            message,
            system: "phron".to_string(),
            code: code.to_string(),
            request_id: String::new(),
        }),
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

/// What the session commands need of a Server.
#[derive(Debug, Clone)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub state: String,
    pub ssh_address: String,
}

impl Server {
    /// The Server as the API's JSON describes it (a field at its zero value is left out).
    fn from_json(server: &Value) -> Self {
        let text = |name: &str| server[name].as_str().unwrap_or_default().to_string();
        Self {
            id: text("id"),
            name: text("name"),
            state: text("state"),
            ssh_address: text("sshAddress"),
        }
    }

    /// The Server in a message: its name and ID.
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.id.clone()
        } else {
            format!("{} ({})", self.name, self.id)
        }
    }
}

/// The API, signed in to at the first call.
#[derive(Debug, Clone)]
pub struct Api {
    config: Arc<Config>,
    http: reqwest::Client,
    sandbox_http: reqwest::Client,
    sandbox_services: Option<String>,
    token: Arc<OnceCell<String>>,
    login_file: Option<PathBuf>,
}

impl Api {
    pub fn new(config: Config) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| format!("the HTTP client cannot be set up: {e}"))?;
        // A command in a Sandbox and a file transfer may run for long, so there is no deadline over the whole of one. A
        // Sandbox is the customer's machine: nothing it answers sends its access token elsewhere.
        let sandbox_http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("the HTTP client cannot be set up: {e}"))?;
        Ok(Self {
            config: Arc::new(config),
            http,
            sandbox_http,
            sandbox_services: None,
            token: Arc::new(OnceCell::new()),
            login_file: None,
        })
    }

    /// Keeps a person's sign-in in `path`, and signs in with it when no API client is set.
    #[must_use]
    pub fn with_login_file(mut self, path: Option<PathBuf>) -> Self {
        self.login_file = path;
        self
    }

    /// The file of a person's sign-in.
    pub fn login_file(&self) -> Option<&Path> {
        self.login_file.as_deref()
    }

    /// Whether commands sign in as an API client: a client's variable is set, which wins over a person's sign-in.
    pub fn uses_api_client(&self) -> bool {
        !self.config.client_id.is_empty() || !self.config.client_secret.is_empty()
    }

    /// The HTTP client of the API.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The token endpoint.
    pub fn token_url(&self) -> &str {
        &self.config.token_url
    }

    /// Where a person's account is made.
    pub fn signup_endpoint(&self) -> &'static str {
        SIGNUP_ENDPOINT
    }

    /// Reaches every Sandbox's own services at `url` instead of the Sandbox's address: a test's stand-in.
    #[must_use]
    pub fn with_sandbox_services_at(mut self, url: impl Into<String>) -> Self {
        self.sandbox_services = Some(url.into());
        self
    }

    /// The base URL of one Sandbox's own services.
    pub fn sandbox_services(&self, id: &str) -> String {
        self.sandbox_services
            .clone()
            .unwrap_or_else(|| format!("https://{ENVD_PORT}-{id}.{SANDBOX_DOMAIN}"))
    }

    /// The HTTP client for a Sandbox's own services.
    pub fn sandbox_http(&self) -> &reqwest::Client {
        &self.sandbox_http
    }

    /// `GET` of `path` of the API, signed in: for what is not an operation.
    pub async fn get(&self, path: &str) -> Result<reqwest::Response, CliCoreError> {
        let token = self.token().await?;
        self.http
            .get(format!("{}{path}", self.endpoint()))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| error("unavailable", format!("could not reach the API: {e}")))
    }

    /// The API's base URL.
    pub fn endpoint(&self) -> &str {
        self.config.endpoint.trim_end_matches('/')
    }

    /// The URL of the operation `Service/Method`.
    pub fn url(&self, rpc: &str) -> String {
        format!("{}/{PACKAGE}.{rpc}", self.endpoint())
    }

    /// The access token, signing in for it once.
    pub async fn token(&self) -> Result<&str, CliCoreError> {
        self.token
            .get_or_try_init(|| self.sign_in())
            .await
            .map(String::as_str)
    }

    /// A Server by its ID or its name.
    pub async fn find_server(&self, reference: &str) -> Result<Server, CliCoreError> {
        if uuid::Uuid::parse_str(reference).is_ok() {
            let found = self
                .call("ServerService/GetServer", &json!({ "serverId": reference }))
                .await?;
            return Ok(Server::from_json(&found["server"]));
        }
        let list = self.call("ServerService/ListServers", &json!({})).await?;
        let mut named = list["servers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|server| server["name"].as_str() == Some(reference));
        match (named.next(), named.next()) {
            (Some(server), None) => Ok(Server::from_json(server)),
            (None, _) => Err(error(
                "not_found",
                format!("no Server is named {reference}"),
            )),
            _ => Err(error(
                "ambiguous",
                format!("more than one Server is named {reference}; give its ID"),
            )),
        }
    }

    async fn sign_in(&self) -> Result<String, CliCoreError> {
        if !self.uses_api_client() {
            return login::access_token(self).await;
        }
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
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(error(
                "resource_exhausted",
                "too many sign-ins from this address; wait a minute and run the command again",
            ));
        }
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
        let token = self.token().await?;
        self.call_with(token, rpc, request).await
    }

    /// [`Api::call`] with a given access token.
    pub async fn call_with(
        &self,
        token: &str,
        rpc: &str,
        request: &Value,
    ) -> Result<Value, CliCoreError> {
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

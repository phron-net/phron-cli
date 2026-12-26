//! A person's sign-in: the device code flow (RFC 8628) at the API's token endpoints, the approval of it with an invitation
//! link, and the file the tokens are kept in.

use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cli_engine::CliCoreError;
use serde_json::{Value, json};
use url::Url;

use crate::client::{Api, error};

const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// Where the sign-in page approves a device code for the holder of an invitation link, on the sign-in page's own origin.
const ACTIVATE_PATH: &str = "/ui/v2/login/agent/activate";
/// An access token this close to its end is replaced before it is used.
const MARGIN_SECONDS: u64 = 60;

/// Where the sign-in is kept: `phron/login.json` in the user's configuration directory.
pub fn default_path() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        set("APPDATA")
    } else {
        set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("phron").join("login.json"))
}

/// The tokens of one sign-in.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    /// When the access token ends, in seconds since 1970.
    pub expires_at: u64,
}

/// A sign-in as the file holds it. It is used only at the endpoints it was made at.
struct Stored {
    endpoint: String,
    token_url: String,
    tokens: Tokens,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn file_error(path: &Path, e: &std::io::Error) -> CliCoreError {
    error("internal", format!("{}: {e}", path.display()))
}

fn directory(path: &Path) -> Result<&Path, CliCoreError> {
    path.parent()
        .ok_or_else(|| error("internal", "the sign-in file has no directory"))
}

fn create_directory(path: &Path) -> Result<(), CliCoreError> {
    let directory = directory(path)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(directory)
        .map_err(|e| file_error(directory, &e))
}

fn read(path: &Path) -> Result<Option<Stored>, CliCoreError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(file_error(path, &e)),
    };
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let text = |name: &str| value[name].as_str().unwrap_or_default().to_string();
    let stored = Stored {
        endpoint: text("endpoint"),
        token_url: text("tokenUrl"),
        tokens: Tokens {
            access_token: text("accessToken"),
            refresh_token: text("refreshToken"),
            expires_at: value["expiresAt"].as_u64().unwrap_or(0),
        },
    };
    if stored.tokens.access_token.is_empty() {
        return Err(error(
            "unauthenticated",
            format!("{} cannot be read; run `phron login`", path.display()),
        ));
    }
    Ok(Some(stored))
}

/// Writes the sign-in so that only its owner can read it: a temporary file is created with mode 0600 and renamed into place.
fn write(path: &Path, api: &Api, tokens: &Tokens) -> Result<(), CliCoreError> {
    create_directory(path)?;
    let text = json!({
        "endpoint": api.endpoint(),
        "tokenUrl": api.token_url(),
        "accessToken": tokens.access_token,
        "refreshToken": tokens.refresh_token,
        "expiresAt": tokens.expires_at,
    })
    .to_string();
    let mut file =
        tempfile::NamedTempFile::new_in(directory(path)?).map_err(|e| file_error(path, &e))?;
    file.write_all(text.as_bytes())
        .map_err(|e| file_error(path, &e))?;
    file.persist(path).map_err(|e| file_error(path, &e.error))?;
    Ok(())
}

/// One process at a time: a refresh token is replaced at each use, so two commands must not use the same one.
async fn lock(path: &Path) -> Result<File, CliCoreError> {
    create_directory(path)?;
    let path = path.with_extension("lock");
    tokio::task::spawn_blocking(move || {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| file_error(&path, &e))?;
        file.lock().map_err(|e| file_error(&path, &e))?;
        Ok(file)
    })
    .await
    .map_err(|e| error("internal", e.to_string()))?
}

/// Keeps a new sign-in.
pub async fn keep(api: &Api, tokens: &Tokens) -> Result<(), CliCoreError> {
    let path = api.login_file().ok_or_else(no_home)?;
    let _lock = lock(path).await?;
    write(path, api, tokens)
}

/// Removes the sign-in from this computer; false when there was none.
pub async fn forget(api: &Api) -> Result<bool, CliCoreError> {
    let path = api.login_file().ok_or_else(no_home)?;
    let _lock = lock(path).await?;
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(file_error(path, &e)),
    }
}

/// Refuses before anything is used up: a sign-in that cannot be kept would be lost.
pub fn can_keep(api: &Api) -> Result<(), CliCoreError> {
    api.login_file().map(|_| ()).ok_or_else(no_home)
}

fn no_home() -> CliCoreError {
    error(
        "failed_precondition",
        "there is no home directory to keep a sign-in in; set HOME",
    )
}

fn not_signed_in() -> CliCoreError {
    error(
        "unauthenticated",
        "run `phron login`, or set PHRON_CLIENT_ID and PHRON_CLIENT_SECRET to an API client's ID and secret",
    )
}

/// The access token of the kept sign-in, replaced first when it has ended.
pub async fn access_token(api: &Api) -> Result<String, CliCoreError> {
    let Some(path) = api.login_file().filter(|path| path.exists()) else {
        return Err(not_signed_in());
    };
    let _lock = lock(path).await?;
    let Some(stored) = read(path)? else {
        return Err(not_signed_in());
    };
    if stored.endpoint != api.endpoint() || stored.token_url != api.token_url() {
        return Err(error(
            "unauthenticated",
            "the sign-in on this computer is for another API endpoint; run `phron login`",
        ));
    }
    if stored.tokens.expires_at > now() + MARGIN_SECONDS {
        return Ok(stored.tokens.access_token);
    }
    let old = stored.tokens.refresh_token;
    let mut tokens = token_request(
        api,
        &[("grant_type", "refresh_token"), ("refresh_token", &old)],
    )
    .await
    .map_err(|refusal| match refusal.code.as_str() {
        "invalid_grant" => error(
            "unauthenticated",
            "the sign-in has ended; run `phron login`",
        ),
        _ => error(
            "unavailable",
            format!("the sign-in could not be renewed ({refusal}); try again in a minute"),
        ),
    })?;
    if tokens.refresh_token.is_empty() {
        tokens.refresh_token = old;
    }
    write(path, api, &tokens)?;
    Ok(tokens.access_token)
}

/// What the token endpoint refused, or that it could not be asked.
struct Refusal {
    code: String,
    description: String,
}

impl Refusal {
    fn unavailable(description: impl Into<String>) -> Self {
        Self {
            code: "temporarily_unavailable".to_string(),
            description: description.into(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.description.is_empty() {
            f.write_str(&self.code)
        } else {
            f.write_str(&self.description)
        }
    }
}

/// A form posted to an OAuth endpoint, and its JSON answer.
async fn oauth(api: &Api, url: &str, form: &[(&str, &str)]) -> Result<Value, Refusal> {
    let response = api
        .http()
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|e| Refusal::unavailable(format!("the request failed: {e}")))?;
    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Refusal {
            code: "rate_limited".to_string(),
            description: "too many sign-ins from this address".to_string(),
        });
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() && body.is_object() {
        return Ok(body);
    }
    match body["error"].as_str() {
        Some(code) => Err(Refusal {
            code: code.to_string(),
            description: body["error_description"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        }),
        None => Err(Refusal::unavailable(format!("the API answered {status}"))),
    }
}

async fn token_request(api: &Api, form: &[(&str, &str)]) -> Result<Tokens, Refusal> {
    let body = oauth(api, api.token_url(), form).await?;
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_string();
    let access_token = text("access_token");
    if access_token.is_empty() {
        return Err(Refusal::unavailable("the answer held no access token"));
    }
    Ok(Tokens {
        access_token,
        refresh_token: text("refresh_token"),
        expires_at: now() + body["expires_in"].as_u64().unwrap_or(300),
    })
}

/// A sign-in that waits for its approval.
pub struct Device {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    expires_in: u64,
    interval: u64,
}

/// Starts a sign-in.
pub async fn start_device(api: &Api) -> Result<Device, CliCoreError> {
    // Beside the token endpoint.
    let url = Url::parse(api.token_url())
        .and_then(|url| url.join("device_authorization"))
        .map_err(|e| error("invalid_argument", format!("PHRON_TOKEN_URL: {e}")))?;
    let body = oauth(api, url.as_str(), &[]).await.map_err(|refusal| {
        error(
            "unavailable",
            format!("the sign-in could not be started ({refusal}); try again in a minute"),
        )
    })?;
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_string();
    let verification_uri = text("verification_uri");
    let complete = text("verification_uri_complete");
    let device = Device {
        device_code: text("device_code"),
        user_code: text("user_code"),
        verification_uri_complete: if complete.is_empty() {
            verification_uri.clone()
        } else {
            complete
        },
        verification_uri,
        expires_in: body["expires_in"].as_u64().unwrap_or(300),
        interval: body["interval"].as_u64().unwrap_or(5).max(1),
    };
    if device.device_code.is_empty() || device.user_code.is_empty() {
        return Err(error("internal", "the sign-in answer held no code"));
    }
    Ok(device)
}

/// Asks until the sign-in is approved or refused, or its code ends.
pub async fn wait_for(api: &Api, device: &Device) -> Result<Tokens, CliCoreError> {
    let deadline = Instant::now() + Duration::from_secs(device.expires_in);
    let mut interval = device.interval;
    loop {
        let form = [
            ("grant_type", DEVICE_CODE_GRANT),
            ("device_code", device.device_code.as_str()),
        ];
        match token_request(api, &form).await {
            Ok(tokens) => return Ok(tokens),
            Err(refusal) => match refusal.code.as_str() {
                "authorization_pending" | "temporarily_unavailable" => {}
                "slow_down" | "rate_limited" => interval += 5,
                _ => {
                    return Err(error(
                        "unauthenticated",
                        format!("the sign-in did not succeed: {refusal}"),
                    ));
                }
            },
        }
        if Instant::now() + Duration::from_secs(interval) >= deadline {
            return Err(error(
                "unauthenticated",
                "the sign-in was not approved in time; start again",
            ));
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
    }
}

/// What an invitation link proves.
pub struct Invitation {
    link: Url,
    user_id: String,
    code: String,
}

/// Reads the link of an invitation mail. A link copied out of the mail's HTML may still say `&amp;`.
pub fn invitation(link: &str) -> Result<Invitation, CliCoreError> {
    let not_one = || {
        crate::client::usage(
            "--link: give the whole link of the invitation mail, in quotes (it holds `userId=` and `code=`)",
        )
    };
    let link = Url::parse(&link.trim().replace("&amp;", "&")).map_err(|_| not_one())?;
    let query = |name: &str| {
        link.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
            .filter(|value| !value.is_empty())
    };
    let (Some(user_id), Some(code)) = (query("userId"), query("code")) else {
        return Err(not_one());
    };
    Ok(Invitation {
        link,
        user_id,
        code,
    })
}

/// Signs in as the person an invitation was mailed to: a device code is started, and the invitation's code approves it.
pub async fn activate(api: &Api, invitation: &Invitation) -> Result<Tokens, CliCoreError> {
    let mut retried = false;
    loop {
        let device = start_device(api).await?;
        let sign_in = Url::parse(&device.verification_uri)
            .map_err(|e| error("internal", format!("the sign-in page's address: {e}")))?;
        // The codes go only to the sign-in page the API itself names, never to wherever a link points.
        if invitation.link.origin() != sign_in.origin() {
            return Err(error(
                "invalid_argument",
                format!(
                    "the link is not one of {}: give the link of the invitation mail",
                    sign_in.origin().ascii_serialization()
                ),
            ));
        }
        let url = sign_in
            .join(ACTIVATE_PATH)
            .map_err(|e| error("internal", e.to_string()))?;
        let response = api
            .http()
            .post(url)
            .json(&json!({
                "userId": invitation.user_id,
                "code": invitation.code,
                "userCode": device.user_code,
            }))
            .send()
            .await
            .map_err(|e| error("unavailable", format!("the request failed: {e}")))?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if status.is_success() && body["approved"] == json!(true) {
            return wait_for(api, &device).await;
        }
        match body["error"].as_str().unwrap_or_default() {
            // The invitation is not used up: one more sign-in code.
            "device_request_not_found" if !retried => retried = true,
            "invalid_invitation" => {
                return Err(error(
                    "permission_denied",
                    "the link does not work: it is mistyped, expired or used, or the account already has a way to sign in. Run `phron login` to sign in.",
                ));
            }
            "activation_incomplete" => {
                return Err(error(
                    "aborted",
                    "the link is used up, but the sign-in did not finish. Run `phron login` to sign in.",
                ));
            }
            _ if status == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                return Err(error(
                    "resource_exhausted",
                    "too many tries from this address; wait and run the command again",
                ));
            }
            _ => {
                return Err(error(
                    "unavailable",
                    format!("the sign-in page answered {status}; try again in a minute"),
                ));
            }
        }
    }
}

/// Opens `url` in the person's browser, when there is one to open.
pub fn open_browser(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return false;
        }
        ("xdg-open", &[])
    };
    std::process::Command::new(program)
        .args(args)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

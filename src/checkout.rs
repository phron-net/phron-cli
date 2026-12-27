//! `phron sandbox create --checkout`: a repository cloned into the new Sandbox. A private one needs its token as a Workspace
//! Secret, which Phron adds to requests to the repository's host outside the machine; the token is never sent into it.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use clap::Arg;
use serde_json::{Map, Value, json};

use crate::client::{Api, error, usage};
use crate::envd::Envd;
use crate::sandbox::{process_config, run_process};
use crate::sessions::text;

pub const CREATE: &str = "SandboxService/CreateSandbox";
const GITHUB: &str = "github.com";
/// The name of the Secret the token is stored as.
const SECRET: &str = "GITHUB";
const POLL: Duration = Duration::from_secs(1);
/// A Sandbox that is not running after this long is left to the caller.
const POLLS: u32 = 600;

pub fn args() -> [Arg; 2] {
    [
        Arg::new("checkout")
            .long("checkout")
            .value_name("URL")
            .help("Clone this https:// repository into the Sandbox's home directory once it runs"),
        Arg::new("checkout-token-env")
            .long("checkout-token-env")
            .value_name("VARIABLE")
            .requires("checkout")
            .help("For a private repository on github.com: the variable on this computer that holds its access token. The token is stored as the Workspace Secret GITHUB and never enters the Sandbox"),
    ]
}

/// What `--checkout` was given.
pub struct Checkout {
    url: String,
    token: Option<String>,
}

impl Checkout {
    pub fn read(args: &Map<String, Value>) -> cli_engine::Result<Option<Self>> {
        let url = text(args, "checkout");
        if url.is_empty() {
            return Ok(None);
        }
        let host = https_host(&url)?;
        let variable = text(args, "checkout-token-env");
        let token = if variable.is_empty() {
            None
        } else if host != GITHUB {
            return Err(usage(
                "--checkout-token-env is for github.com; for another host, store its token with `phron sandbox secret create` first",
            ));
        } else {
            let token = std::env::var(&variable).unwrap_or_default();
            if token.trim().is_empty() {
                return Err(usage(format!(
                    "--checkout-token-env: {variable} is not set"
                )));
            }
            Some(token.trim().to_string())
        };
        Ok(Some(Self { url, token }))
    }

    /// Stores the token as a Workspace Secret for github.com. A Secret of that name that is already there is kept.
    pub async fn store_token(
        &self,
        api: &Api,
        workspace: Option<&Value>,
    ) -> cli_engine::Result<()> {
        let Some(token) = &self.token else {
            return Ok(());
        };
        let value = format!(
            "Basic {}",
            STANDARD.encode(format!("x-access-token:{token}"))
        );
        let mut request = json!({
            "name": SECRET,
            "headerName": "Authorization",
            "value": value,
            "domains": [GITHUB],
            "requestId": uuid::Uuid::new_v4().to_string(),
        });
        if let Some(workspace) = workspace {
            request["workspaceId"] = workspace.clone();
        }
        match api
            .call("SandboxService/CreateWorkspaceSecret", &request)
            .await
        {
            Ok(_) => eprintln!(
                "Stored the token as the Workspace Secret {SECRET}: every Sandbox of the Workspace sends it to {GITHUB}."
            ),
            Err(refused) if refused.to_string().to_ascii_lowercase().contains("already") => {
                eprintln!(
                    "The Workspace already has a Secret named {SECRET}, which is used. To store another token, delete it first."
                );
            }
            Err(refused) => return Err(refused),
        }
        Ok(())
    }

    /// Waits until the Sandbox of `created` runs, clones into it, and puts the running Sandbox into `created`.
    pub async fn clone_into(&self, api: &Api, created: &mut Value) -> cli_engine::Result<()> {
        let id = created["sandbox"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let kept = |why: String| {
            error(
                "aborted",
                format!(
                    "the Sandbox {id} was created and is kept, but the repository was not cloned: {why}"
                ),
            )
        };
        for _ in 0..POLLS {
            match created["sandbox"]["state"].as_str() {
                Some("SANDBOX_STATE_RUNNING") => break,
                Some("SANDBOX_STATE_CREATING") => {}
                state => {
                    return Err(kept(format!(
                        "it is {}",
                        state
                            .unwrap_or("SANDBOX_STATE_UNSPECIFIED")
                            .trim_start_matches("SANDBOX_STATE_")
                            .to_ascii_lowercase()
                    )));
                }
            }
            tokio::time::sleep(POLL).await;
            *created = api
                .call("SandboxService/GetSandbox", &json!({ "sandboxId": id }))
                .await
                .map_err(|e| kept(e.to_string()))?;
        }
        if created["sandbox"]["state"] != "SANDBOX_STATE_RUNNING" {
            return Err(kept("it is not running yet".to_string()));
        }
        let argv = ["git", "clone", "--", &self.url].map(str::to_string);
        let process = process_config(&argv, None, &[])?;
        let envd = Envd::open(api, &id)
            .await
            .map_err(|e| kept(e.to_string()))?;
        // git's output goes to standard error, so that standard output stays the answer of the create.
        let status = run_process(
            &envd,
            process,
            &mut std::io::stderr(),
            &mut std::io::stderr(),
        )
        .await
        .map_err(|e| kept(e.to_string()))?;
        if status == 0 {
            Ok(())
        } else {
            Err(kept(format!("git clone exited with status {status}")))
        }
    }
}

/// The host of an `https://` address that carries no user name or token: either would be written into the Sandbox.
fn https_host(url: &str) -> cli_engine::Result<String> {
    let refused =
        || usage("--checkout wants an https:// address without a user name or token in it");
    let parsed = url::Url::parse(url).map_err(|_| refused())?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(refused());
    }
    parsed.host_str().map(str::to_string).ok_or_else(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkout_address_is_https_and_holds_no_credential() {
        assert_eq!(
            https_host("https://github.com/o/r.git").ok().as_deref(),
            Some("github.com")
        );
        for url in [
            "http://github.com/o/r",
            "git@github.com:o/r.git",
            "ssh://git@github.com/o/r",
            "https://token@github.com/o/r",
            "https://x-access-token:t@github.com/o/r",
            "--upload-pack=x",
        ] {
            assert!(https_host(url).is_err(), "{url}");
        }
    }
}

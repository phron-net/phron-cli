//! `signup`, `login`, `logout` and `api-key`: a person's account and the Phron API keys of it. None of these is an
//! operation of the API's description.

use std::io::{BufRead as _, IsTerminal as _, Write as _};

use clap::{Arg, ArgAction};
use cli_engine::{
    CliCoreError, CommandContext, CommandResult, CommandSpec, RuntimeCommandSpec, TableColumn, Tier,
};
use serde_json::{Map, Value, json};

use crate::client::{Api, error, unconfirmed, usage};
use crate::commands::confirm;
use crate::login;
use crate::sessions::text;

/// The Product a person signs up for.
const PRODUCT: &str = "phron";
/// The name of the API key `signup` makes, and of one made without a name.
const KEY_NAME: &str = "phron-cli";
const SIGNUP_SERVICE: &str = "zonhoren.account.v1.OnboardingService";

fn spec(name: &str, short: &str, tier: Tier, columns: &[(&str, &str)]) -> CommandSpec {
    let columns: Vec<TableColumn> = columns
        .iter()
        .map(|(field, header)| {
            TableColumn::new(*field, *header)
                .no_truncate(true)
                .hide_when_empty(true)
        })
        .collect();
    CommandSpec::new(name, short)
        .with_view(columns)
        .with_system("phron")
        .no_auth(true)
        .with_tier(tier)
        .mutates(tier != Tier::Read)
}

fn command<F, Fut>(spec: CommandSpec, api: Api, run: F) -> RuntimeCommandSpec
where
    F: Fn(Api, CommandContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = cli_engine::Result<Value>> + Send + 'static,
{
    RuntimeCommandSpec::new_with_context(spec, move |context: CommandContext| {
        let running = run(api.clone(), context);
        async move { running.await.map(CommandResult::new) }
    })
}

/// `signup`, `login` and `logout`.
pub fn commands(api: &Api) -> Vec<RuntimeCommandSpec> {
    let signup = spec(
        "signup",
        "Create a Phron account for a person, sign in and make an API key",
        Tier::Mutate,
        &[
            ("invitationSentTo", "Invitation sent to"),
            ("invitationValidHours", "Valid for hours"),
            ("signedIn", "Signed in"),
            ("apiKeyId", "API key ID"),
            ("apiKey", "API key (shown once)"),
            ("apiKeyRefused", "No API key"),
            ("next", "Next"),
        ],
    )
    .with_long(
        "Create an account in two steps. `phron signup --email you@example.com` shows the terms, and once they are accepted an \
invitation is mailed to the address. `phron signup --link '<the link in the mail>'` then signs this computer in as that person \
and makes a Phron API key, which is printed once. At a terminal the first step waits for the link. An agent may run both steps \
and read the mail itself, but only the person accepts the terms.",
    )
    .with_arg(
        Arg::new("email")
            .long("email")
            .value_name("ADDRESS")
            .required_unless_present("link")
            .help("The person's address: the invitation goes there"),
    )
    .with_arg(
        Arg::new("accept-terms")
            .long("accept-terms")
            .value_name("VERSION")
            .conflicts_with("link")
            .help("The person has read and accepts the terms of this version"),
    )
    .with_arg(
        Arg::new("link")
            .long("link")
            .value_name("URL")
            .conflicts_with("email")
            .help("The link of the invitation mail"),
    )
    .with_arg(
        Arg::new("request-id")
            .long("request-id")
            .value_name("ID")
            .help("Give the same ID to repeat a registration safely"),
    );

    let login = spec(
        "login",
        "Sign in as a person, in a browser",
        Tier::Mutate,
        &[("signedIn", "Signed in")],
    )
    .with_long(
        "Sign in as a person. A link and a code are printed, and the browser is opened on them when there is one; the command \
waits until the sign-in is approved there. The sign-in is kept in `phron/login.json` in your configuration directory, readable \
by you alone. When PHRON_CLIENT_ID or PHRON_CLIENT_SECRET is set, commands use the API client instead.",
    )
    .with_arg(
        Arg::new("no-browser")
            .long("no-browser")
            .action(ArgAction::SetTrue)
            .help("Only print the link"),
    );

    let logout = spec(
        "logout",
        "Remove the sign-in from this computer",
        Tier::Mutate,
        &[("signedIn", "Signed in")],
    )
    .with_long("Remove the sign-in from this computer. API keys stay: revoke them with `phron api-key revoke`.");

    vec![
        command(signup, api.clone(), run_signup),
        command(login, api.clone(), run_login),
        command(logout, api.clone(), |api, _context| async move {
            login::forget(&api).await?;
            Ok::<_, CliCoreError>(json!({ "signedIn": false }))
        }),
    ]
}

/// `api-key create`, `list` and `revoke`.
pub fn api_key_commands(api: &Api) -> Vec<RuntimeCommandSpec> {
    let workspace = || {
        Arg::new("workspace-id")
            .long("workspace-id")
            .visible_alias("workspace")
            .value_name("ID")
    };
    let create = spec(
        "create",
        "Make a Phron API key",
        Tier::Mutate,
        &[
            ("id", "ID"),
            ("secretKey", "API key (shown once)"),
            ("message", "Note"),
        ],
    )
    .with_arg(Arg::new("name").value_name("NAME").help("The key's name"))
    .with_arg(
        workspace().help("The Workspace the key belongs to, for good; the default one if left out"),
    );

    let list = spec(
        "list",
        "List the Phron API keys",
        Tier::Read,
        &[("apiKeys", "API keys")],
    )
    .with_arg(workspace().help("Only this Workspace's keys"));

    let revoke = spec(
        "revoke",
        "Revoke a Phron API key",
        Tier::Destructive,
        &[("id", "ID"), ("status", "Status")],
    )
    .with_arg(
        Arg::new("key-id")
            .required(true)
            .value_name("KEY_ID")
            .help("The key's ID, as `phron api-key list` shows it"),
    )
    .with_arg(
        Arg::new("yes")
            .long("yes")
            .action(ArgAction::SetTrue)
            .help("Do it without asking"),
    );

    vec![
        command(create, api.clone(), |api, context| async move {
            let name = text(&context.args, "name");
            let name = if name.is_empty() { KEY_NAME } else { &name };
            let mut request = workspace_request(&context.args);
            request.insert("name".to_string(), json!(name));
            api.call("ConsoleService/CreateApiKey", &Value::Object(request))
                .await
        }),
        command(list, api.clone(), |api, context| async move {
            let request = Value::Object(workspace_request(&context.args));
            let mut listed = api.call("ConsoleService/ListApiKeys", &request).await?;
            if let Some(object) = listed.as_object_mut() {
                object.entry("apiKeys").or_insert_with(|| json!([]));
            }
            Ok::<_, CliCoreError>(listed)
        }),
        command(revoke, api.clone(), |api, context| async move {
            if context.args.get("yes").and_then(Value::as_bool) != Some(true) {
                confirm("api-key revoke")?;
            }
            let request = json!({ "keyId": text(&context.args, "key-id") });
            api.call("ConsoleService/RevokeApiKey", &request).await
        }),
    ]
}

fn workspace_request(args: &Map<String, Value>) -> Map<String, Value> {
    let mut request = Map::new();
    let workspace = text(args, "workspace-id");
    if !workspace.is_empty() {
        request.insert("workspaceId".to_string(), json!(workspace));
    }
    request
}

fn warn_of_api_client(api: &Api) {
    if api.uses_api_client() {
        eprintln!(
            "note: PHRON_CLIENT_ID or PHRON_CLIENT_SECRET is set, so other commands use the API client, not this sign-in"
        );
    }
}

async fn run_login(api: Api, context: CommandContext) -> cli_engine::Result<Value> {
    login::can_keep(&api)?;
    let device = login::start_device(&api).await?;
    eprintln!(
        "To sign in, open\n  {}\nand check that the code is {}",
        device.verification_uri_complete, device.user_code
    );
    if context.args.get("no-browser").and_then(Value::as_bool) != Some(true) {
        login::open_browser(&device.verification_uri_complete);
    }
    let tokens = login::wait_for(&api, &device).await?;
    login::keep(&api, &tokens).await?;
    warn_of_api_client(&api);
    Ok(json!({ "signedIn": true }))
}

async fn run_signup(api: Api, context: CommandContext) -> cli_engine::Result<Value> {
    let link = text(&context.args, "link");
    if !link.is_empty() {
        return finish_signup(&api, &link).await;
    }
    let email = text(&context.args, "email").trim().to_string();
    if !email.contains('@') {
        return Err(usage("--email: give the person's mail address"));
    }
    let terms = terms(&api).await?;
    accept(&terms, &text(&context.args, "accept-terms")).await?;
    let mut request_id = text(&context.args, "request-id");
    if request_id.is_empty() {
        request_id = uuid::Uuid::new_v4().to_string();
    }
    let registered = signup_call(
        &api,
        "RegisterIndividualByProgram",
        &json!({
            "email": email,
            "productSlug": PRODUCT,
            "termsVersion": terms.version,
            "idempotencyKey": request_id,
        }),
    )
    .await?;
    let hours = registered["invitationValidHours"].as_u64().unwrap_or(0);
    eprintln!(
        "An invitation is on its way to {email}. If none arrives, the address may already have an account: run `phron login`."
    );
    if at_terminal() {
        let link =
            ask("Paste the link of the invitation mail (or press Enter to finish later): ").await?;
        if !link.is_empty() {
            return finish_signup(&api, &link).await;
        }
    }
    Ok(json!({
        "signedIn": false,
        "invitationSentTo": email,
        "invitationValidHours": hours,
        "next": "phron signup --link '<the link in the mail>'",
    }))
}

/// The second step: sign in with the link, keep the tokens, make a key.
async fn finish_signup(api: &Api, link: &str) -> cli_engine::Result<Value> {
    let invitation = login::invitation(link)?;
    login::can_keep(api)?;
    let tokens = login::activate(api, &invitation).await?;
    login::keep(api, &tokens).await?;
    warn_of_api_client(api);
    // As the person who just signed in, whatever else is set.
    let made = api
        .call_with(
            &tokens.access_token,
            "ConsoleService/CreateApiKey",
            &json!({ "name": KEY_NAME }),
        )
        .await;
    // The sign-in stands either way, so a refused key is told and not an error.
    Ok(match made {
        Ok(key) => json!({
            "signedIn": true,
            "apiKeyId": key["id"],
            "apiKey": key["secretKey"],
        }),
        Err(refusal) => json!({
            "signedIn": true,
            "apiKeyRefused": refusal.to_string(),
            "next": "phron api-key create",
        }),
    })
}

/// The terms a person accepts to sign up.
struct Terms {
    version: String,
    url: String,
}

async fn terms(api: &Api) -> cli_engine::Result<Terms> {
    let plans = signup_call(api, "ListSignupPlans", &json!({ "productSlug": PRODUCT })).await?;
    let product = plans["products"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|product| product["slug"] == json!(PRODUCT))
        .ok_or_else(|| error("unavailable", "signing up is not open right now"))?;
    let field = |name: &str| product[name].as_str().unwrap_or_default().to_string();
    Ok(Terms {
        version: field("termsVersion"),
        url: field("termsUrl"),
    })
}

/// Goes on only when the person has accepted the current terms: by `--accept-terms`, or by saying so at the terminal.
async fn accept(terms: &Terms, accepted: &str) -> cli_engine::Result<()> {
    let Terms { version, url } = terms;
    if version.is_empty() || accepted == version {
        return Ok(());
    }
    if !accepted.is_empty() {
        return Err(usage(format!(
            "--accept-terms {accepted}: the terms are now version {version}, at {url}"
        )));
    }
    if !at_terminal() {
        return Err(unconfirmed(format!(
            "the person must accept the terms at {url}: once they have, run the command again with --accept-terms {version}"
        )));
    }
    let answer = ask(&format!(
        "The terms (version {version}) are at {url}\nDo you accept them? [y/N] "
    ))
    .await?;
    if matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(error("cancelled", "not accepted; nothing was done"))
    }
}

async fn signup_call(api: &Api, method: &str, request: &Value) -> Result<Value, CliCoreError> {
    let url = format!("{}/{SIGNUP_SERVICE}/{method}", api.signup_endpoint());
    let response = api
        .http()
        .post(url)
        .header("connect-protocol-version", "1")
        .json(request)
        .send()
        .await
        .map_err(|e| error("unavailable", format!("the request failed: {e}")))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() && body.is_object() {
        return Ok(body);
    }
    let code = body["code"].as_str().unwrap_or_default();
    Err(match code {
        "resource_exhausted" => error(code, "too many sign-ups for now; try again later"),
        // The API's words for this are a web page's.
        "failed_precondition" => error(
            code,
            "signing up is not open, or the terms have changed: run the command again",
        ),
        "" if status == reqwest::StatusCode::TOO_MANY_REQUESTS => error(
            "resource_exhausted",
            "too many sign-ups from this address; try again later",
        ),
        "" => error("unavailable", format!("the API answered {status}")),
        code => error(
            code,
            body["message"]
                .as_str()
                .map_or_else(|| format!("the API answered {status}"), str::to_string),
        ),
    })
}

fn at_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// One line from the person at the terminal; read on its own thread so that Ctrl+C still ends the command.
async fn ask(question: &str) -> cli_engine::Result<String> {
    let mut stderr = std::io::stderr();
    write!(stderr, "{question}")?;
    stderr.flush()?;
    let line = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).map(|_| line)
    })
    .await
    .map_err(|e| error("internal", e.to_string()))??;
    Ok(line.trim().to_string())
}

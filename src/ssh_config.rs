//! `phron sandbox ssh-config`: an entry of the ssh configuration for a Sandbox, so that ssh, and an editor's remote mode
//! that uses it, reach the Sandbox by a name. The entry holds what `phron sandbox ssh` passes: the connection goes through
//! `phron ssh-proxy`, and only the Sandbox's host key, kept in a file beside the configuration, is trusted.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use clap::{Arg, ArgAction};
use cli_engine::{RuntimeCommandSpec, TableColumn, Tier};
use serde_json::{Value, json};

use crate::client::{Api, error, usage};
use crate::sandbox::{
    DEFAULT_LOGIN, answering, column, host_key, id_arg, pin_options, sandbox_id, spec,
};
use crate::sessions::{own_path, text};

pub fn command(api: Api) -> RuntimeCommandSpec {
    let spec = spec(
        "ssh-config",
        "Write an ssh configuration entry for a Sandbox, for ssh and editors such as VS Code",
        Tier::Mutate,
    )
    .with_long(
        "phron sandbox ssh-config ID [--name NAME] [--user LOGIN] [--file PATH] [--remove]\n\nAdds the entry to ~/.ssh/config, or replaces the one written before for this Sandbox, and keeps the Sandbox's SSH host key beside it in phron/ID.known_hosts. Then `ssh NAME` works, and so does an editor that connects over SSH: VS Code Remote-SSH, Cursor, JetBrains Gateway. The entry runs this copy of phron with your sign-in. Run the command again after the Sandbox is restarted from its template or phron is moved. --remove takes the entry away.\n\nAn open connection counts as use: an editor window left open keeps the Sandbox running, and billed.",
    )
    .with_view(vec![
        column("name", "Name").essential(true),
        column("file", "File"),
        column("removed", "Removed"),
    ])
    .with_arg(id_arg())
    .with_arg(
        Arg::new("name")
            .long("name")
            .value_name("NAME")
            .help("The name to connect to; phron-ID when left out"),
    )
    .with_arg(
        Arg::new("user")
            .long("user")
            .value_name("LOGIN")
            .help("The account in the Sandbox; the Sandbox's default when left out"),
    )
    .with_arg(
        Arg::new("file")
            .long("file")
            .value_name("PATH")
            .help("The ssh configuration file; ~/.ssh/config when left out"),
    )
    .with_arg(
        Arg::new("remove")
            .long("remove")
            .action(ArgAction::SetTrue)
            .help("Remove this Sandbox's entry and host key"),
    );
    answering(spec, move |context| {
        let api = api.clone();
        async move {
            let id = sandbox_id(&context.args)?;
            let file = match text(&context.args, "file") {
                given if !given.is_empty() => std::path::absolute(given)?,
                _ => default_file()?,
            };
            let directory = file.parent().unwrap_or(Path::new("."));
            let known_hosts = directory.join("phron").join(format!("{id}.known_hosts"));
            let written = read(&file)?;
            if context.args.get("remove").and_then(Value::as_bool) == Some(true) {
                replace(&file, &without(&written, &id))?;
                match std::fs::remove_file(&known_hosts) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
                return Ok(json!({ "file": file, "removed": true }));
            }
            let name = match text(&context.args, "name") {
                given if given.is_empty() => format!("phron-{id}"),
                given => word("--name", given)?,
            };
            let user = match text(&context.args, "user") {
                given if given.is_empty() => DEFAULT_LOGIN.to_string(),
                given => word("--user", given)?,
            };
            let others = without(&written, &id);
            if named(&others, &name) {
                return Err(usage(format!(
                    "{} already has a Host {name}; choose another --name",
                    file.display()
                )));
            }
            let key = host_key(&api, &id).await?;
            create_directory(known_hosts.parent().unwrap_or(directory))?;
            replace(&known_hosts, &format!("{id} {key}\n"))?;
            let entry = entry(
                &id,
                &name,
                &user,
                &pin_options(&own_path()?, &id, &known_hosts.to_string_lossy()),
            );
            replace(&file, &with(&others, &entry))?;
            Ok(json!({ "name": name, "file": file }))
        }
    })
}

/// A value that goes into the configuration file as one word of one line.
fn word(flag: &str, value: String) -> cli_engine::Result<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if value.starts_with('-') || !value.chars().all(plain) {
        return Err(usage(format!(
            "{flag} may hold letters, digits, '.', '_' and '-', and does not start with '-'"
        )));
    }
    Ok(value)
}

fn default_file() -> cli_engine::Result<PathBuf> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(home)
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".ssh").join("config"))
        .ok_or_else(|| {
            usage(format!(
                "{home} is not set; name the configuration file with --file"
            ))
        })
}

fn begin(id: &str) -> String {
    format!("# >>> phron sandbox {id}")
}

fn end(id: &str) -> String {
    format!("# <<< phron sandbox {id}")
}

/// The entry of one Sandbox. `options` are ssh's `-o Keyword=value` arguments.
fn entry(id: &str, name: &str, user: &str, options: &[String]) -> String {
    let mut entry = format!(
        "{}\nHost {name}\n  HostName {id}\n  User {user}\n",
        begin(id)
    );
    for (keyword, value) in options.iter().filter_map(|option| option.split_once('=')) {
        entry.push_str(&format!("  {keyword} {value}\n"));
    }
    entry.push_str(&end(id));
    entry.push('\n');
    entry
}

/// `config` without the entry of the Sandbox `id`. A start mark with no end mark is left alone.
fn without(config: &str, id: &str) -> String {
    let (begin, end) = (begin(id), end(id));
    let lines: Vec<&str> = config.split_inclusive('\n').collect();
    let mut kept = String::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        if line.trim_end() == begin
            && let Some(length) = lines[at..].iter().position(|l| l.trim_end() == end)
        {
            at += length + 1;
            continue;
        }
        kept.push_str(line);
        at += 1;
    }
    kept
}

/// The keyword of a configuration line, in lower case.
fn keyword(line: &str) -> String {
    line.trim_start()
        .split(|c: char| c.is_whitespace() || c == '=')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Whether a `Host` line of `config` names `name`.
fn named(config: &str, name: &str) -> bool {
    config
        .lines()
        .filter(|line| keyword(line) == "host")
        .any(|line| line.split_whitespace().skip(1).any(|word| word == name))
}

/// `config` with `entry` before its first `Host` or `Match` section. ssh takes the first value of an option, so the entry
/// wins over a `Host *`, and what the file sets outside any section stays outside it.
fn with(config: &str, entry: &str) -> String {
    let mut at = 0;
    for line in config.split_inclusive('\n') {
        // A mark belongs to the entry that follows it, which stays whole.
        if matches!(keyword(line).as_str(), "host" | "match") || line.starts_with("# >>> phron ") {
            break;
        }
        at += line.len();
    }
    let (before, after) = config.split_at(at);
    let separator = if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{before}{separator}{entry}{after}")
}

fn read(path: &Path) -> cli_engine::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(error("internal", format!("{}: {e}", path.display()))),
    }
}

fn create_directory(path: &Path) -> cli_engine::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    Ok(builder.create(path)?)
}

/// Writes `text` to `path` through a file renamed into place, readable by its owner only. A link, as a kept dotfile often is,
/// stays a link.
fn replace(path: &Path, text: &str) -> cli_engine::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let directory = path.parent().unwrap_or(Path::new("."));
    create_directory(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(text.as_bytes())?;
    file.persist(&path)
        .map_err(|e| error("internal", format!("{}: {}", path.display(), e.error)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0198c1a2-0000-7000-8000-000000000001";
    const OTHER: &str = "0198c1a2-0000-7000-8000-000000000002";

    fn one(id: &str, name: &str) -> String {
        entry(
            id,
            name,
            "phron-default",
            &["-o".to_string(), "HostKeyAlias=a".to_string()],
        )
    }

    #[test]
    fn an_entry_is_one_host_section_with_every_option() {
        assert_eq!(
            one(ID, "box"),
            format!(
                "# >>> phron sandbox {ID}\nHost box\n  HostName {ID}\n  User phron-default\n  HostKeyAlias a\n# <<< phron sandbox {ID}\n"
            )
        );
    }

    #[test]
    fn the_entry_goes_before_the_first_section_and_after_what_is_outside_one() {
        let config = "ServerAliveInterval 30\n\nHost *\n  User me\n";
        assert_eq!(
            with(config, &one(ID, "box")),
            format!(
                "ServerAliveInterval 30\n\n{}Host *\n  User me\n",
                one(ID, "box")
            )
        );
        assert_eq!(with("", &one(ID, "box")), one(ID, "box"));
        assert_eq!(
            with("Compression yes", &one(ID, "box")),
            format!("Compression yes\n{}", one(ID, "box"))
        );
    }

    #[test]
    fn writing_again_replaces_only_this_sandboxes_entry() {
        let config = with(&with("Host a\n", &one(OTHER, "two")), &one(ID, "box"));
        assert_eq!(
            without(&config, ID),
            format!("{}Host a\n", one(OTHER, "two"))
        );
        assert_eq!(without(&without(&config, ID), OTHER), "Host a\n");
        // A mark without its end takes nothing with it.
        let torn = format!("# >>> phron sandbox {ID}\nHost keep\n");
        assert_eq!(without(&torn, ID), torn);
    }

    #[test]
    fn a_name_already_used_and_an_unwritable_value_are_refused() {
        assert!(named("host a box\n", "box"));
        assert!(!named("Host boxes\nHostName box\n", "box"));
        assert!(word("--name", "my-box_1.x".to_string()).is_ok());
        for bad in ["-x", "a b", "a\nHost *", "a*", "\"a\""] {
            assert!(word("--name", bad.to_string()).is_err(), "{bad:?}");
        }
    }
}

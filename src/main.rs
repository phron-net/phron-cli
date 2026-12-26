use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("phron: {e}");
            return ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(async {
        let api = phron::Api::new(phron::Config::from_env())
            .map(|api| api.with_login_file(phron::login_file()));
        match api.and_then(phron::cli) {
            Ok(cli) => {
                let args = phron::arguments(std::env::args_os());
                let output = tokio::select! {
                    output = phron::run(&cli, args) => output,
                    () = signal() => {
                        eprintln!("command interrupted");
                        return ExitCode::from(130);
                    }
                };
                // Writers that lock for one write at a time: the tunnel writes to standard output from another thread.
                let text = output.rendered.as_bytes();
                let written = if output.exit_code == 0 {
                    std::io::stdout().write_all(text)
                } else {
                    std::io::stderr().write_all(text)
                };
                match written {
                    Ok(()) => ExitCode::from(u8::try_from(output.exit_code).unwrap_or(1)),
                    Err(e) => {
                        eprintln!("phron: {e}");
                        ExitCode::FAILURE
                    }
                }
            }
            Err(e) => {
                eprintln!("phron: {e}");
                ExitCode::FAILURE
            }
        }
    });
    // A read of standard input still waiting on its thread must not hold the process open.
    runtime.shutdown_background();
    code
}

/// Ctrl+C, or a request to end.
async fn signal() {
    #[cfg(unix)]
    if let Ok(mut end) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = end.recv() => {}
        }
        return;
    }
    drop(tokio::signal::ctrl_c().await);
}

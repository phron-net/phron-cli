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
        match phron::Api::new(phron::Config::from_env()).and_then(phron::cli) {
            // Writers that lock for one write at a time: `execute()` holds standard output for the whole command, and the
            // tunnel writes to it from another thread.
            Ok(cli) => cli
                .execute_from(
                    phron::arguments(std::env::args_os()),
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
                .await
                .unwrap_or_else(|e| {
                    eprintln!("phron: {e}");
                    ExitCode::FAILURE
                }),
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

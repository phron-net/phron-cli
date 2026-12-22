use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    match phron::Api::new(phron::Config::from_env()).and_then(phron::cli) {
        Ok(cli) => cli.execute().await,
        Err(e) => {
            eprintln!("phron: {e}");
            ExitCode::FAILURE
        }
    }
}

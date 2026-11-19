use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    anything_to_md::cli::main_cli().await
}

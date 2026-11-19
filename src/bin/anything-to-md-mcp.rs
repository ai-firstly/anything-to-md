use anything_to_md::config::ConverterConfig;
use anything_to_md::mcp::run_mcp_stdio;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // MCP uses stdout exclusively for JSON-RPC messages; send all logs to stderr.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let config = ConverterConfig {
        verbose: false,
        ..Default::default()
    };
    run_mcp_stdio(config).await
}

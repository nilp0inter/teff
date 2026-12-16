use std::process::ExitCode;

use rmcp::{ServiceExt, transport::stdio};
use teff_mcp::TeffMcpServer;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("teff-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let server = TeffMcpServer::new();
    let service = server
        .serve(stdio())
        .await
        .map_err(|error| error.to_string())?;
    service.waiting().await.map_err(|error| error.to_string())?;
    Ok(())
}

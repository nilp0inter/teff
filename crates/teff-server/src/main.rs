use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use teff_server::config::{Config, DEFAULT_LISTEN_ADDR};
use teff_server::{AppState, build_router};

#[derive(Parser)]
#[command(
    name = "teff-server",
    version,
    about = "Stateless Teff GitHub editor proxy"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP server (default).
    Serve,
    /// Validate configuration and secret files without creating files.
    CheckConfig,
    /// Print a base64-encoded random 32-byte cookie key without loading config.
    GenerateKey,
    /// Call local /healthz with a 2-second deadline.
    Healthcheck,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command.unwrap_or(Command::Serve) {
        Command::GenerateKey => match Config::generate_key_base64() {
            Ok(key) => {
                println!("{key}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("generate-key failed: {err}");
                ExitCode::FAILURE
            }
        },
        Command::CheckConfig => match Config::from_env() {
            Ok(_) => {
                println!("configuration valid");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("configuration error: {err}");
                ExitCode::FAILURE
            }
        },
        Command::Healthcheck => run_healthcheck().await,
        Command::Serve => run_serve().await,
    }
}

async fn run_healthcheck() -> ExitCode {
    let listen_raw =
        std::env::var("TEFF_LISTEN_ADDR").unwrap_or_else(|_| DEFAULT_LISTEN_ADDR.to_owned());
    let Ok(addr) = listen_raw.parse::<SocketAddr>() else {
        eprintln!("healthcheck failed: TEFF_LISTEN_ADDR is invalid");
        return ExitCode::FAILURE;
    };
    let ip = match addr.ip() {
        IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    let target = SocketAddr::new(ip, addr.port());
    let url = format!("http://{target}/healthz");
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return ExitCode::FAILURE;
    };
    match client.get(url).send().await {
        Ok(resp) if resp.status().is_success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

async fn run_serve() -> ExitCode {
    let config = match Config::from_env() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let addr = config.listen_addr;
    let state = match AppState::new(config) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("startup error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(_) => {
            eprintln!("startup error: failed to bind listen address");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("teff-server listening");
    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
    let mut server = std::pin::pin!(std::future::IntoFuture::into_future(
        axum::serve(listener, build_router(state)).with_graceful_shutdown(async move {
            shutdown_signal().await;
            let _ = tx.send(());
        })
    ));
    let result = tokio::select! {
        res = &mut server => res,
        _ = &mut rx => {
            match tokio::time::timeout(Duration::from_secs(30), &mut server).await {
                Ok(res) => res,
                Err(_) => {
                    eprintln!("shutdown deadline exceeded");
                    return ExitCode::FAILURE;
                }
            }
        }
    };
    if result.is_err() {
        eprintln!("server error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

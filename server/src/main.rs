//! `ktpm-server`: see `README.md` for configuration.

use std::io::IsTerminal;
use std::sync::Arc;

use ktpm_server::app::{AppState, router};
use ktpm_server::arm::{ARM_ENDPOINT, Arm};
use ktpm_server::cache::{Cache, STALE_FOR};
use ktpm_server::config::Config;
use ktpm_server::credential::{self, AzureTokens};
use tracing_subscriber::EnvFilter;
use url::Url;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        // Plain text for container log collectors; colour only on a terminal.
        .with_ansi(std::io::stdout().is_terminal())
        .init();
    if let Err(e) = run().await {
        tracing::error!("{e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let env = |k: &str| std::env::var(k).ok();
    let config = Config::from_lookup(env)?;

    let choice = credential::choose(env);
    tracing::info!("Azure credential: {choice}");
    let tokens = Arc::new(AzureTokens(credential::build(&choice, env)?));

    let arm = Arm::new(
        Url::parse(ARM_ENDPOINT).expect("static URL"),
        config.subscription_id.clone(),
        tokens,
    );
    let cache = Cache::new(arm, &config.regions, config.ttl, STALE_FOR);

    if !config.static_dir.join("index.html").is_file() {
        tracing::warn!(
            "no index.html in {}; build the site with `dx build --platform web --release` or set KTPM_STATIC_DIR",
            config.static_dir.display()
        );
    }
    let app = router(
        Arc::new(AppState {
            cache,
            regions: config.regions.clone(),
        }),
        Some(config.static_dir.clone()),
    );

    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|e| format!("listen on {}: {e}", config.listen))?;
    tracing::info!(
        regions = %config.regions.join(","),
        ttl_secs = config.ttl.as_secs(),
        "serving on http://{}",
        config.listen
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await
        .map_err(|e| format!("server: {e}"))
}

/// Ctrl-C, or SIGTERM from `docker stop` and orchestrators. As a container's PID 1 the
/// server gets no default SIGTERM action, so without this it is killed after the grace period.
async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::warn!("no SIGTERM handler: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
    tracing::info!("shutting down");
}

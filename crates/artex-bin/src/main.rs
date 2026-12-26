use artex_core::{APP_NAME, APP_VERSION, Config};
use artex_db::{PgStore, SqliteTrafficStore};
use artex_evidence::EvidenceStore;
use artex_server::{AppState, build_router};
use artex_traffic::{CaAuthority, EgressBlacklist, MitmProxyServer};
use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use tracing::{info, warn};

#[derive(Debug, Parser)]
#[command(name = "artex-rs", version = APP_VERSION, about = "ARTEX full Rust backend with embedded WebUI")]
struct Cli {
    /// HTTP server bind address (API + SSE + embedded WebUI)
    #[arg(short = 'a', long = "addr", default_value = "0.0.0.0:8787")]
    addr: String,

    /// Traffic recording MITM proxy bind address
    #[arg(short = 'p', long = "proxy", default_value = "127.0.0.1:8788")]
    proxy: String,

    /// Path to config.json
    #[arg(short = 'c', long = "config")]
    config: Option<PathBuf>,

    /// Data directory override (SQLite traffic DB, CA certs, jwt.key, tasks)
    #[arg(short = 'd', long = "data")]
    data: Option<PathBuf>,

    /// Print version and exit (matching Go artex -version)
    #[arg(long = "print-version")]
    print_version: bool,

    /// Allow starting without PostgreSQL (degraded/UI inspection mode)
    #[arg(long = "allow-no-db")]
    allow_no_db: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,artex=debug,tower_http=info".into()),
        )
        .init();

    let cli = Cli::parse();
    if cli.print_version {
        println!("{APP_NAME} {APP_VERSION} (rust)");
        return Ok(());
    }

    let cfg = Config::load(
        cli.config.as_deref(),
        cli.data.as_deref(),
        cli.addr.clone(),
        cli.proxy.clone(),
    )?;
    std::fs::create_dir_all(&cfg.data_dir)?;
    info!(version = APP_VERSION, data_dir = %cfg.data_dir.display(), "starting ARTEX (Rust)");

    let dsn = cfg.postgres_dsn();
    let connect_timeout = if cli.allow_no_db {
        std::time::Duration::from_secs(2)
    } else {
        std::time::Duration::from_secs(15)
    };
    let pg = match PgStore::connect_with_timeout(&dsn, 20, connect_timeout).await {
        Ok(store) => {
            let applied = store.init_schema().await?;
            info!(statements = applied, "PostgreSQL schema initialized (63 tables idempotent)");
            Some(store)
        }
        Err(e) if cli.allow_no_db => {
            warn!(error = %e, "continuing without PostgreSQL (--allow-no-db)");
            None
        }
        Err(e) => return Err(anyhow::anyhow!("failed to connect PostgreSQL: {e}")),
    };

    let traffic = SqliteTrafficStore::open(&cfg.traffic_dir())?;
    let evidence = EvidenceStore::new(cfg.data_dir.join("evidence"))?;
    let ca = CaAuthority::load_or_create(&cfg.traffic_dir().join("ca"))?;

    // Spawn MITM recording proxy
    if !cfg.proxy_addr.trim().is_empty() {
        let proxy_addr: SocketAddr = cfg.proxy_addr.parse()?;
        let proxy_srv = MitmProxyServer::new(ca.clone(), traffic.clone(), EgressBlacklist::default());
        tokio::spawn(async move {
            if let Err(e) = proxy_srv.serve(proxy_addr).await {
                warn!(error = %e, "MITM proxy exited");
            }
        });
    }

    let state = AppState::new(cfg.clone(), pg, traffic, evidence, Some(ca));
    let shutdown_engine = state.engine.clone();
    let router = build_router(state);

    let bind_addr: SocketAddr = cfg.addr.parse()?;
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    info!(%bind_addr, "ARTEX HTTP server listening");

    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = tokio::signal::ctrl_c().await;
        info!("shutdown signal received; stopping active task engines");
        shutdown_engine.stop_all();
    })
    .await?;

    Ok(())
}

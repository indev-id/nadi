//! nadi — lightweight, blazingly fast uptime monitoring and status pages.

mod alive;
mod api;
mod app;
mod assets;
mod auth;
mod brand;
mod db;
mod demo;
mod elsewhere;
mod engine;
mod error;
mod lang;
mod limits;
mod markdown;
mod mcp;
mod models;
mod notify;
mod public;
mod transfer;
mod updates;
mod util;

use anyhow::Context;
use app::*;
use axum::extract::Request;
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use tower_http::compression::CompressionLayer;

#[derive(Parser)]
#[command(name = "nadi", version, about = "Lightweight, blazingly fast uptime monitoring & status pages")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    #[command(flatten)]
    serve: ServeArgs,
}

#[derive(clap::Args, Clone)]
struct ServeArgs {
    /// Admin listener: dashboard, /api and /mcp. Bind it to a private address in production.
    #[arg(long, global = true, env = "NADI_LISTEN", default_value = "0.0.0.0:3001", alias = "admin-listen")]
    listen: String,
    /// Public listener: status pages, public JSON, subscriptions, share links, badges and push.
    /// If omitted, the admin listener serves the public routes too.
    #[arg(long, global = true, env = "NADI_PUBLIC_LISTEN")]
    public_listen: Option<String>,
    /// Where nadi keeps its SQLite database.
    #[arg(long, global = true, env = "NADI_DATA", default_value = "./data")]
    data: PathBuf,
    /// URL the dashboard is reached at (used in alert links). Can also be set in Settings.
    #[arg(long, global = true, env = "NADI_BASE_URL")]
    base_url: Option<String>,
    /// URL the public status pages are reached at. Can also be set in Settings.
    #[arg(long, global = true, env = "NADI_PUBLIC_URL")]
    public_url: Option<String>,
    /// Serve UI files from this folder instead of the embedded copy (for UI development).
    #[arg(long, global = true, env = "NADI_DEV_ASSETS", hide = true)]
    dev_assets: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server (default).
    Serve,
    /// Set a new password for a user. Prints a generated one if --password is omitted.
    ResetPassword {
        email: String,
        #[arg(long)]
        password: Option<String>,
    },
    /// For development: run with sample data. Checks and notifications are simulated, nothing leaves this machine.
    #[command(hide = true)]
    Demo,
    /// Exit 0 if the local admin listener answers /healthz (for container health checks).
    Healthcheck,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if let Some(Cmd::Healthcheck) = cli.cmd {
        return healthcheck(&cli.serve.listen);
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("NADI_LOG").unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("nadi=info,warn")),
        )
        .with_target(false)
        .compact()
        .init();

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(num_threads()).enable_all().build()?;
    match cli.cmd {
        Some(Cmd::ResetPassword { email, password }) => rt.block_on(reset_password(cli.serve, email, password)),
        Some(Cmd::Demo) => rt.block_on(async {
            let mut args = cli.serve;
            args.data = demo::prepare(&args.data)?;
            demo::banner(&args.listen, args.public_listen.as_deref());
            serve(args).await
        }),
        _ => rt.block_on(serve(cli.serve)),
    }
}

fn healthcheck(listen: &str) -> anyhow::Result<()> {
    use std::io::{Read, Write};
    let addr = std::net::ToSocketAddrs::to_socket_addrs(&util::reachable(listen, "127.0.0.1"))?.next().context("no address to check")?;
    let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut buf = [0u8; 16];
    let n = s.read(&mut buf)?;
    if buf[..n].starts_with(b"HTTP/1.1 200") || buf[..n].starts_with(b"HTTP/1.0 200") {
        Ok(())
    } else {
        anyhow::bail!("unhealthy")
    }
}

/// nadi is I/O bound; a couple of workers handle thousands of monitors.
fn num_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get().clamp(2, 4)).unwrap_or(2)
}

async fn reset_password(args: ServeArgs, email: String, password: Option<String>) -> anyhow::Result<()> {
    let file = args.data.join("nadi.db");
    if !file.exists() {
        anyhow::bail!("there is no nadi database in {}. Use --data to point to the right folder", args.data.display());
    }
    let db = db::Db::open(&file)?;
    let pw = password.unwrap_or_else(|| util::random_token(9));
    auth::validate_password(&pw).map_err(|e| anyhow::anyhow!("{}", e.message()))?;
    let hash = auth::hash_password(&pw).map_err(|e| anyhow::anyhow!("{e}"))?;
    let conn = db.0.get()?;
    let n = conn.execute("UPDATE users SET password_hash=? WHERE email=?", (&hash, email.trim().to_lowercase()))?;
    if n == 0 {
        anyhow::bail!("no user with email {email}");
    }
    conn.execute("DELETE FROM sessions WHERE user_id=(SELECT id FROM users WHERE email=?)", [email.trim().to_lowercase()])?;
    println!("Password for {email} set to: {pw}");
    Ok(())
}

async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    std::fs::create_dir_all(&args.data)?;
    let db = db::Db::open(&args.data.join("nadi.db"))?;
    let settings = load_settings(&db)?;
    let (events, _) = tokio::sync::broadcast::channel(1024);
    let (writer, writer_rx) = tokio::sync::mpsc::channel(8192);
    let (changes, changes_rx) = tokio::sync::mpsc::unbounded_channel();
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("nadi/", env!("CARGO_PKG_VERSION")))
        // A redirected POST turns into an empty GET, which looks delivered but isn't.
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let app: AppState = Arc::new(App {
        db,
        cfg: Config {
            admin_listen: args.listen.clone(),
            public_listen: args.public_listen.clone(),
            data_dir: args.data.clone(),
            base_url: args.base_url.clone(),
            public_url: args.public_url.clone(),
            dev_assets: args.dev_assets.clone(),
        },
        settings: parking_lot::RwLock::new(settings),
        saving: Default::default(),
        live: Default::default(),
        tasks: Default::default(),
        reloading: Default::default(),
        maintenance: Default::default(),
        events,
        writer,
        changes,
        http,
        outside: notify::outside::client()?,
        outbox: Default::default(),
        pages: Default::default(),
        updates: Default::default(),
        alive: Default::default(),
        elsewhere: Default::default(),
        started_at: util::now_ms(),
        stopping: tokio::sync::watch::channel(false).0,
    });

    tokio::spawn(engine::writer_loop(app.clone(), writer_rx));
    // First what was still waiting, then the news.
    notify::resume(&app).await;
    tokio::spawn(engine::change_loop(app.clone(), changes_rx));
    engine::start(&app).await?;
    tokio::spawn(engine::background_loops(app.clone()));
    tokio::spawn(updates::watch(app.clone()));
    tokio::spawn(alive::run(app.clone()));

    let split = args.public_listen.is_some();
    let admin = if split {
        // Public pages live on the public listener; send stray visitors there.
        admin_routes()
            .route("/status/{*rest}", get(to_public))
            .route("/s/{*rest}", get(to_public))
            .route("/badge/{*rest}", get(to_public))
            .route("/robots.txt", get(|| async { "User-agent: *\nDisallow: /\n" }))
            .route("/brand/{id}", get(brand::serve))
            .route("/api/location/check", post(elsewhere::check_for_another))
    } else {
        admin_routes().merge(public::router())
    };
    let admin = admin.with_state(app.clone()).layer(middleware::from_fn(admin_headers)).layer(CompressionLayer::new());

    let admin_listener = tokio::net::TcpListener::bind(&args.listen).await?;
    tracing::info!("nadi {} · dashboard on http://{}", env!("CARGO_PKG_VERSION"), args.listen);
    let stop = app.stopping.subscribe();
    let mut servers = vec![tokio::spawn(async move {
        axum::serve(admin_listener, admin.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(until_stopping(stop)).await
    })];

    if let Some(addr) = &args.public_listen {
        let public = public_routes().with_state(app.clone()).layer(middleware::from_fn(public_headers)).layer(CompressionLayer::new());
        let l = tokio::net::TcpListener::bind(addr).await?;
        tracing::info!("public status pages on http://{addr}");
        let stop = app.stopping.subscribe();
        servers.push(tokio::spawn(async move { axum::serve(l, public.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(until_stopping(stop)).await }));
    } else {
        tracing::info!("public routes share the dashboard listener (use --public-listen to split them)");
    }
    let users: i64 = app.db.call(|c| Ok(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?)).await.unwrap_or(1);
    if users == 0 {
        tracing::info!("open {} to set up nadi (use this machine's address from elsewhere)", app.base_url());
    }
    shutdown().await;
    app.stopping.send_replace(true);
    // Let running requests finish, but don't let a slow or idle connection hold up a restart.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), futures_util::future::join_all(servers)).await;
    engine::shut_down(&app).await;
    tracing::info!("bye");
    Ok(())
}

/// Admin listener: dashboard SPA, admin API, MCP. (Public routes are merged in only in single-port mode.)
fn admin_routes() -> Router<AppState> {
    api::router()
        .merge(public::admin_router())
        .route("/mcp", post(mcp::handle).get(mcp::get_not_allowed))
        .route("/assets/{*path}", get(assets::serve))
        .route("/healthz", get(healthz))
        .fallback(get(assets::spa))
}

/// Public listener: nothing here can read or change admin data.
fn public_routes() -> Router<AppState> {
    public::router()
        .route("/", get(public::public_home))
        .route("/assets/{*path}", get(assets::serve))
        .route("/healthz", get(healthz))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Not found").into_response() })
}

async fn to_public(axum::extract::State(app): axum::extract::State<AppState>, uri: axum::http::Uri) -> axum::response::Redirect {
    let path = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/");
    axum::response::Redirect::temporary(&format!("{}{}", app.public_url(), path))
}

async fn healthz() -> &'static str {
    "ok"
}

async fn admin_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

async fn public_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("strict-origin-when-cross-origin"));
    res
}

async fn until_stopping(mut stop: tokio::sync::watch::Receiver<bool>) {
    let _ = stop.wait_for(|s| *s).await;
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}

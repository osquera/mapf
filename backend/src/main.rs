use anyhow::Context;
use axum::{
    extract::DefaultBodyLimit,
    http::{
        header::{AUTHORIZATION, CONTENT_TYPE},
        HeaderValue, Method,
    },
    routing::{delete, get, post},
    Router,
};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod api;
mod auth;
mod benchmark;
mod bounds;
mod config;
mod db;
mod error;
mod executor;
mod local_test;
mod mail;
mod methods;
mod oauth;
mod papers;
mod rate_limit;
mod runner;
mod sandbox;
mod scoring;
mod secret;
mod suites;
mod validation;
mod worker;

use config::Config;
use db::Database;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        // These run solvers, so they must not load any settings with secrets
        ["run-one"] => runner::run_one_main(),
        ["check-sandbox"] => sandbox::check(),
        ["runner"] => {
            init_tracing();
            let socket = std::env::var_os("RUNNER_SOCKET").context("RUNNER_SOCKET is not set")?;
            let timeout = config::solver_timeout_secs()?;
            tokio::runtime::Runtime::new()?.block_on(runner::serve(socket.as_ref(), timeout))
        }
        ["test", wasm] => {
            tokio::runtime::Runtime::new()?.block_on(local_test::run(wasm, suites::ALL))
        }
        ["test", wasm, suite] => {
            tokio::runtime::Runtime::new()?.block_on(local_test::run(wasm, suite))
        }
        _ => tokio::runtime::Runtime::new()?.block_on(run(&args)),
    }
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mapf_server=debug,tower_http=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();
}

async fn run(args: &[&str]) -> anyhow::Result<()> {
    init_tracing();

    // Load configuration
    dotenvy::dotenv().ok();
    let config = Config::from_env()?;
    anyhow::ensure!(
        config.maps_dir.is_dir(),
        "MAPS_DIR {} is not a directory",
        config.maps_dir.display()
    );

    if let ["generate-secret-maps", dir] = args[..] {
        let count = secret::generate(&config.maps_dir, dir.as_ref())?;
        println!("Created {count} secret maps in {dir}. Keep them private and back them up.");
        return Ok(());
    }

    // Connect to database
    let db = Database::connect(&config.database_url).await?;

    // Run migrations
    db.migrate().await?;

    tracing::info!("Database connected and migrations applied");

    // In production the web server, the worker and the runner are separate, so
    // solvers can't slow down or crash the site
    match args[..] {
        [] => tokio::select! {
            result = serve(config.clone(), db.clone()) => result,
            result = worker::run(config, db) => result,
        },
        ["serve"] => serve(config, db).await,
        ["worker"] => worker::run(config, db).await,
        ["release-levels"] => {
            match db.release_levels().await? {
                Some((version, solvers)) => println!(
                    "Released version {version}. The leaderboard switches to it once the \
                     {solvers} stored solvers have run."
                ),
                None => println!("The newest levels have already been released"),
            }
            Ok(())
        }
        ["review"] => {
            for s in db.list_flagged().await? {
                let note = s.review_note.unwrap_or_default();
                println!(
                    "{}  {} by {} ({}): {note}",
                    s.id, s.solver_name, s.username, s.suite
                );
            }
            Ok(())
        }
        ["approve", id] => {
            anyhow::ensure!(db.approve(id.parse()?).await?, "No flagged submission {id}");
            println!("Approved, it is now on the leaderboard");
            Ok(())
        }
        _ => anyhow::bail!(
            "Usage: mapf-server [serve | worker | runner | review | approve <submission id> | \
             generate-secret-maps <directory> | release-levels | test <solver.wasm> [suite]]"
        ),
    }
}

async fn serve(config: Config, db: Database) -> anyhow::Result<()> {
    // Build CORS layer
    let origins = config
        .cors_allowed_origins
        .iter()
        .map(|origin| origin.parse::<HeaderValue>())
        .collect::<Result<Vec<_>, _>>()?;
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::DELETE])
        .allow_headers([AUTHORIZATION, CONTENT_TYPE])
        // For the session cookie
        .allow_credentials(true);

    // Only the solver endpoints accept large bodies
    let upload_limit = DefaultBodyLimit::max(config.max_upload_bytes());

    // Build application state
    let state = api::AppState::new(config.clone(), db);

    // Build router
    let app = Router::new()
        .route("/health", get(health_check))
        .route("/api/auth/providers", get(api::auth::options))
        .route("/api/auth/email", post(api::auth::email))
        .route("/api/auth/oauth", post(api::auth::oauth))
        .route("/api/auth/finish", post(api::auth::finish))
        .route("/api/auth/session", delete(api::auth::sign_out))
        .route("/api/account", get(api::account::get))
        .route("/api/account/key", post(api::account::create_key))
        .route("/api/account/links", post(api::account::link))
        .route("/api/account/links/:provider", delete(api::account::unlink))
        .route("/api/verify", post(api::solver::verify).layer(upload_limit))
        .route("/api/submit", post(api::solver::submit).layer(upload_limit))
        .route("/api/jobs/:id", get(api::jobs::get))
        .route("/api/submissions/:id", get(api::submissions::get))
        .route(
            "/api/submissions/:id/solution",
            get(api::submissions::solution),
        )
        .route("/api/versions", get(api::leaderboard::versions))
        .route("/api/suites", get(api::leaderboard::suites))
        .route("/api/methods", get(api::leaderboard::methods))
        .route("/api/papers", get(api::solver::find_paper))
        .route("/api/leaderboard", get(api::leaderboard::suite))
        .route("/api/leaderboard/level", get(api::leaderboard::level))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(state);

    // Start server
    let addr = format!("{}:{}", config.server_host, config.server_port);
    tracing::info!("Starting server on {}", addr);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    // With the address of the client, for the rate limit
    let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, app).await?;

    Ok(())
}

async fn health_check() -> &'static str {
    "OK"
}

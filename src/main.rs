use bitxu_mod_s3::{build_onboarding_router, build_server_router, S3RackState};
use std::env;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("bitxu_mod_s3=info")),
        )
        .init();

    let mode = env::var("BITXU_MODE").unwrap_or_else(|_| "server".into());
    let default_port = if mode == "onboarding" { 8081 } else { 9000 };
    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default_port);
    let data_dir = PathBuf::from(env::var("BITXU_DATA_DIR").unwrap_or_else(|_| "/data".into()));

    let state = S3RackState::load_or_init(
        data_dir,
        env::var("BITXU_S3_ACCESS_KEY").ok(),
        env::var("BITXU_S3_SECRET_KEY").ok(),
        env::var("BITXU_ONBOARDING_WEBHOOK").ok(),
        env::var("BITXU_ONBOARDING_TOKEN").ok(),
    )
    .expect("No s'ha pogut inicialitzar bitxu-mod-s3");

    let router = if mode == "onboarding" {
        build_onboarding_router(state)
    } else {
        build_server_router(state)
    };

    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("No s'ha pogut obrir el port de bitxu-mod-s3");
    tracing::info!(mode = %mode, "bitxu-mod-s3 escoltant a {addr}");
    axum::serve(listener, router).await.expect("Error al servidor bitxu-mod-s3");
}

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::time::Duration;

use game_server::auth::load_or_create_secret_key;
use game_server::config::AppConfig;
use game_server::db::{Database, Storage};
use game_server::room::{build_app, AppState, DEFAULT_EMPTY_ROOM_TTL};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("game_server=info,tower_http=info")),
        )
        .init();

    let config = AppConfig::from_env().map_err(std::io::Error::other)?;
    let web_dist_dir = resolve_web_dist_dir(config.web_dist_dir);
    if !web_dist_dir.join("index.html").is_file() {
        tracing::warn!(
            path = %web_dist_dir.display(),
            "web_dist_dir is missing built assets (index.html); run frontend build if serving UI"
        );
    }

    let db = Database::connect(&config.database_url).await?;
    db.health_check().await?;
    let cookie_key = load_or_create_secret_key(&config.data_dir)?;

    let state = AppState::with_options(
        db.clone(),
        cookie_key,
        Duration::from_secs(config.reconnect_grace_secs),
        DEFAULT_EMPTY_ROOM_TTL,
        config.cookie_secure,
        config.trust_proxy,
    );
    let app = build_app(state, &web_dist_dir);

    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    let actual_addr = listener.local_addr()?;
    let lan_ip = detect_lan_ipv4();

    print_startup_banner(actual_addr, lan_ip, db.backend_name(), &web_dist_dir);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;

    Ok(())
}

fn resolve_web_dist_dir(configured: PathBuf) -> PathBuf {
    if configured.exists() {
        return configured;
    }
    let parent_fallback = PathBuf::from("../web/dist");
    if std::env::var_os("WEB_DIST_DIR").is_none() && parent_fallback.exists() {
        return parent_fallback;
    }
    configured
}

fn detect_lan_ipv4() -> Ipv4Addr {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return Ipv4Addr::LOCALHOST;
    };
    // UDP connect does not transmit packets; it inspects the OS route table.
    // Try an RFC1918 peer if external routing is absent (offline LAN).
    if socket.connect("8.8.8.8:80").is_err() && socket.connect("10.255.255.254:1").is_err() {
        return Ipv4Addr::LOCALHOST;
    }
    match socket.local_addr().map(|addr| addr.ip()) {
        Ok(IpAddr::V4(ip)) if !ip.is_loopback() => ip,
        _ => Ipv4Addr::LOCALHOST,
    }
}

fn print_startup_banner(
    bind_addr: SocketAddr,
    lan_ip: Ipv4Addr,
    db_backend: &str,
    web_dist_dir: &std::path::Path,
) {
    let port = bind_addr.port();
    println!("============================================================");
    println!("  局域网棋牌室服务已启动 (LAN Game Platform)");
    println!("  本机访问:   http://127.0.0.1:{port}");
    println!("  局域网访问: http://{lan_ip}:{port}");
    println!("  监听地址:   {bind_addr}");
    println!("  数据库后端: {db_backend}");
    println!("  静态目录:   {}", web_dist_dir.display());
    println!("============================================================");
}

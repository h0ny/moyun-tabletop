use std::net::SocketAddr;
use std::path::PathBuf;

pub const DEFAULT_RECONNECT_GRACE_SECS: u64 = 180;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub data_dir: PathBuf,
    pub web_dist_dir: PathBuf,
    pub reconnect_grace_secs: u64,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
}

fn parse_env_bool(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

impl AppConfig {
    pub fn from_env() -> Self {
        let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
        let port: u16 = std::env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);
        let bind_addr: SocketAddr = format!("{host}:{port}")
            .parse()
            .expect("invalid HOST:PORT");

        let data_dir = PathBuf::from(
            std::env::var("DATA_DIR").unwrap_or_else(|_| "data".to_string()),
        );
        let default_db = format!("sqlite://{}/game.db?mode=rwc", data_dir.display());
        let database_url = std::env::var("DATABASE_URL").unwrap_or(default_db);

        let web_dist_dir = PathBuf::from(
            std::env::var("WEB_DIST_DIR").unwrap_or_else(|_| "web/dist".to_string()),
        );

        let reconnect_grace_secs: u64 = std::env::var("RECONNECT_GRACE_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(|v: u64| v.clamp(10, 1800))
            .unwrap_or(DEFAULT_RECONNECT_GRACE_SECS);

        let cookie_secure = parse_env_bool("COOKIE_SECURE");
        let trust_proxy = parse_env_bool("TRUST_PROXY");

        Self {
            bind_addr,
            database_url,
            data_dir,
            web_dist_dir,
            reconnect_grace_secs,
            cookie_secure,
            trust_proxy,
        }
    }
}

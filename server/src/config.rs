use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub data_dir: PathBuf,
    pub web_dist_dir: PathBuf,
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

        Self {
            bind_addr,
            database_url,
            data_dir,
            web_dist_dir,
        }
    }
}

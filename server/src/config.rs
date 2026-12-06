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

fn parse_u16_env(name: &str, default: u16) -> u16 {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => match raw.trim().parse::<u16>() {
            Ok(val) if val > 0 => val,
            Ok(_) | Err(_) => {
                tracing::warn!(var = name, value = %raw, default, "invalid port env var; using default");
                default
            }
        },
        _ => default,
    }
}

fn parse_u64_clamped_env(name: &str, default: u64, min: u64, max: u64) -> u64 {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => match raw.trim().parse::<u64>() {
            Ok(val) => {
                let clamped = val.clamp(min, max);
                if clamped != val {
                    tracing::warn!(var = name, value = val, clamped, "env var out of range; clamping");
                }
                clamped
            }
            Err(_) => {
                tracing::warn!(var = name, value = %raw, default, "invalid integer env var; using default");
                default
            }
        },
        _ => default,
    }
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let host = std::env::var("HOST")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "0.0.0.0".to_string());
        let port = parse_u16_env("PORT", 3000);
        let bind_str = format!("{host}:{port}");
        let bind_addr: SocketAddr = bind_str
            .parse()
            .map_err(|err| format!("invalid bind address '{bind_str}': {err}"))?;

        let data_dir = PathBuf::from(
            std::env::var("DATA_DIR")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "data".to_string()),
        );
        let default_db = format!("sqlite://{}/game.db?mode=rwc", data_dir.display());
        let database_url = std::env::var("DATABASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(default_db);

        let web_dist_dir = PathBuf::from(
            std::env::var("WEB_DIST_DIR")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "web/dist".to_string()),
        );

        let reconnect_grace_secs =
            parse_u64_clamped_env("RECONNECT_GRACE_SECS", DEFAULT_RECONNECT_GRACE_SECS, 10, 1800);

        let cookie_secure = parse_env_bool("COOKIE_SECURE");
        let trust_proxy = parse_env_bool("TRUST_PROXY");

        Ok(Self {
            bind_addr,
            database_url,
            data_dir,
            web_dist_dir,
            reconnect_grace_secs,
            cookie_secure,
            trust_proxy,
        })
    }
}

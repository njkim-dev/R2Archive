use super::*;
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
};
pub const DEPLOY: bool = cfg!(feature = "deploy");
pub type Check<T> = std::result::Result<T, &'static str>;
const PUBLIC: &str = "https://r2archive.com,https://music.r2archive.com,https://xyx.r2archive.com";
const LOCAL: &str = "http://127.0.0.1:5317,http://127.0.0.1:5318,https://127.0.0.1:3443";

pub fn setting(key: &str, fallback: &str) -> String {
    env::var(key)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback.into())
}
fn required(key: &'static str) -> Check<String> {
    env::var(key)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or(key)
}
fn list(value: &str) -> Vec<String> {
    value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|v| !v.is_empty())
        .map(|v| v.trim_end_matches('/').to_owned())
        .collect()
}
pub fn path(key: &str, fallback: &str, lab: &str) -> PathBuf {
    if DEPLOY {
        PathBuf::from(setting(key, fallback))
    } else {
        PathBuf::from(lab)
    }
}
pub fn screens() -> PathBuf {
    path(
        "RECORD_SCREENSHOTS_DIR",
        "/app/record_screenshots",
        ".lab/screens",
    )
}
pub fn shop() -> PathBuf {
    path("SHOP_DIR", "/app/shop", ".lab/shop")
}
pub fn history() -> PathBuf {
    if DEPLOY {
        env::var_os("SHOP_IMAGE_HISTORY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| screens().join("image-search-history"))
    } else {
        PathBuf::from(".lab/history")
    }
}
pub fn preview() -> PathBuf {
    if DEPLOY {
        env::var_os("NOTE_PREVIEW_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| screens().join(".note-previews"))
    } else {
        PathBuf::from(".lab/preview")
    }
}
pub fn secure() -> bool {
    DEPLOY || env::var("COOKIE_SECURE").as_deref() != Ok("0")
}
pub fn actual_host(h: &HeaderMap) -> Option<String> {
    let host = h.get("host")?.to_str().ok()?;
    if host.contains('@') || host.ends_with(':') {
        return None;
    }
    let a = host.parse::<axum::http::uri::Authority>().ok()?;
    if host.contains(':') && (a.port_u16().is_none() || a.port_u16() == Some(0)) {
        return None;
    }
    Some(a.host().to_ascii_lowercase())
}
pub struct Settings {
    pub bind: SocketAddr,
    pub hosts: Vec<String>,
    pub cors: Vec<String>,
    pub origins: Vec<String>,
    pub callback: String,
    pub domain: String,
    proxies: Vec<ipnet::IpNet>,
}
impl Settings {
    pub fn load() -> Check<Self> {
        if DEPLOY && env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("TRIAL_")) {
            return Err("remove TRIAL_* settings from deployment");
        }
        let local = match env::var("TRIAL_PORT").as_deref() {
            Ok("5319") => "127.0.0.1:5319",
            Ok("5331") => "127.0.0.1:5331",
            _ => "127.0.0.1:5317",
        };
        let bind = if DEPLOY {
            setting("R2_API_BIND", "0.0.0.0:8000")
        } else {
            local.into()
        };
        let bind: SocketAddr = bind.parse().map_err(|_| "R2_API_BIND")?;
        if bind.port() == 0 {
            return Err("R2_API_BIND");
        }
        let (hosts, cors, origins, callback, domain, proxy) = if DEPLOY {
            if setting("COOKIE_SECURE", "1") != "1" {
                return Err("COOKIE_SECURE");
            }
            let hosts = list(&setting(
                "TRUSTED_HOSTS",
                "music.r2archive.com,xyx.r2archive.com,r2archive.com,localhost,127.0.0.1",
            ));
            let cors = list(&setting("CORS_ORIGINS", PUBLIC));
            let origins = list(&setting("CSRF_TRUSTED_ORIGINS", PUBLIC));
            let callback = setting("OAUTH_BASE_URL", "https://music.r2archive.com")
                .trim_end_matches('/')
                .to_owned();
            let domain = setting("COOKIE_DOMAIN", ".r2archive.com");
            for v in cors.iter().chain(&origins).chain([&callback]) {
                let u = url::Url::parse(v).map_err(|_| "invalid origin")?;
                if u.scheme() != "https" || u.origin().ascii_serialization() != *v {
                    return Err("HTTPS origin required");
                }
            }
            if !list(PUBLIC).contains(&callback)
                || !hosts.contains(&callback[8..].to_owned())
                || !matches!(domain.as_str(), ".r2archive.com" | "r2archive.com")
            {
                return Err("OAUTH_BASE_URL or COOKIE_DOMAIN");
            }
            let proxy = list(&setting("TRUSTED_PROXY_CIDRS", "127.0.0.1/32 ::1/128"));
            for dir in [
                screens(),
                shop(),
                history(),
                preview(),
                path("R2_STATIC_ROOT", "/app", "."),
            ] {
                if !dir.is_absolute()
                    || dir
                        .components()
                        .any(|p| matches!(p, std::path::Component::ParentDir))
                {
                    return Err("invalid storage path");
                }
            }
            (hosts, cors, origins, callback, domain, proxy)
        } else {
            (
                list("localhost,127.0.0.1"),
                list(LOCAL),
                list(LOCAL),
                "http://127.0.0.1:5317".into(),
                String::new(),
                vec![],
            )
        };
        let proxies = proxy
            .iter()
            .map(|s| s.parse::<ipnet::IpNet>().map_err(|_| "TRUSTED_PROXY_CIDRS"))
            .collect::<Check<Vec<_>>>()?;
        if proxies.iter().any(|net| net.prefix_len() == 0) {
            return Err("unbounded proxy trust");
        }
        Ok(Self {
            bind,
            hosts,
            cors,
            origins,
            callback,
            domain,
            proxies,
        })
    }
    pub fn client(&self, peer: IpAddr, h: &HeaderMap) -> IpAddr {
        let mut values = h.get_all("x-forwarded-for").iter();
        if self.proxies.iter().any(|net| net.contains(&peer))
            && let Some(s) = values.next()
            && values.next().is_none()
            && let Ok(s) = s.to_str()
            && let Ok(ip) = s.trim().parse::<IpAddr>()
        {
            return ip;
        }
        peer
    }
}

const TABLES: &[(&str, &str, &str)] = &[
    (
        "users",
        "id,provider,provider_uid,nickname,is_admin,onboarded,default_visibility,show_screenshot,searchable",
        "SELECT,INSERT,UPDATE",
    ),
    (
        "songs",
        "id,is_removed,game_release_date,game_delete_date,bpm,change_bpm",
        "SELECT",
    ),
    ("xyx_songs", "id,is_removed,bpm,change_bpm", "SELECT"),
    ("pmang_songs", "id,name,artist", "SELECT"),
    ("user_favorites", "user_id,song_id", "SELECT,INSERT,DELETE"),
    (
        "xyx_user_favorites",
        "user_id,song_id",
        "SELECT,INSERT,DELETE",
    ),
    ("pmang_favorites", "user_id,song_id", "SELECT,INSERT,DELETE"),
    (
        "records",
        "id,user_id,song_id,screenshot_path",
        "SELECT,INSERT,UPDATE,DELETE",
    ),
    (
        "shop_characters",
        "id,user_id",
        "SELECT,INSERT,UPDATE,DELETE",
    ),
    (
        "shop_image_search_history",
        "id,user_id,result,diagnostics",
        "SELECT,INSERT,UPDATE",
    ),
    ("feedback", "id,body", "SELECT,INSERT"),
    ("feedback_items", "id,title,body", "SELECT,INSERT"),
    (
        "feedback_votes",
        "feedback_id,user_id",
        "SELECT,INSERT,DELETE",
    ),
    ("groups", "id", "SELECT,INSERT,UPDATE,DELETE"),
    ("comments", "id", "SELECT,INSERT,DELETE"),
    (
        "perceived_difficulty",
        "song_id,level",
        "SELECT,INSERT,UPDATE,DELETE",
    ),
    ("song_server_links", "xyx_song_id", "SELECT"),
];

pub async fn database() -> Check<Pool> {
    task_database(true).await
}

pub async fn task_database(check_tables: bool) -> Check<Pool> {
    let mut cfg = tokio_postgres::Config::new();
    let (host, port, db, user, capacity) = if DEPLOY {
        let db = required("DB_NAME")?;
        if db == "perf" || db.ends_with("_legacy_do_not_use") {
            return Err("invalid database target");
        }
        let user = required("DB_USER")?;
        if db == "r2music" && user != "r2archive" {
            return Err("invalid database role");
        }
        let port: u16 = setting("DB_PORT", "5432").parse().map_err(|_| "DB_PORT")?;
        let max: usize = setting("DB_POOL_MAX", "10")
            .parse()
            .map_err(|_| "DB_POOL_MAX")?;
        if port == 0 || !(1..=64).contains(&max) {
            return Err("invalid database limits");
        }
        (required("DB_HOST")?, port, db, user, max)
    } else {
        (
            "127.0.0.1".to_owned(),
            55439,
            "perf".into(),
            "lab".into(),
            10,
        )
    };
    cfg.host(&host)
        .port(port)
        .dbname(&db)
        .user(&user)
        .password(required("DB_PASSWORD")?)
        .connect_timeout(Duration::from_secs(3))
        .target_session_attrs(tokio_postgres::config::TargetSessionAttrs::ReadWrite)
        .application_name("r2archive-api")
        .options("-c statement_timeout=15000 -c lock_timeout=2000");
    #[cfg(feature = "deploy")]
    let manager = match setting("DB_SSLMODE", "verify-full").as_str() {
        "verify-full" => {
            let mut tls = native_tls::TlsConnector::builder();
            if let Some(file) = env::var_os("DB_SSLROOTCERT") {
                let pem = std::fs::read(file).map_err(|_| "DB_SSLROOTCERT")?;
                tls.add_root_certificate(
                    native_tls::Certificate::from_pem(&pem).map_err(|_| "DB_SSLROOTCERT")?,
                );
            }
            cfg.ssl_mode(tokio_postgres::config::SslMode::Require);
            Manager::new(
                cfg,
                postgres_native_tls::MakeTlsConnector::new(
                    tls.build().map_err(|_| "DB TLS initialization")?,
                ),
            )
        }
        "disable" => {
            cfg.ssl_mode(tokio_postgres::config::SslMode::Disable);
            Manager::new(cfg, NoTls)
        }
        _ => return Err("unsupported DB_SSLMODE"),
    };
    #[cfg(not(feature = "deploy"))]
    let manager = Manager::new(cfg, NoTls);
    let pool = Pool::builder(manager)
        .max_size(capacity)
        .build()
        .map_err(|_| "pool initialization")?;
    if DEPLOY {
        let client = tokio::time::timeout(Duration::from_secs(8), pool.get())
            .await
            .map_err(|_| "database timeout")?
            .map_err(|_| "database connection failed")?;
        let row = client.query_one(
            "SELECT current_database()::text, current_user::text, NOT pg_is_in_recovery(),
             current_setting('transaction_read_only')='off', current_setting('server_version_num')::int >= 130000",
            &[],
        ).await.map_err(|_| "database identity")?;
        if row.get::<_, String>(0) != db
            || row.get::<_, String>(1) != user
            || !(2..5).all(|i| row.get::<_, bool>(i))
        {
            return Err("database identity, writable primary or version");
        }
        for (table, columns, permissions) in TABLES.iter().filter(|_| check_tables) {
            let query = format!("SELECT {columns} FROM {table} LIMIT 0");
            client.query(&query, &[]).await.map_err(|_| *table)?;
            let allowed = client
                .query_one(
                    "SELECT bool_and(has_table_privilege(current_user, $1::text, privilege))
                 FROM unnest(string_to_array($2::text, ',')) AS p(privilege)",
                    &[table, permissions],
                )
                .await
                .map_err(|_| *table)?;
            if !allowed.get::<_, bool>(0) {
                return Err(table);
            }
        }
    } else {
        let primed = futures_util::future::join_all((0..4).map(|_| pool.get())).await;
        drop(primed)
    }
    Ok(pool)
}

pub async fn rate_store() -> Check<Option<redis::aio::ConnectionManager>> {
    let address = if DEPLOY {
        env::var("R2_LIMIT_REDIS_URL")
            .ok()
            .filter(|v| !v.is_empty())
    } else if env::var("TRIAL_LIMITS").as_deref() == Ok("shared") {
        Some("redis://127.0.0.1:56382/".into())
    } else {
        None
    };
    let Some(address) = address else {
        return Ok(None);
    };
    let client = redis::Client::open(address).map_err(|_| "rate service configuration")?;
    let mut manager = tokio::time::timeout(Duration::from_secs(6), client.get_connection_manager())
        .await
        .map_err(|_| "rate service timeout")?
        .map_err(|_| "rate service unavailable")?;
    if DEPLOY {
        for (k, v) in [("appendonly", "no"), ("save", "")] {
            let config: Vec<String> = tokio::time::timeout(
                Duration::from_secs(2),
                redis::cmd("CONFIG")
                    .arg("GET")
                    .arg(k)
                    .query_async(&mut manager),
            )
            .await
            .map_err(|_| "rate service timeout")?
            .map_err(|_| "cannot verify volatile rate store")?;
            if config.len() != 2 || config[1] != v {
                return Err("rate store must be volatile");
            }
        }
    }
    Ok(Some(manager))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forwarded_only_from_known_peer() {
        let settings = Settings {
            bind: "127.0.0.1:8000".parse().unwrap(),
            hosts: vec![],
            cors: vec![],
            origins: vec![],
            callback: String::new(),
            domain: String::new(),
            proxies: vec!["127.0.0.1/32".parse().unwrap()],
        };
        let mut h = HeaderMap::new();
        let proxy = "127.0.0.1".parse().unwrap();
        let other = "192.0.2.2".parse().unwrap();
        let client: IpAddr = "192.0.2.1".parse().unwrap();
        h.append("x-forwarded-for", "192.0.2.1".parse().unwrap());
        assert_eq!(settings.client(proxy, &h), client);
        assert_eq!(settings.client(other, &h), other);
        h.append("x-forwarded-for", "192.0.2.3".parse().unwrap());
        assert_eq!(settings.client(proxy, &h), proxy);
        h.insert("x-forwarded-for", "192.0.2.3, 192.0.2.1".parse().unwrap());
        assert_eq!(settings.client(proxy, &h), proxy);
    }
    #[test]
    fn valid_host_only() {
        let mut h = HeaderMap::new();
        for name in [
            "example.com@music.r2archive.com",
            "music.r2archive.com:",
            "music.r2archive.com:88888",
        ] {
            h.insert("host", name.parse().unwrap());
            assert!(actual_host(&h).is_none());
        }
        h.insert("host", "Music.r2archive.com:443".parse().unwrap());
        assert_eq!(actual_host(&h).as_deref(), Some("music.r2archive.com"));
    }
}

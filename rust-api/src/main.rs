#![forbid(unsafe_code)]
use axum::{
    Json, Router,
    body::Bytes,
    extract::{MatchedPath, Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::*,
};
use deadpool_postgres::{Manager, Object, Pool};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    env,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use tokio_postgres::{NoTls, Row, types::ToSql};
use tower_http::{catch_panic::CatchPanicLayer, cors::CorsLayer, services::ServeDir};
mod actions;
mod admin;
mod catalog;
mod categories;
mod characters;
mod deployment;
mod engine;
mod feedback;
mod groups;
mod history;
mod inventory;
mod oauth;
mod ocr;
mod ops;
mod outfit;
mod preview;
mod rankings;
mod records;
mod search;
mod sharing;
mod shop;
mod uploads;
mod users;
mod views;
type Map = HashMap<String, String>;
type Result<T> = std::result::Result<T, Fault>;
#[derive(Debug)]
struct Fault(u16, V);
fn fail(code: u16, msg: &str) -> Fault {
    Fault(code, json!({"detail":msg}))
}
impl IntoResponse for Fault {
    fn into_response(mut self) -> Response {
        let wait = if self.0 == 429 {
            Some(
                self.1
                    .as_object_mut()
                    .and_then(|v| v.remove("_wait"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1),
            )
        } else {
            None
        };
        let mut r = (
            StatusCode::from_u16(self.0).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(self.1),
        )
            .into_response();
        if let Some(wait) = wait {
            r.headers_mut().insert("retry-after", wait.into());
        }
        r
    }
}
impl From<tokio_postgres::Error> for Fault {
    fn from(e: tokio_postgres::Error) -> Self {
        eprintln!(
            "database error {}",
            e.code().map(|c| c.code()).unwrap_or("connection or type")
        );
        fail(503, "database unavailable")
    }
}
fn ok(v: V) -> Response {
    Json(v).into_response()
}
fn header<'a>(headers: &'a HeaderMap, key: &str) -> &'a str {
    headers
        .get(key)
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default()
}
fn cookie<'a>(h: &'a HeaderMap, k: &str) -> Option<&'a str> {
    h.get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .filter(|p| p.0 == k)
        .map(|p| p.1)
        .last()
}
#[derive(serde::Deserialize, Clone)]
struct Claims {
    sub: String,
    exp: u64,
    iat: Option<u64>,
}
fn identity(h: &HeaderMap, key: &[u8]) -> Option<i32> {
    use jsonwebtoken::*;
    let mut check = Validation::new(Algorithm::HS256);
    check.leeway = 0;
    let claims = decode::<Claims>(
        cookie(h, "r2b_session")?,
        &DecodingKey::from_secret(key),
        &check,
    )
    .ok()?
    .claims;
    let now = get_current_timestamp();
    if claims.exp <= now || claims.iat.is_some_and(|t| t > now) {
        return None;
    }
    claims.sub.parse::<i32>().ok().filter(|n| *n > 0)
}
fn browser_allowed(h: &HeaderMap, origins: &[String]) -> bool {
    if cookie(h, "r2b_session").is_none() && cookie(h, "r2_shop_image_guest").is_none() {
        return true;
    }
    let origin = header(h, "origin");
    let src = if origin.is_empty() {
        header(h, "referer")
    } else {
        origin
    };
    url::Url::parse(src).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.username().is_empty()
            && u.password().is_none()
            && origins.contains(&u.origin().ascii_serialization())
    })
}
struct Cached {
    snapshot: String,
    epoch: u64,
    at: Instant,
    plain: Option<Bytes>,
    columns: Option<Bytes>,
    rows: Option<catalog::Catalog>,
    artists: HashSet<String>,
}
struct Shared {
    pool: Pool,
    secret: Vec<u8>,
    settings: deployment::Settings,
    cache: [Mutex<Option<Cached>>; 5],
    epoch: AtomicU64,
    shared_limit: Option<redis::aio::ConnectionManager>,
    bucket: String,
    limits: StdMutex<HashMap<String, (u64, Instant)>>,
}
type App = Arc<Shared>;
async fn guard(State(s): State<App>, req: Request, next: Next) -> Response {
    let origin = header(req.headers(), "origin").to_owned();
    let allowed = s.settings.cors.contains(&origin);
    let preflight = req.method() == Method::OPTIONS;
    let probe = deployment::DEPLOY
        && req.method() == Method::GET
        && matches!(req.uri().path(), "/api/health/ready" | "/api/health/live");
    if !probe
        && !deployment::actual_host(req.headers())
            .is_some_and(|host| s.settings.hosts.contains(&host))
    {
        return (StatusCode::BAD_REQUEST, "Invalid host header").into_response();
    }
    if matches!(
        req.method(),
        &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE
    ) && !browser_allowed(req.headers(), &s.settings.origins)
    {
        return fail(403, "허용되지 않은 요청 출처입니다.").into_response();
    }
    let budget = if deployment::DEPLOY && req.uri().path() == "/api/shop/image-search" {
        150
    } else {
        25
    };
    match tokio::time::timeout(Duration::from_secs(budget), preview::serve(req, next)).await {
        Ok(mut r) => {
            if !preflight {
                let mut keys: Vec<String> = r
                    .headers()
                    .get_all("vary")
                    .iter()
                    .filter_map(|s| s.to_str().ok())
                    .flat_map(|s| s.split(','))
                    .map(|s| s.trim().to_string())
                    .filter(|s| {
                        !s.eq_ignore_ascii_case("origin")
                            && !s.to_lowercase().starts_with("access-control-")
                    })
                    .collect();
                if allowed {
                    keys.push("Origin".into())
                }
                r.headers_mut().remove("vary");
                if !keys.is_empty() {
                    r.headers_mut()
                        .insert("vary", HeaderValue::try_from(keys.join(", ")).unwrap());
                }
            }
            r
        }
        Err(_) => fail(504, "request timeout").into_response(),
    }
}
struct Ctx {
    s: App,
    peer: std::net::IpAddr,
    uid: Option<i32>,
    method: Method,
    route: String,
    path: Map,
    q: Map,
    b: V,
    h: HeaderMap,
    db: Object,
}
impl Ctx {
    fn uid(&self) -> Result<i32> {
        self.uid.ok_or_else(|| fail(401, "로그인이 필요합니다"))
    }
    fn id(&self, key: &str) -> Result<i32> {
        self.path
            .get(key)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| fail(422, "Invalid identifier"))
    }
    fn cn(&self) -> bool {
        self.route.starts_with("/api/xyx/") || self.route.starts_with("/api/users/me/xyx-")
    }
    fn prefix(&self) -> &'static str {
        if self.cn() { "xyx_" } else { "" }
    }
    async fn admin(&self) -> Result<bool> {
        let Some(id) = self.uid else { return Ok(false) };
        Ok(self
            .db
            .query_opt("SELECT is_admin IS TRUE FROM users WHERE id=$1", &[&id])
            .await?
            .is_some_and(|r| r.get(0)))
    }
    async fn check(&self) -> Result<()> {
        self.uid()?;
        if self.admin().await? {
            Ok(())
        } else {
            Err(fail(403, "관리자 권한이 필요합니다"))
        }
    }
    async fn limit(&self, amount: u64, secs: u64, per_song: bool) -> Result<()> {
        let id = if per_song { self.id("song_id")? } else { 0 };
        let subject = match self.uid {
            Some(n) => format!("u{n}"),
            None => format!("g{}", self.s.settings.client(self.peer, &self.h)),
        };
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(&self.s.secret);
        digest.update(b"\0limit\0");
        digest.update(subject.as_bytes());
        let key = format!(
            "limit:{}:{}:{}:{id}:{secs}:{:x}",
            self.s.bucket,
            self.method,
            self.route,
            digest.finalize()
        );
        let exceeded = |seconds: u64| {
            Fault(
                429,
                json!({"error":format!("Rate limit exceeded: {amount} per 1 {}",if secs==60{"minute"}else{"hour"}),"_wait":seconds.max(1)}),
            )
        };
        if let Some(mut shared) = self.s.shared_limit.clone() {
            let claim = redis::Script::new(
                "local n=redis.call('INCR',KEYS[1]); if n==1 then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; if n>tonumber(ARGV[2]) then return math.max(1,redis.call('TTL',KEYS[1])) end; return 0",
            );
            let mut op = claim.key(key);
            op.arg(secs).arg(amount);
            let unavailable = || fail(503, "rate service unavailable");
            let wait: u64 =
                tokio::time::timeout(Duration::from_millis(800), op.invoke_async(&mut shared))
                    .await
                    .map_err(|_| unavailable())?
                    .map_err(|_| unavailable())?;
            if wait > 0 {
                return Err(exceeded(wait));
            }
            return Ok(());
        }

        let mut map = self.s.limits.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 16384 {
            map.retain(|_, v| v.1 > Instant::now());
            if map.len() > 16384 {
                return Err(fail(429, "Too Many Requests"));
            }
        }
        let fresh = || (0, Instant::now() + Duration::from_secs(secs));
        let item = map.entry(key).or_insert_with(fresh);
        if Instant::now() >= item.1 {
            *item = fresh()
        }
        if item.0 >= amount {
            return Err(exceeded(
                item.1.saturating_duration_since(Instant::now()).as_secs() + 1,
            ));
        }
        item.0 += 1;
        Ok(())
    }
    async fn values(&self, q: &str, p: &[&(dyn ToSql + Sync)]) -> Result<Vec<V>> {
        let sql = format!("select row_to_json(q) from ({q}) q");
        Ok(self
            .db
            .query(&sql, p)
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect())
    }
    fn invalidate(&self) {
        self.s.epoch.fetch_add(1, Ordering::Release);
    }
}
async fn handle(
    State(s): State<App>,
    axum::extract::ConnectInfo(socket): axum::extract::ConnectInfo<std::net::SocketAddr>,
    matched_path: MatchedPath,
    Path(path): Path<Map>,
    method: Method,
    uri: Uri,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let start = Instant::now();
    let route = matched_path.as_str().to_string();
    if route == "/api/health/live" {
        return Ok(ok(json!({"status":"ok"})));
    }
    let uid = identity(&h, &s.secret);
    let q = url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let upload = matches!(
        route.as_str(),
        "/api/parse-screenshot" | "/api/shop/image-search" | "/api/records/{record_id}/screenshot"
    );
    if !upload && body.len() > 2 << 20 {
        return Err(fail(413, "Request too large"));
    }
    let b = if upload || body.is_empty() || route.ends_with("/thumbnail") {
        V::Null
    } else {
        serde_json::from_slice(&body).map_err(|_| fail(422, "Invalid JSON"))?
    };
    let db = tokio::time::timeout(Duration::from_secs(3), s.pool.get())
        .await
        .map_err(|_| fail(503, "database unavailable"))?
        .map_err(|_| fail(503, "database unavailable"))?;
    let waiting = start.elapsed().as_secs_f64() * 1e3;
    let mut c = Ctx {
        s,
        peer: socket.ip(),
        uid,
        route,
        method,
        path,
        q,
        h,
        b,
        db,
    };
    let mut r=match c.route.as_str(){
 "/api/analytics/pageview"|"/api/analytics/catalog-view"=>{c.limit(60,60,false).await?;c.limit(300,3600,false).await?;c.limit(1000,86400,false).await?;let mut r=ok(json!({"ok":true,"ignored":"disabled"}));r.headers_mut().insert("cache-control",HeaderValue::from_static("no-store"));r}
 "/api/admin/analytics/summary"=>{c.check().await?;let mut r=ok(json!({"disabled":true,"days":c.q.get("days").and_then(|s|s.parse::<i32>().ok()).filter(|v|*v!=0).unwrap_or(30).clamp(1,180),"generated_at":chrono::Utc::now().to_rfc3339(),"totals":{},"series":[],"pages":[],"servers":[],"devices":[],"domains":[],"main_to_music":{},"referrers":[],"recent":[]}));r.headers_mut().insert("cache-control",HeaderValue::from_static("private, no-store"));r}
 "/api/feedback"|"/api/admin/song-feedback"|"/api/songs/{song_id}/feedback"|"/api/feedback/{fid}/vote"=>feedback::run(&mut c).await?,
 "/api/health/ready"=>{let healthy=c.db.query_one("SELECT NOT pg_is_in_recovery() AND current_setting('transaction_read_only')='off'",&[]).await?.get::<_,bool>(0);if !healthy{return Err(fail(503,"database unavailable"))}ok(json!({"status":"ready"}))}
 "/api/auth/me"=>{
 let user=match uid{Some(n)=>c.values("SELECT id,nickname,default_visibility,searchable,onboarded,provider,COALESCE(show_screenshot,false) show_screenshot FROM users WHERE id=$1",&[&n]).await?.pop(),None=>None};
 ok(json!({"user":user}))}
 "/api/auth/admin-status"=>{c.uid()?;ok(json!({"is_admin":c.admin().await?}))}
 "/api/auth/logout"=>oauth::logout(&c)?,
 "/api/songs"|"/api/songs/removed"|"/api/xyx/songs"|"/api/xyx/songs/removed"|"/api/meta"|"/api/xyx/meta"=>catalog::list(&c).await?,
 "/api/pmang-songs"=>catalog::pmang(&c).await?,
 "/api/songs/recent"=>ok(V::Array(c.values("SELECT id,name,artist,image FROM (SELECT DISTINCT ON (name,artist) id,name,artist,image,game_release_date FROM songs WHERE is_removed IS NOT TRUE AND game_release_date<=CURRENT_DATE ORDER BY name,artist,game_release_date DESC,level DESC NULLS LAST,id) AS recent ORDER BY game_release_date DESC,name,artist,id LIMIT 3",&[]).await?)),
 "/api/songs/{song_id}"|"/api/xyx/songs/{song_id}"=>catalog::detail(&c).await?,
 p if p.starts_with("/api/rankings/")=>rankings::run(&c).await?,
 p if p.contains("/practice-sections")=>rankings::practice(&c).await?,
 "/api/parse-screenshot"=>ocr::run(&c,&body).await?,
 p if p=="/api/records/{record_id}/screenshot"||p=="/api/users/me/records/manual"||c.method==Method::POST&&(p.ends_with("/records")||p.ends_with("/play-videos"))=>uploads::run(&mut c,&body).await?,
 "/api/shop/couples"|"/api/users/me/records"|"/api/me/groups"|"/api/me/personal-categories"|"/api/me/personal-categories/editable"|"/api/me/personal-category-subscriptions"|"/api/personal-categories/public"|"/api/personal-categories/filters"|"/api/songs/{song_id}/personal-categories"|"/api/pmang-songs/{song_id}/records"|"/api/me/xyx-categories"|"/api/me/xyx-categories/editable"|"/api/me/xyx-category-subscriptions"|"/api/xyx-categories/public"|"/api/xyx-categories/filters"|"/api/xyx/songs/{song_id}/categories"=>views::run(&c).await?,
 p if p=="/api/groups"||p.starts_with("/api/groups/")&&(c.method!=Method::GET||p.contains("/by-code/"))=>groups::run(&mut c).await?,
 p if p.starts_with("/api/groups/")=>records::group(&c).await?,
 "/api/songs/{song_id}/records"|"/api/songs/{song_id}/ranking"|"/api/songs/{song_id}/records/me"|"/api/users/me/screenshot-filenames"|"/api/songs/{song_id}/play-videos"|"/api/xyx/songs/{song_id}/play-videos"=>records::run(&c).await?,
 p if p.contains("-categories")=>categories::run(&mut c).await?,
 "/api/shop/items"|"/api/shop/assets/{version}/{kind}/{filename}"=>inventory::run(&c).await?,
 p if p.starts_with("/api/shop/characters")||p.starts_with("/api/share/homes/")||p.starts_with("/api/shop/couples/")||p=="/api/shop/items/{item_id}"=>characters::run(&mut c,&body).await?,
 "/api/shop/image-search"|"/api/shop/image-search/status"|"/api/shop/image-search/access"|"/api/shop/image-search/estimate"=>search::run(&mut c,&body).await?,
 p if p.starts_with("/api/shop/image-search/")&&!p.ends_with("/actions")=>history::run(&mut c,&uri).await?,
 p if p.starts_with("/api/shop/")=>shop::run(&c).await?,
 p if p.starts_with("/api/auth/")=>oauth::run(&mut c).await?,
 "/api/users/check-nickname"|"/api/users/me"|"/api/users/me/comments"|"/api/users/me/records/{record_id}"|"/api/users/me/comments/{comment_id}"=>users::run(&mut c).await?,
 p if p.starts_with("/api/share/")=>sharing::run(&mut c).await?,
 p if p.starts_with("/api/admin/")||p=="/api/release-history"=>admin::run(&c).await?,
 _=>actions::run(&mut c).await?
 };
    let timing = format!(
        "wait;dur={waiting:.3}, app;dur={:.3}",
        start.elapsed().as_secs_f64() * 1000.
    );
    r.headers_mut()
        .append("server-timing", HeaderValue::try_from(timing).unwrap());
    Ok(r)
}
fn routes() -> Router<App> {
    Router::new()
        .route("/api/health/live", get(handle))
        .route("/api/health/ready", get(handle))
        .route("/api/meta", get(handle))
        .route("/api/songs/recent", get(handle))
        .route("/api/songs", get(handle))
        .route("/api/songs/removed", get(handle))
        .route("/api/songs/{song_id}", get(handle))
        .route("/api/songs/{song_id}/play", post(handle))
        .route("/api/admin/note-previews/{song_id}/timeline", get(handle))
        .route(
            "/api/admin/note-previews/{song_id}/audio",
            get(handle).head(handle),
        )
        .route("/api/songs/{song_id}/comments", get(handle).post(handle))
        .route("/api/songs/perceived/mine", get(handle))
        .route("/api/songs/{song_id}/perceived/stats", get(handle))
        .route(
            "/api/songs/{song_id}/perceived",
            post(handle).put(handle).delete(handle),
        )
        .route("/api/songs/{song_id}/feedback", post(handle))
        .route("/api/songs/{song_id}/records", get(handle).post(handle))
        .route("/api/songs/{song_id}/ranking", get(handle))
        .route("/api/songs/{song_id}/records/me", get(handle))
        .route(
            "/api/records/{record_id}/screenshot",
            post(handle).get(handle),
        )
        .route("/api/users/me/screenshot-filenames", get(handle))
        .route("/api/songs/{song_id}/play-videos", get(handle).post(handle))
        .route("/api/parse-screenshot", post(handle))
        .route("/api/auth/me", get(handle))
        .route("/api/auth/admin-status", get(handle))
        .route("/api/auth/logout", post(handle))
        .route("/api/auth/kakao/login", get(handle))
        .route("/api/auth/naver/login", get(handle))
        .route("/api/auth/google/login", get(handle))
        .route("/api/auth/discord/login", get(handle))
        .route("/api/auth/kakao/callback", get(handle))
        .route("/api/auth/naver/callback", get(handle))
        .route("/api/auth/google/callback", get(handle))
        .route("/api/auth/discord/callback", get(handle))
        .route("/api/share/short", post(handle))
        .route("/api/share/short/{code}", get(handle))
        .route("/api/share/myhome", get(handle).put(handle).delete(handle))
        .route("/api/share/myhome/check", get(handle))
        .route("/api/share/homes/{handle}", get(handle))
        .route("/api/shop/characters", get(handle).post(handle))
        .route(
            "/api/shop/characters/{character_id}",
            get(handle).delete(handle),
        )
        .route(
            "/api/shop/characters/{character_id}/items/{item_id}/privacy",
            put(handle),
        )
        .route("/api/shop/characters/{character_id}/items", post(handle))
        .route(
            "/api/shop/characters/{character_id}/items/{item_id}",
            delete(handle),
        )
        .route(
            "/api/shop/characters/{character_id}/mains/{item_id}",
            put(handle).delete(handle),
        )
        .route(
            "/api/shop/characters/{character_id}/thumbnail",
            put(handle).get(handle),
        )
        .route("/api/shop/couples", get(handle))
        .route(
            "/api/shop/couples/{character_id}",
            post(handle).delete(handle),
        )
        .route("/api/shop/couples/{character_id}/accept", post(handle))
        .route("/api/shop/couples/{character_id}/home", get(handle))
        .route("/api/users/check-nickname", get(handle))
        .route("/api/users/me", patch(handle))
        .route("/api/users/me/flags", get(handle))
        .route(
            "/api/users/me/favorites/{song_id}",
            post(handle).delete(handle),
        )
        .route("/api/users/me/records", get(handle))
        .route("/api/users/me/comments", get(handle))
        .route("/api/users/me/records/manual", put(handle))
        .route("/api/users/me/records/{record_id}", delete(handle))
        .route("/api/users/me/comments/{comment_id}", delete(handle))
        .route("/api/rankings/songs", get(handle))
        .route("/api/rankings/users", get(handle))
        .route("/api/rankings/users/lookup", get(handle))
        .route("/api/rankings/users/{user_id}/records", get(handle))
        .route("/api/me/groups", get(handle))
        .route(
            "/api/groups/{gid}",
            get(handle).patch(handle).delete(handle),
        )
        .route("/api/groups", post(handle))
        .route("/api/groups/by-code/{code}", get(handle))
        .route("/api/groups/join", post(handle))
        .route("/api/groups/{gid}/regen-code", post(handle))
        .route("/api/groups/{gid}/revoke-code", post(handle))
        .route("/api/groups/{gid}/applications/{aid}/accept", post(handle))
        .route("/api/groups/{gid}/applications/{aid}/reject", post(handle))
        .route("/api/groups/{gid}/members/{mid}/role", patch(handle))
        .route("/api/groups/{gid}/members/{mid}", delete(handle))
        .route("/api/groups/{gid}/transfer-owner", post(handle))
        .route("/api/groups/{gid}/leave", post(handle))
        .route("/api/groups/{gid}/leaderboard", get(handle))
        .route("/api/groups/{gid}/feed", get(handle))
        .route("/api/groups/{gid}/song-firsts", get(handle))
        .route("/api/me/personal-categories", get(handle))
        .route("/api/me/personal-categories/editable", get(handle))
        .route("/api/me/personal-category-subscriptions", get(handle))
        .route("/api/personal-categories/public", get(handle))
        .route("/api/personal-categories/filters", get(handle))
        .route("/api/songs/{song_id}/personal-categories", get(handle))
        .route("/api/personal-categories", post(handle))
        .route("/api/personal-categories/by-code/{code}", get(handle))
        .route(
            "/api/personal-categories/by-code/{code}/subscribe",
            post(handle).delete(handle),
        )
        .route("/api/personal-categories/{category_id}", patch(handle))
        .route(
            "/api/personal-categories/{category_id}/members/{member_user_id}/role",
            patch(handle),
        )
        .route(
            "/api/personal-categories/{category_id}/members/{member_user_id}",
            delete(handle),
        )
        .route("/api/personal-categories/{category_id}/songs", post(handle))
        .route(
            "/api/personal-categories/{category_id}/songs/{song_id}",
            delete(handle),
        )
        .route("/api/admin/song-feedback", get(handle))
        .route("/api/feedback", get(handle).post(handle))
        .route("/api/feedback/{fid}/vote", post(handle))
        .route("/api/pmang-songs", get(handle))
        .route(
            "/api/pmang-songs/{song_id}/comments",
            get(handle).post(handle),
        )
        .route(
            "/api/pmang-songs/{song_id}/records",
            get(handle).post(handle),
        )
        .route("/api/users/me/pmang-favorites", get(handle))
        .route(
            "/api/users/me/pmang-favorites/{song_id}",
            post(handle).delete(handle),
        )
        .route("/api/xyx/meta", get(handle))
        .route("/api/xyx/songs", get(handle))
        .route("/api/xyx/songs/removed", get(handle))
        .route("/api/xyx/songs/{song_id}", get(handle))
        .route("/api/xyx/songs/{song_id}/play", post(handle))
        .route("/api/users/me/xyx-flags", get(handle))
        .route(
            "/api/users/me/xyx-favorites/{song_id}",
            post(handle).delete(handle),
        )
        .route("/api/me/xyx-categories", get(handle))
        .route("/api/me/xyx-categories/editable", get(handle))
        .route("/api/me/xyx-category-subscriptions", get(handle))
        .route("/api/xyx-categories/public", get(handle))
        .route("/api/xyx-categories/filters", get(handle))
        .route("/api/xyx/songs/{song_id}/categories", get(handle))
        .route("/api/xyx-categories", post(handle))
        .route("/api/xyx-categories/by-code/{code}", get(handle))
        .route(
            "/api/xyx-categories/by-code/{code}/subscribe",
            post(handle).delete(handle),
        )
        .route("/api/xyx-categories/{category_id}", patch(handle))
        .route(
            "/api/xyx-categories/{category_id}/members/{member_user_id}/role",
            patch(handle),
        )
        .route(
            "/api/xyx-categories/{category_id}/members/{member_user_id}",
            delete(handle),
        )
        .route("/api/xyx-categories/{category_id}/songs", post(handle))
        .route(
            "/api/xyx-categories/{category_id}/songs/{song_id}",
            delete(handle),
        )
        .route(
            "/api/xyx/songs/{song_id}/comments",
            get(handle).post(handle),
        )
        .route("/api/xyx/songs/{song_id}/perceived/stats", get(handle))
        .route(
            "/api/xyx/songs/{song_id}/perceived",
            post(handle).put(handle).delete(handle),
        )
        .route(
            "/api/xyx/songs/{song_id}/play-videos",
            get(handle).post(handle),
        )
        .route("/api/admin/youtube-candidates", get(handle))
        .route("/api/admin/pmang-youtube-candidates", get(handle))
        .route("/api/analytics/pageview", post(handle))
        .route("/api/analytics/catalog-view", post(handle))
        .route("/api/admin/analytics/summary", get(handle))
        .route(
            "/api/songs/{song_id}/practice-sections",
            get(handle).post(handle),
        )
        .route(
            "/api/songs/{song_id}/practice-sections/recommended",
            get(handle),
        )
        .route("/api/songs/{song_id}/practice-sections/mine", get(handle))
        .route(
            "/api/songs/{song_id}/practice-sections/{section_id}",
            delete(handle),
        )
        .route(
            "/api/songs/{song_id}/practice-sections/{section_id}/recommend",
            post(handle),
        )
        .route("/api/release-history", get(handle))
        .route("/api/shop/meta", get(handle))
        .route("/api/shop/items", get(handle))
        .route("/api/shop/favorites", get(handle).delete(handle))
        .route("/api/shop/favorites/{item_id}", post(handle).delete(handle))
        .route("/api/shop/wardrobe", get(handle))
        .route("/api/shop/wardrobe/batch", post(handle))
        .route("/api/shop/wardrobe/{item_id}/main", put(handle))
        .route("/api/shop/wardrobe/{item_id}", delete(handle).post(handle))
        .route("/api/shop/items/{item_id}", get(handle))
        .route("/api/shop/assets/{version}/{kind}/{filename}", get(handle))
        .route("/api/shop/image-search/access", get(handle))
        .route("/api/shop/image-search/status", get(handle))
        .route("/api/shop/image-search/estimate", get(handle))
        .route("/api/shop/image-search", post(handle))
        .route(
            "/api/shop/image-search/history/{search_id}/share",
            post(handle),
        )
        .route(
            "/api/shop/image-search/history/{search_id}/votes",
            put(handle),
        )
        .route(
            "/api/shop/image-search/history/{search_id}/actions",
            post(handle),
        )
        .route(
            "/api/shop/image-search/history/{search_id}/preview-votes",
            put(handle),
        )
        .route("/api/shop/image-search/admin/history", get(handle))
        .route("/api/shop/image-search/admin/feedback", get(handle))
        .route(
            "/api/shop/image-search/admin/history/{search_id}",
            get(handle).delete(handle),
        )
        .route(
            "/api/shop/image-search/admin/history/{search_id}/image",
            get(handle),
        )
        .route(
            "/api/shop/image-search/admin/history/{search_id}/review",
            put(handle),
        )
        .route("/api/shop/image-search/shared/{token}", get(handle))
        .route("/api/shop/image-search/shared/{token}/image", get(handle))
}
fn main() {
    std::panic::set_hook(Box::new(|_| eprintln!("runtime failure")));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .thread_stack_size(8 * 1024 * 1024)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(serve())
}
async fn serve() {
    std::panic::set_hook(Box::new(|_| eprintln!("request panic")));
    if ops::dispatch().await {
        return;
    }
    eprintln!("runtime ready");
    fn checked<T>(result: deployment::Check<T>) -> T {
        result.unwrap_or_else(|message| {
            eprintln!("startup blocked: {message}");
            std::process::exit(78)
        })
    }
    let check_only = match env::args_os().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [arg] if deployment::DEPLOY && arg == "--check-db" => true,
        _ => checked(Err("unknown argument")),
    };
    let settings = checked(deployment::Settings::load());
    let bind = settings.bind;
    let secret = checked(
        env::var("SESSION_SECRET")
            .ok()
            .filter(|v| v.len() >= 32 && !v.trim().is_empty())
            .ok_or("SESSION_SECRET"),
    );
    let pool = checked(deployment::database().await);
    if check_only {
        eprintln!("database preflight passed");
        return;
    }
    let origins = &settings.cors;
    let cors = CorsLayer::new()
        .allow_credentials(true)
        .allow_origin(
            origins
                .iter()
                .map(|v| v.parse::<HeaderValue>().unwrap())
                .collect::<Vec<_>>(),
        )
        .allow_headers([axum::http::header::CONTENT_TYPE, axum::http::HeaderName::from_static("x-vote-key")])
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ]);
    let shared_limit = checked(deployment::rate_store().await);
    let state = Arc::new(Shared {
        shared_limit,
        bucket: if deployment::DEPLOY {
            deployment::setting("R2_LIMIT_NAMESPACE", "api")
        } else {
            deployment::setting("TRIAL_BUCKET", "api")
        },
        pool,
        secret: secret.into_bytes(),
        settings,
        cache: Default::default(),
        epoch: AtomicU64::new(0),
        limits: Default::default(),
    });
    eprintln!("pool created");
    let mut app = routes();
    for p in ["rnr_image", "xyx/rnr_image", "pmang_image"] {
        app = app.nest_service(
            &format!("/static/{p}"),
            ServeDir::new(deployment::path("R2_STATIC_ROOT", "/app", ".").join(p)),
        );
    }
    let app = app
        .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024))
        .layer(cors)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(CatchPanicLayer::new())
        .with_state(state);
    eprintln!("router ready");
    let listener = checked(
        tokio::net::TcpListener::bind(bind)
            .await
            .map_err(|_| "API bind"),
    );
    use axum::serve::ListenerExt;
    let listener = listener.tap_io(|socket| {
        let _ = socket.set_nodelay(true);
    });
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        #[cfg(unix)]
        {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("termination handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
            }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .unwrap()
}

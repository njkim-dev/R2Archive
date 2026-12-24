use super::*;
use axum::http::header::{LOCATION, SET_COOKIE};
use base64::Engine;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Validation};
const TEMP: [&str; 3] = ["r2b_oauth_state", "r2b_oauth_remember", "r2b_oauth_return"];
struct Provider {
    auth: &'static str,
    token: &'static str,
    profile: &'static str,
}
fn provider(p: &str) -> Result<Provider> {
    let (auth, token, profile) = match p {
        "kakao" => (
            "https://kauth.kakao.com/oauth/authorize",
            "https://kauth.kakao.com/oauth/token",
            "https://kapi.kakao.com/v2/user/me",
        ),
        "naver" => (
            "https://nid.naver.com/oauth2.0/authorize",
            "https://nid.naver.com/oauth2.0/token",
            "https://openapi.naver.com/v1/nid/me",
        ),
        "google" => (
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://oauth2.googleapis.com/token",
            "https://www.googleapis.com/oauth2/v3/certs",
        ),
        "discord" => (
            "https://discord.com/oauth2/authorize",
            "https://discord.com/api/oauth2/token",
            "https://discord.com/api/oauth2/keys",
        ),
        _ => return Err(fail(404, "Not Found")),
    };
    Ok(Provider {
        auth,
        token,
        profile,
    })
}
fn return_origin<'a>(raw: &'a str, c: &'a Ctx) -> &'a str {
    let n = raw.trim_matches('"').trim_end_matches('/');
    if (deployment::DEPLOY
        && matches!(
            n,
            "https://r2archive.com"
                | "https://r2archive.com/music"
                | "https://r2archive.com/xyx"
                | "https://music.r2archive.com"
                | "https://xyx.r2archive.com"
        ))
        || (!deployment::DEPLOY && c.s.settings.origins.iter().any(|o| o == n))
    {
        n
    } else {
        &c.s.settings.callback
    }
}
fn redirect(url: String) -> Result<Response> {
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut().insert(
        LOCATION,
        HeaderValue::from_str(&url).map_err(|_| fail(400, "Invalid URL"))?,
    );
    Ok(r)
}
fn set_domain(r: &mut Response, domain: &str, k: &str, v: &str, age: Option<u32>) -> Result<()> {
    let max = age.map(|n| format!("; Max-Age={n}")).unwrap_or_default();
    let secure = if !deployment::secure() {
        ""
    } else {
        "; Secure"
    };
    let domain = if domain.is_empty() {
        String::new()
    } else {
        format!("; Domain={domain}")
    };
    let value = format!("{k}={v}; HttpOnly{max}; Path=/; SameSite=lax{secure}{domain}");
    r.headers_mut().append(
        SET_COOKIE,
        HeaderValue::from_str(&value).map_err(|_| fail(500, "Cookie unavailable"))?,
    );
    Ok(())
}
fn set(c: &Ctx, r: &mut Response, k: &str, v: &str, age: Option<u32>) -> Result<()> {
    let domain = &c.s.settings.domain;
    if !domain.is_empty() && k != "r2b_session" {
        set_domain(r, domain, k, "", Some(0))?;
    }
    set_domain(r, if k == "r2b_session" { domain } else { "" }, k, v, age)
}
pub fn logout(c: &Ctx) -> Result<Response> {
    let mut r = ok(json!({"ok":true}));
    set_domain(&mut r, "", "r2b_session", "", Some(0))?;
    if !c.s.settings.domain.is_empty() {
        set_domain(&mut r, &c.s.settings.domain, "r2b_session", "", Some(0))?;
    }
    Ok(r)
}
fn finish(c: &Ctx, reason: Option<&str>) -> Result<Response> {
    let origin = return_origin(cookie(&c.h, TEMP[2]).unwrap_or(""), c);
    let result = reason
        .map(|s| format!("fail&reason={s}"))
        .unwrap_or("ok".into());
    let mut r = redirect(format!("{origin}/?auth={result}"))?;
    for k in TEMP {
        set(c, &mut r, k, "", Some(0))?
    }
    Ok(r)
}
type Exchange<T> = std::result::Result<T, &'static str>;
fn verify(p: &str, id: &str, nonce: &str, raw: &str, keys: V) -> Exchange<String> {
    let header = jsonwebtoken::decode_header(raw).map_err(|_| "id_token_verify")?;
    let keys: jsonwebtoken::jwk::JwkSet =
        serde_json::from_value(keys).map_err(|_| "id_token_verify")?;
    let key = keys
        .find(header.kid.as_deref().ok_or("id_token_verify")?)
        .ok_or("id_token_verify")?;
    let key = DecodingKey::from_jwk(key).map_err(|_| "id_token_verify")?;
    let mut valid = Validation::new(Algorithm::RS256);
    valid.leeway = 30;
    valid.set_audience(&[id]);
    valid.set_required_spec_claims(&["aud", "exp", "sub", "iss"]);
    if p == "discord" {
        valid.set_issuer(&["https://discord.com"])
    } else {
        valid.set_issuer(&["https://accounts.google.com", "accounts.google.com"])
    }
    let claims = jsonwebtoken::decode::<V>(raw, &key, &valid)
        .map_err(|e| {
            use jsonwebtoken::errors::ErrorKind::*;
            match e.kind() {
                ExpiredSignature => "id_token_expired",
                InvalidAudience => "aud_mismatch",
                InvalidIssuer if p == "google" => "iss_mismatch",
                _ => "id_token_verify",
            }
        })?
        .claims;
    if (p == "discord" || deployment::DEPLOY && p == "google") && claims["nonce"] != nonce {
        return Err("nonce_mismatch");
    }
    claims["sub"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or("no_sub")
}
pub(super) async fn get_json(r: reqwest::RequestBuilder, e: &'static str) -> Exchange<V> {
    let mut resp = r.send().await.map_err(|_| e)?;
    if resp.status() != StatusCode::OK {
        return Err(e);
    }
    let mut body = vec![];
    while let Some(chunk) = resp.chunk().await.map_err(|_| e)? {
        if body.len() + chunk.len() > 256 * 1024 {
            return Err(e);
        }
        body.extend(chunk);
    }
    serde_json::from_slice(&body).map_err(|_| e)
}
async fn exchange(
    p: &str,
    endpoints: Provider,
    id: &str,
    secret: &str,
    code: &str,
    state: &str,
    redirect_uri: &str,
) -> Exchange<String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "token_exchange")?;
    let endpoint = |original: &str| {
        if !deployment::DEPLOY && env::var("TRIAL_IDP").as_deref() == Ok("fixture") {
            format!(
                "http://127.0.0.1:5323/{p}/{}",
                if original == endpoints.token {
                    "token"
                } else {
                    "profile"
                }
            )
        } else {
            original.to_string()
        }
    };
    let mut params = vec![
        ("grant_type", "authorization_code"),
        ("client_id", id),
        ("code", code),
    ];
    if p != "kakao" || (deployment::DEPLOY && !secret.is_empty()) {
        params.push(("client_secret", secret))
    }
    if p == "naver" {
        params.push(("state", state))
    } else {
        params.push(("redirect_uri", redirect_uri))
    }
    let token = get_json(
        client.post(endpoint(endpoints.token)).form(&params),
        "token_exchange",
    )
    .await?;
    if matches!(p, "google" | "discord") {
        let raw = token["id_token"].as_str().ok_or("no_token")?;
        let keys = get_json(client.get(endpoint(endpoints.profile)), "id_token_verify").await?;
        return verify(p, id, state, raw, keys);
    }
    let access = token["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("no_token")?;
    let mut get = client.get(endpoint(endpoints.profile)).bearer_auth(access);
    if p == "kakao" {
        get = get.query(&[("property_keys", "[]")])
    }
    let profile = get_json(get, "user_fetch").await?;
    let key = if p == "naver" {
        &profile["response"]["id"]
    } else {
        &profile["id"]
    };
    match key {
        V::String(s) if !s.is_empty() => Ok(s.to_owned()),
        V::Number(n) => Ok(n.to_string()),
        _ => Err("no_id"),
    }
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let p = c.route.split('/').nth(3).unwrap_or("");
    let endpoints = provider(p)?;
    let config =
        |field: &str| env::var(format!("OAUTH_{}_{}", p.to_uppercase(), field)).unwrap_or_default();
    let id = config("CLIENT_ID");
    let secret = config("CLIENT_SECRET");
    let configured = !id.is_empty() && (p == "kakao" || !secret.is_empty());
    if !deployment::DEPLOY
        && configured
        && (env::var("TRIAL_IDP").as_deref() != Ok("fixture")
            || id != "trial-client"
            || (!secret.is_empty() && secret != "trial-only"))
    {
        return Err(fail(503, "Only isolated OAuth fixtures are enabled"));
    }
    let base = &c.s.settings.callback;
    let callback = format!("{base}/api/auth/{p}/callback");
    let q = |k: &str| c.q.get(k).map(String::as_str).unwrap_or("");
    if c.route.ends_with("/login") {
        if !configured {
            return Err(fail(503, &format!("{p} 로그인이 설정되지 않았습니다")));
        }
        if deployment::DEPLOY {
            let host = deployment::actual_host(&c.h).ok_or_else(|| fail(400, "Invalid host"))?;
            let origin = format!("https://{host}");
            if &origin != base {
                let mut url = url::Url::parse(&format!("{base}/api/auth/{p}/login"))
                    .map_err(|_| fail(503, "Invalid configuration"))?;
                url.query_pairs_mut()
                    .append_pair("remember", if q("remember") == "1" { "1" } else { "0" })
                    .append_pair(
                        "return_origin",
                        return_origin(
                            if q("return_origin").is_empty() {
                                &origin
                            } else {
                                q("return_origin")
                            },
                            c,
                        ),
                    );
                return redirect(url.to_string());
            }
        }
        let state =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 24]>());
        let mut url = url::Url::parse(endpoints.auth).unwrap();
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", &id)
            .append_pair("response_type", "code");
        if matches!(p, "google" | "discord") {
            query.append_pair("scope", "openid");
        }
        query
            .append_pair("state", &state)
            .append_pair("redirect_uri", &callback);
        if p == "discord" || deployment::DEPLOY && p == "google" {
            query.append_pair("nonce", &state);
        }
        drop(query);
        let mut r = redirect(url.to_string())?;
        set(c, &mut r, TEMP[0], &state, Some(600))?;
        set(
            c,
            &mut r,
            TEMP[1],
            if q("remember") == "1" { "1" } else { "0" },
            Some(600),
        )?;
        set(
            c,
            &mut r,
            TEMP[2],
            return_origin(q("return_origin"), c),
            Some(600),
        )?;
        return Ok(r);
    }
    if deployment::DEPLOY && deployment::actual_host(&c.h).as_deref() != Some(&base[8..]) {
        return Err(fail(400, "Unexpected callback host"));
    }
    if q("code").is_empty() {
        return finish(c, Some("no_code"));
    }
    let state = q("state");
    if state.is_empty() || cookie(&c.h, TEMP[0]) != Some(state) {
        return Err(fail(400, "잘못된 OAuth state입니다"));
    }
    if !configured {
        return finish(c, Some("token_exchange"));
    }
    let account = match exchange(p, endpoints, &id, &secret, q("code"), state, &callback).await {
        Ok(s) => s,
        Err(reason) => return finish(c, Some(reason)),
    };
    let tx = c.db.transaction().await?;
    tx.query_one(
        "select pg_advisory_xact_lock(62102,hashtext($1))",
        &[&account],
    )
    .await?;
    let user = if let Some(u) = tx
        .query_opt(
            "SELECT id FROM users WHERE provider=$1 AND provider_uid=$2",
            &[&p, &account],
        )
        .await?
    {
        u
    } else {
        tx.query_one(
            "INSERT INTO users(provider,provider_uid) VALUES($1,$2) RETURNING id",
            &[&p, &account],
        )
        .await?
    };
    let uid: i32 = user.get(0);
    tx.commit().await?;
    let now = jsonwebtoken::get_current_timestamp();
    let claims = json!({"sub":uid.to_string(),"iat":now,"exp":now+2592000});
    let jwt = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &EncodingKey::from_secret(&c.s.secret),
    )
    .map_err(|_| fail(500, "Session unavailable"))?;
    let mut r = finish(c, None)?;
    set(
        c,
        &mut r,
        "r2b_session",
        &jwt,
        (cookie(&c.h, TEMP[1]) == Some("1")).then_some(2592000),
    )?;
    Ok(r)
}

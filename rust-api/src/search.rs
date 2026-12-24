use super::*;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use sha2::{Digest, Sha256};
use tokio::fs;
const COOKIE: &str = "r2_shop_image_guest";
const USAGE: &str = "select count(*)::bigint from shop_image_search_history where user_id is null and diagnostics->>'guest_id'=$1 and (status='running' or (status='completed' and (jsonb_path_exists(result,'$.items[*]') or jsonb_path_exists(result,'$.groups[*].items[*]'))))";
const MODEL: &str = "gpt-6.1-terra";
type Counter = Arc<Mutex<i64>>;
static GUEST: std::sync::LazyLock<StdMutex<HashMap<u64, (Instant, Counter)>>> =
    std::sync::LazyLock::new(Default::default);
fn allowance(c: &Ctx) -> Result<Counter> {
    use std::hash::BuildHasher;
    let mut map = GUEST.lock().unwrap_or_else(|err| err.into_inner());
    let key = map.hasher().hash_one(c.s.settings.client(c.peer, &c.h));
    if map.len() >= 65536 && !map.contains_key(&key) {
        let oldest = map
            .iter()
            .filter(|(_, (_, v))| Arc::strong_count(v) == 1)
            .min_by_key(|(_, (t, _))| *t)
            .map(|(k, _)| *k);
        if let Some(k) = oldest {
            map.remove(&k);
        } else {
            return Err(exhausted());
        }
    }
    let item = map
        .entry(key)
        .or_insert_with(|| (Instant::now(), Default::default()));
    item.0 = Instant::now();
    Ok(item.1.clone())
}
fn guest(c: &Ctx) -> Option<String> {
    let mut v = Validation::new(Algorithm::HS256);
    v.required_spec_claims.clear();
    let token = decode::<V>(
        cookie(&c.h, COOKIE)?,
        &DecodingKey::from_secret(&c.s.secret),
        &v,
    )
    .ok()?
    .claims;
    if token["purpose"] != COOKIE {
        return None;
    }
    token["guest_id"]
        .as_str()
        .filter(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        })
        .map(str::to_string)
}
fn usage(n: i64) -> V {
    json!({"authenticated":false,"limit":5,"used":n,"remaining":(5-n).max(0)})
}
fn respond(v: V, private: bool) -> Response {
    (
        [(
            "cache-control",
            if private {
                "private, no-store"
            } else {
                "no-store"
            },
        )],
        Json(v),
    )
        .into_response()
}
fn pipeline(slot: &str) -> &'static str {
    if matches!(slot, "bottom" | "all") {
        "terra-bottom-catalog-v1"
    } else {
        "terra-outfit-robust-v3"
    }
}
fn valid(slot: &str) -> bool {
    matches!(slot, "all" | "hair" | "top" | "bottom" | "shoes")
}
fn estimate(mut values: Vec<f64>, slot: &str) -> V {
    values.retain(|v| (1.0..=140.).contains(v));
    values.sort_by(f64::total_cmp);
    let (low, high, basis) = if values.len() < 5 {
        match slot {
            "bottom" => (30, 65, "initial"),
            "all" => (35, 80, "initial"),
            _ => (10, 30, "initial"),
        }
    } else {
        let q = |k: f64| {
            let x = k * (values.len() - 1) as f64;
            let i = x.floor() as usize;
            values[i] + (values[(i + 1).min(values.len() - 1)] - values[i]) * x.fract()
        };
        let low = ((q(0.25) * 0.8).floor() as i32).clamp(3, 125);
        (
            low,
            ((q(0.9) * 1.25 + 3.).ceil() as i32).clamp(low + 8, 145),
            "recent",
        )
    };
    json!({"min_seconds":low,"max_seconds":high,"basis":basis})
}
async fn search(c: &Ctx, im: image::RgbImage, sex: &str, slot: &str, rev: &str) -> Result<V> {
    let allowed =
        c.db.query(
            include_str!("../sql/image_allowed.sql"),
            &[&rev, &sex, &slot],
        )
        .await?
        .iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, V>(1)))
        .collect();
    let sex = sex.to_owned();
    let slot = slot.to_owned();
    let ids = uploads::heavy(move || engine::search(im, sex, slot, allowed)).await?;
    let numbers = ids
        .iter()
        .filter_map(|v| v.parse::<i64>().ok())
        .collect::<Vec<_>>();
    let mut visible = HashMap::new();
    if !numbers.is_empty() {
        for row in
            c.db.query(include_str!("../sql/image_items.sql"), &[&rev, &numbers])
                .await?
        {
            let item = characters::item(row.get(0));
            visible.insert(item["id"].as_str().unwrap().to_owned(), item);
        }
    }
    let items = ids
        .iter()
        .filter_map(|id| visible.get(id))
        .collect::<Vec<_>>();
    Ok(json!({"items":items,"version":rev}))
}
fn exhausted() -> Fault {
    fail(429, "비로그인 사용자는 이미지 검색이 5회로 제한됩니다")
}
pub async fn run(c: &mut Ctx, body: &Bytes) -> Result<Response> {
    let p = c.route.as_str();
    if p.ends_with("/status") {
        let yes = engine::available();
        return Ok(respond(
            json!({"available":yes,"slots":if yes{vec!["hair","top"]}else{vec![]},"sexes":if yes{vec!["male","female"]}else{vec![]},"automatic":outfit::configured()}),
            false,
        ));
    }
    if p.ends_with("/estimate") {
        c.limit(60, 60, false).await?;
        let slot = c.q.get("slot").map(String::as_str).unwrap_or("all");
        if !valid(slot) {
            return Err(fail(422, "Invalid slot"));
        }
        let rows=c.db.query("select extract(epoch from (completed_at-created_at))::float8 from shop_image_search_history where status='completed' and slot=$1 and model=$2 and pipeline_version=$3 and created_at>now()-interval '7 days' and completed_at>created_at and diagnostics->>'cached' is distinct from 'true' order by created_at desc limit 80",&[&slot,&MODEL,&pipeline(slot)]).await.unwrap_or_default();
        return Ok(respond(
            estimate(rows.iter().map(|r| r.get(0)).collect(), slot),
            true,
        ));
    }
    if let Some(uid) = c.uid {
        if c.db
            .query_opt("select id from users where id=$1", &[&uid])
            .await?
            .is_none()
        {
            return Err(fail(401, "로그인이 필요합니다"));
        }
    }
    if p.ends_with("/access") {
        c.limit(60, 60, false).await?;
        if c.uid.is_some() {
            return Ok(respond(
                json!({"authenticated":true,"limit":null,"remaining":null,"used":null}),
                true,
            ));
        }
        let g = guest(c).unwrap_or_else(|| format!("{:032x}", rand::random::<u128>()));
        let used: i64 = c.db.query_one(USAGE, &[&g]).await?.get(0);
        let mut counter = allowance(c)?.lock_owned().await;
        *counter = (*counter).max(used.min(5));
        let mut r = respond(usage(used.max(*counter)), true);
        let token = encode(
            &Header::new(Algorithm::HS256),
            &json!({"purpose":COOKIE,"guest_id":g}),
            &EncodingKey::from_secret(&c.s.secret),
        )
        .map_err(|_| fail(503, "cookie unavailable"))?;
        r.headers_mut().append("set-cookie",HeaderValue::try_from(format!("{COOKIE}={token}; HttpOnly; Max-Age=34560000; Path=/api/shop/image-search; SameSite=lax{}",if deployment::secure(){"; Secure"}else{""})).unwrap());
        return Ok(r);
    }
    c.limit(10, 60, false).await?;
    let f = uploads::form(c, body).await?;
    let field = |k: &str| f.fields.get(k).map(String::as_str);
    let sex = field("sex").unwrap_or("");
    let slot = field("slot").unwrap_or("");
    let mode = field("mode").unwrap_or("cpu");
    if !matches!(mode, "cpu" | "terra") {
        return Err(fail(422, "검색 방식이 올바르지 않습니다."));
    }
    if !matches!(sex, "male" | "female")
        || !valid(slot)
        || mode == "cpu" && !matches!(slot, "hair" | "top")
    {
        return Err(fail(422, "성별과 찾을 부위를 선택해주세요."));
    }
    c.q.remove("version");
    if let Some(ver) = field("version").filter(|v| !v.is_empty()) {
        if !(12..=64).contains(&ver.len())
            || !ver
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return Err(fail(422, "상점 데이터 버전이 올바르지 않습니다."));
        }
        c.q.insert("version".into(), ver.to_string());
    }
    let g = if c.uid.is_none() {
        Some(guest(c).ok_or_else(|| fail(428, "이미지 검색 창을 다시 열어주세요."))?)
    } else {
        None
    };
    let (im, source) = uploads::heavy(move || engine::decoded(&f.bytes)).await?;
    if mode == "terra" && !outfit::configured() {
        return Err(fail(
            503,
            "자동 이미지 검색을 준비 중입니다. 잠시 후 다시 시도해주세요.",
        ));
    }
    let v = shop::catalog(c).await?;
    let rev = v["revision"].as_str().unwrap();
    if mode == "cpu" && g.is_none() {
        return Ok(respond(search(c, im, sex, slot, rev).await?, false));
    }
    let mut counter = if g.is_some() {
        Some(allowance(c)?.lock_owned().await)
    } else {
        None
    };
    if counter.as_deref().is_some_and(|n| *n >= 5) {
        return Err(exhausted());
    }
    let name = format!("{:032x}", rand::random::<u128>());
    let id = format!(
        "{}-{}-{}-{}-{}",
        &name[..8],
        &name[8..12],
        &name[12..16],
        &name[16..20],
        &name[20..]
    );
    let (bytes, im, kind, extension) = uploads::heavy(move || {
        let mut cur = std::io::Cursor::new(vec![]);
        source
            .write_to(&mut cur, image::ImageFormat::Png)
            .map_err(|_| fail(422, "invalid image"))?;
        if cur.get_ref().len() <= 8 << 20 {
            return Ok((cur.into_inner(), im, "PNG", "png"));
        }
        for quality in [95, 85, 70, 50, 35] {
            let mut dst = vec![];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut dst, quality)
                .encode_image(&im)
                .map_err(|_| fail(422, "invalid image"))?;
            if dst.len() <= 8 << 20 {
                return Ok((dst, im, "JPEG", "jpg"));
            }
        }
        Err(fail(422, "8MB 이하의 이미지를 선택해주세요."))
    })
    .await?;
    let file = format!("{name}.{extension}");
    let original = format!("image.{extension}");
    let dest = deployment::history().join(&file);
    let tx = c.db.transaction().await?;
    if let Some(guest) = g.as_ref() {
        let key = i64::from_be_bytes(Sha256::digest(guest.as_bytes())[..8].try_into().unwrap());
        tx.query_one("select pg_advisory_xact_lock($1::bigint)", &[&key])
            .await?;
        let n: i64 = tx.query_one(USAGE, &[&guest]).await?.get(0);
        if n >= 5 {
            return Err(exhausted());
        }
    }
    let model = if mode == "terra" { MODEL } else { "cpu" };
    let info = if let Some(guest) = &g {
        json!({"guest_id":guest})
    } else {
        json!({})
    };
    if bytes.len() > 8 << 20 {
        return Err(fail(422, "8MB 이하의 이미지를 선택해주세요."));
    }
    tx.execute("insert into shop_image_search_history(id,status,sex,slot,catalog_revision,model,pipeline_version,image_key,source_sha256,image_format,image_bytes,image_width,image_height,original_filename,diagnostics,user_id) values($1::text::uuid,'running',$2,$3,$4,$12,$5,$6,$7,$14,$8::bigint,$9,$10,$15,$11,$13)",&[&id,&sex,&slot,&rev,&pipeline(slot),&file,&format!("{:x}",Sha256::digest(&bytes)),&(bytes.len() as i64),&(im.width() as i32),&(im.height() as i32),&info,&model,&c.uid,&kind,&original]).await?;
    let disk = |_| fail(503, "storage unavailable");
    fs::create_dir_all(deployment::history())
        .await
        .map_err(disk)?;
    fs::write(&dest, bytes).await.map_err(disk)?;
    tx.commit().await?;
    let result = if mode == "terra" {
        outfit::run(c, im, sex, slot, rev, &id).await
    } else {
        search(c, im, sex, slot, rev).await
    };

    let (status, err) = if result.is_ok() {
        ("completed", "")
    } else {
        ("failed", "이미지 검색을 완료하지 못했습니다.")
    };
    let mut result = result.map(|mut v| {
        v["search_id"] = json!(id);
        v
    });
    c.db.execute("update shop_image_search_history set status=$1,completed_at=now(),result=$2,error=$3 where id=$4::text::uuid",&[&status,&result.as_ref().unwrap_or(&json!({})),&err,&id]).await?;
    if let (Ok(v), Some(counter)) = (&mut result, counter.as_deref_mut()) {
        if v["items"].as_array().is_some_and(|v| !v.is_empty())
            || v["groups"].as_array().is_some_and(|groups| {
                groups
                    .iter()
                    .any(|g| g["items"].as_array().is_some_and(|i| !i.is_empty()))
            })
        {
            *counter += 1
        }
        v["guest_usage"] = usage(*counter)
    }
    Ok(respond(result?, false))
}

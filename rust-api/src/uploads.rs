use super::*;

use std::io::Cursor;
use tokio::fs;
static HEAVY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
pub struct File {
    pub name: String,
    pub bytes: Bytes,
    pub fields: Map,
}
fn required_search_parts(has_image: bool, fields: &Map) -> Result<()> {
    let missing: Vec<_> = ["image", "sex", "slot"]
        .into_iter()
        .filter(|&key| match key {
            "image" => !has_image,
            _ => fields.get(key).is_none_or(String::is_empty),
        })
        .map(|key| {
            json!({
                "type": "missing", "loc": ["body", key],
                "msg": "Field required", "input": null
            })
        })
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Fault(422, json!({"detail": missing})))
    }
}

pub async fn form(c: &Ctx, body: &Bytes) -> Result<File> {
    let search = c.route == "/api/shop/image-search";
    if search && body.is_empty() {
        required_search_parts(false, &Map::new())?;
    }
    let err = || fail(422, "Invalid image");
    let boundary = multer::parse_boundary(header(&c.h, "content-type")).map_err(|_| err())?;
    let data = body.clone();
    let mut m = multer::Multipart::new(
        futures_util::stream::once(async move { Ok::<_, std::io::Error>(data) }),
        boundary,
    );
    let mut fields = Map::new();
    let mut image = None;
    while let Some(f) = m.next_field().await.map_err(|_| err())? {
        let k = f.name().ok_or_else(err)?.to_owned();
        if k == "image" && image.is_none() {
            let name = f.file_name().ok_or_else(err)?.to_owned();
            if name.len() > 512 || name.contains(['/', '\\', '\0']) {
                return Err(err());
            }
            image = Some((name, f.bytes().await.map_err(|_| err())?))
        } else {
            if fields.len() > 16 || f.file_name().is_some() {
                return Err(err());
            }
            let val = f.text().await.map_err(|_| err())?;
            if val.len() > 1024 {
                return Err(err());
            }
            fields.insert(k, val);
        }
    }
    if search {
        required_search_parts(image.is_some(), &fields)?;
    }
    let (name, bytes) = image.ok_or_else(err)?;
    Ok(File {
        name,
        bytes,
        fields,
    })
}
pub async fn heavy<F, T>(job: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    let permit = tokio::time::timeout(std::time::Duration::from_millis(850), HEAVY.acquire())
        .await
        .map_err(|_| fail(429, "잠시 후 다시 시도해주세요"))?
        .map_err(|_| fail(503, "image service unavailable"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .map_err(|_| fail(500, "image processing failed"))?
}
pub fn decode(bytes: &[u8], max: u32) -> Result<(image::DynamicImage, image::ImageFormat)> {
    use image::{ImageFormat::*, ImageReader};
    let bad = || fail(422, "유효하지 않은 이미지 파일입니다");
    let format = image::guess_format(bytes).map_err(|_| bad())?;
    if !matches!(format, Jpeg | Png | WebP) {
        return Err(bad());
    }
    let read = || ImageReader::with_format(Cursor::new(bytes), format);
    let (w, h) = read().into_dimensions().map_err(|_| bad())?;
    if w > max || h > max {
        return Err(fail(
            422,
            &format!("이미지 크기가 너무 큽니다 (최대 {max}x{max})"),
        ));
    }
    let mut reader = read();
    let mut limit = image::Limits::default();
    limit.max_image_width = Some(max);
    limit.max_image_height = Some(max);
    limit.max_alloc = Some(192 << 20);
    reader.limits(limit);
    Ok((reader.decode().map_err(|_| bad())?, format))
}
fn canonical(bytes: Bytes) -> Result<(Vec<u8>, &'static str)> {
    let (im, fmt) = decode(&bytes, 4000)?;
    let mut out = Cursor::new(Vec::new());
    let err = || fail(422, "이미지를 안전하게 처리할 수 없습니다.");
    use image::ImageFormat::*;
    if fmt == Jpeg {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
            .encode_image(&im.to_rgb8())
            .map_err(|_| err())?
    } else {
        im.write_to(&mut out, fmt).map_err(|_| err())?
    }
    Ok((
        out.into_inner(),
        match fmt {
            Jpeg => "jpg",
            WebP => "webp",
            _ => "png",
        },
    ))
}
pub fn owned(name: &str) -> bool {
    name.split_once('.').is_some_and(|(id, ext)| {
        id.len() == 32
            && id.bytes().all(|x| x.is_ascii_hexdigit())
            && matches!(ext, "png" | "jpg" | "webp")
    })
}
async fn screenshot(c: &mut Ctx, body: &Bytes) -> Result<Response> {
    let id = c.id("record_id")?;
    let dir = deployment::screens();
    if c.method == Method::GET {
        let missing = || fail(404, "스크린샷을 찾을 수 없습니다");
        let row=c.db.query_opt("select r.screenshot_path,r.user_id=$2 or (u.show_screenshot and (r.visibility='public' or r.visibility='group' and exists(select 1 from group_members a join group_members b using(group_id) where a.user_id=$2 and b.user_id=r.user_id))) from records r left join users u on u.id=r.user_id where r.id=$1",&[&id,&c.uid]).await?.ok_or_else(missing)?;
        let name = row
            .get::<_, Option<String>>(0)
            .filter(|v| !v.is_empty())
            .ok_or_else(missing)?;
        if row.get::<_, Option<bool>>(1) != Some(true) {
            return Err(fail(403, "공유되지 않은 스크린샷입니다"));
        }
        if !owned(&name) {
            return Err(missing());
        }
        let file = dir.join(&name);
        if fs::symlink_metadata(&file)
            .await
            .map_or(true, |m| !m.is_file() || m.len() > 80 << 20)
        {
            return Err(fail(404, "스크린샷 파일이 존재하지 않습니다"));
        }
        let bytes = fs::read(file).await.map_err(|_| missing())?;
        return Ok((
            [
                ("cache-control", "private, no-store"),
                ("vary", "Cookie"),
                (
                    "content-type",
                    if name.ends_with(".jpg") {
                        "image/jpeg"
                    } else if name.ends_with(".webp") {
                        "image/webp"
                    } else {
                        "image/png"
                    },
                ),
            ],
            bytes,
        )
            .into_response());
    }
    c.limit(30, 3600, false).await?;
    let uid = c.uid()?;
    let f = form(c, body).await?;
    let absent = || fail(404, "기록을 찾을 수 없습니다");
    let deny = || fail(403, "본인의 기록만 수정할 수 있습니다");
    if c.db
        .query_opt("select user_id from records where id=$1", &[&id])
        .await?
        .ok_or_else(absent)?
        .get::<_, Option<i32>>(0)
        != Some(uid)
    {
        return Err(deny());
    }
    let ext = f
        .name
        .rsplit_once('.')
        .map(|p| p.1)
        .unwrap_or("")
        .to_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err(fail(
            422,
            &format!("지원하지 않는 이미지 형식입니다: {ext}"),
        ));
    }
    if f.bytes.len() > 10 << 20 {
        return Err(fail(413, "파일 용량이 너무 큽니다 (최대 10MB)"));
    }
    let (bytes, format) = heavy(move || canonical(f.bytes)).await?;
    let name = format!("{:032x}.{format}", rand::random::<u128>());
    let tx = c.db.transaction().await?;
    tx.query_one("select pg_advisory_xact_lock(2103,$1)", &[&uid])
        .await?;
    let prev = tx
        .query_opt(
            "select screenshot_path from records where id=$1 and user_id=$2 for update",
            &[&id, &uid],
        )
        .await?
        .ok_or_else(deny)?
        .get::<_, Option<String>>(0);
    if tx
        .query_opt(
            "select id from records where user_id=$1 and screenshot_filename=$2 and id<>$3 limit 1",
            &[&uid, &f.name, &id],
        )
        .await?
        .is_some()
    {
        return Err(fail(
            409,
            &format!("이미 등록한 스크린샷입니다: {}", f.name),
        ));
    }
    tx.execute(
        "update records set screenshot_filename=$1,screenshot_path=$2 where id=$3",
        &[&f.name, &name, &id],
    )
    .await?;
    let disk = |_| fail(503, "image storage unavailable");
    fs::create_dir_all(&dir).await.map_err(disk)?;
    let file = dir.join(&name);
    fs::write(&file, bytes).await.map_err(disk)?;
    tx.commit().await?;
    if let Some(old) = prev.filter(|s| owned(s)) {
        let _ = fs::remove_file(dir.join(old)).await;
    }
    Ok(ok(json!({"ok":true,"screenshot_path":name})))
}
fn video_id(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    let key = match u.host_str()? {
        "youtu.be" => u
            .path()
            .trim_start_matches('/')
            .split('/')
            .next()?
            .to_owned(),
        "www.youtube.com" | "m.youtube.com" | "youtube.com" if u.path() == "/watch" => {
            u.query_pairs().find(|(k, _)| k == "v")?.1.into_owned()
        }
        _ => return None,
    };
    (key.len() == 11
        && key
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_')))
    .then_some(key)
}
async fn title(id: &str) -> Option<String> {
    if !deployment::DEPLOY && env::var("TRIAL_VIDEO").as_deref() != Ok("fixture") {
        return None;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let url = format!("https://www.youtube.com/watch?v={id}");
    let r = client
        .get(if deployment::DEPLOY {
            "https://www.youtube.com/oembed"
        } else {
            "http://127.0.0.1:5324/oembed"
        })
        .query(&[("url", url.as_str()), ("format", "json")]);
    let data = oauth::get_json(r, "video").await.ok()?;
    let s = data["title"].as_str()?.trim();
    (!s.is_empty()).then(|| s.chars().take(200).collect())
}
fn invalid() -> Fault {
    fail(422, "Invalid input")
}
fn speed(b: &V) -> Result<&str> {
    match b.get("speed").map(V::as_str).unwrap_or(Some("ultra")) {
        Some(s @ ("ultra" | "normal" | "fast")) => Ok(s),
        _ => Err(invalid()),
    }
}
fn field<'a>(b: &'a V, key: &str, max: usize) -> Result<Option<&'a str>> {
    if b[key].is_null() {
        return Ok(None);
    }
    b[key]
        .as_str()
        .filter(|v| v.chars().count() <= max)
        .map(Some)
        .ok_or_else(invalid)
}
fn percent(b: &V) -> Result<Option<f64>> {
    if b["judgment_percent"].is_null() {
        return Ok(None);
    }
    b["judgment_percent"]
        .as_f64()
        .filter(|x| (0.0..=99.0).contains(x))
        .map(Some)
        .ok_or_else(invalid)
}
async fn manual(c: &mut Ctx) -> Result<Response> {
    use futures_util::{StreamExt, stream};
    let uid = c.uid()?;
    c.limit(10, 60, false).await?;
    c.limit(60, 3600, false).await?;
    let user =
        c.db.query_opt(
            "select nickname,default_visibility from users where id=$1",
            &[&uid],
        )
        .await?
        .ok_or_else(|| fail(403, "로그인이 필요합니다"))?;
    let name = user
        .get::<_, Option<String>>(0)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| fail(422, "닉네임을 먼저 설정해주세요"))?;
    let vis = user
        .get::<_, Option<String>>(1)
        .unwrap_or_else(|| "public".into());
    let entries = c.b.get("entries").cloned().unwrap_or(json!([]));
    let items = entries
        .as_array()
        .filter(|a| a.len() <= 2000)
        .ok_or_else(invalid)?;
    let mut work = vec![];
    let mut ids = HashSet::new();
    for b in items {
        let id = b["song_id"]
            .as_i64()
            .filter(|v| (1..=i32::MAX as i64).contains(v))
            .ok_or_else(invalid)? as i32;
        let pct = percent(b)?;
        let url = field(b, "youtube_url", 300)?
            .map(str::trim)
            .filter(|u| !u.is_empty() && pct.is_some());
        if let Some(k) = url.and_then(video_id) {
            ids.insert(k);
        }
        work.push((id, speed(b)?, pct, url));
    }
    let titles: HashMap<String, String> = stream::iter(ids)
        .map(|k| async move { title(&k).await.map(|t| (k, t)) })
        .buffer_unordered(4)
        .filter_map(|v| async { v })
        .collect()
        .await;
    let mut wrong = vec![];
    for &(id, _, _, url) in &work {
        if url.is_some()
            && !url
                .and_then(video_id)
                .is_some_and(|k| titles.contains_key(&k))
        {
            let mut row = c
                .values(
                    "select name song_title,artist from songs where id=$1",
                    &[&id],
                )
                .await?
                .pop()
                .unwrap_or(json!({"song_title":"","artist":""}));
            row["song_id"] = json!(id);
            row["url"] = json!(url);
            wrong.push(row);
        }
    }
    if !wrong.is_empty() {
        return Err(Fault(
            422,
            json!({"detail":{"code":"invalid_youtube_urls","invalid":wrong}}),
        ));
    }
    let (mut add, mut update, mut del) = (0, 0, 0);
    let tx = c.db.transaction().await?;
    tx.query_one("select pg_advisory_xact_lock(2104,$1)", &[&uid])
        .await?;
    for (id, s, pct, url) in work {
        let title = url.and_then(video_id).and_then(|k| titles.get(&k));
        let mut old:Vec<i32>=tx.query("select id::int from records where user_id=$1 and song_id=$2 and speed=$3 and is_manual=true order by created_at desc for update",&[&uid,&id,&s]).await?.iter().map(|r|r.get(0)).collect();
        if let Some(jp) = pct {
            if tx
                .query_opt(
                    "select 1 from songs where id=$1 and is_removed is not true",
                    &[&id],
                )
                .await?
                .is_none()
            {
                return Err(fail(404, "Song not found"));
            }
            if old.is_empty() {
                tx.execute("insert into records(song_id,user_id,nickname,judgment_percent,visibility,is_manual,youtube_url,youtube_title,speed) values($1,$2,$3,$4::float8,$5,true,$6,$7,$8)",&[&id,&uid,&name,&jp,&vis,&url,&title,&s]).await?;
                add += 1
            } else {
                tx.execute("update records set judgment_percent=$1::float8,visibility=$2,nickname=$3,youtube_url=$4,youtube_title=$5,created_at=now() where id=$6",&[&jp,&vis,&name,&url,&title,&old.remove(0)]).await?;
                update += 1
            }
        } else {
            del += old.len()
        }
        if !old.is_empty() {
            tx.execute("delete from records where id=any($1::int[])", &[&old])
                .await?;
        }
    }
    tx.commit().await?;
    Ok(ok(
        json!({"ok":true,"inserted":add,"updated":update,"deleted":del}),
    ))
}
pub async fn run(c: &mut Ctx, body: &Bytes) -> Result<Response> {
    if c.route.ends_with("/screenshot") {
        return screenshot(c, body).await;
    }
    if c.route.ends_with("/manual") {
        return tokio::time::timeout(Duration::from_secs(20), manual(c))
            .await
            .map_err(|_| {
                fail(
                    504,
                    "영상 확인 시간이 초과됐습니다. 항목을 나누어 다시 시도해주세요.",
                )
            })?;
    }
    let pm = c.route.contains("pmang");
    let video = c.route.ends_with("play-videos");
    let sid = c.id("song_id")?;
    c.limit(20, 3600, true).await?;
    let b = &c.b;
    let jp = percent(b)?;
    if !pm && !video && jp.is_some() && c.uid.is_none() {
        return Err(fail(401, "판정 기록 등록에는 로그인이 필요합니다"));
    }
    let user = c
        .values(
            "select nickname,default_visibility from users where id=$1",
            &[&c.uid],
        )
        .await?
        .pop();
    let mut name = field(b, "nickname", 30)?
        .filter(|x| !x.is_empty())
        .ok_or_else(invalid)?
        .trim();
    if let Some(u) = &user {
        if !pm && !video || name.is_empty() {
            name = u["nickname"].as_str().unwrap_or("").trim()
        }
    }
    if name.is_empty() {
        return Err(fail(422, "닉네임을 입력해주세요"));
    }
    let vis = user
        .as_ref()
        .and_then(|u| u["default_visibility"].as_str())
        .unwrap_or("public");
    let url = field(b, "youtube_url", if video { 500 } else { 300 })?;
    let title = if let Some(u) = url.filter(|s| !s.is_empty()) {
        let key=video_id(u).ok_or_else(||fail(422,if c.cn(){"YouTube 주소 형식이 올바르지 않습니다"}else{"YouTube 주소 형식이 올바르지 않습니다 (https://youtu.be/<id> 또는 https://www.youtube.com/watch?v=<id>)"}))?;
        Some(title(&key).await.ok_or_else(|| {
            fail(
                422,
                if c.cn() {
                    "비공개 영상은 등록할 수 없습니다"
                } else {
                    "비공개 영상은 등록할 수 없습니다."
                },
            )
        })?)
    } else {
        if pm || video {
            return Err(fail(422, "YouTube 영상 URL은 필수입니다"));
        }
        None
    };
    actions::exists(c, sid, pm).await?;
    let anon = field(b, "anon_id", 64)?;
    let memo = field(b, "memo", 500)?;
    let desc = field(b, "description", 2000)?;
    let mut value = json!({"nickname":name,"youtube_url":url,"youtube_title":title});
    let row = if video {
        value["description"] = json!(desc);
        if c.cn() {
            c.db.query_one("insert into xyx_play_videos(song_id,user_id,nickname,youtube_url,youtube_title,description) values($1,$2,$3,$4,$5,$6) returning id::int,to_json(created_at)",&[&sid,&c.uid,&name,&url,&title,&desc]).await?
        } else {
            value["youtube_title"] = V::Null;
            value["source"] = json!("achievement");
            c.db.query_one("insert into achievements(song_id,nickname,youtube_url,description) values($1,$2,$3,$4) returning id::int,to_json(created_at)",&[&sid,&name,&url,&desc]).await?
        }
    } else {
        value["memo"] = json!(memo);
        value["is_mine"] = json!(c.uid.is_some());
        if pm {
            c.db.query_one("insert into pmang_achievements(song_id,user_id,anon_id,nickname,youtube_url,youtube_title,memo,memo_public,visibility,is_play_video) values($1,$2,$3,$4,$5,$6,$7,true,'public',true) returning id::int,to_json(created_at)",&[&sid,&c.uid,&anon,&name,&url,&title,&memo]).await?
        } else {
            let int = |k: &str, max: i64| -> Result<Option<i32>> {
                if b[k].is_null() {
                    Ok(None)
                } else {
                    b[k].as_i64()
                        .filter(|v| (0..=max).contains(v))
                        .map(|v| Some(v as i32))
                        .ok_or_else(invalid)
                }
            };
            let score = int("score", 99999999)?;
            let combo = int("combo", 999999)?;
            if let Some(n) = combo {
                if c.db
                    .query_one("select combo::int from songs where id=$1", &[&sid])
                    .await?
                    .get::<_, Option<i32>>(0)
                    .is_some_and(|v| n > v)
                {
                    return Err(fail(422, "콤보가 곡의 최대값을 초과합니다"));
                }
            }
            let show = b["memo_public"] == true;
            let play = b["register_as_play_video"] == true && title.is_some();
            let s = speed(b)?;
            value.as_object_mut().unwrap().extend(json!({"score":score,"judgment_percent":jp,"combo":combo,"memo_public":show,"visibility":vis,"is_manual":false,"speed":s,"screenshot_url":null,"owner_show_screenshot":false}).as_object().unwrap().clone());
            c.db.query_one("insert into records(song_id,user_id,anon_id,nickname,score,judgment_percent,combo,youtube_url,youtube_title,memo,memo_public,visibility,is_play_video,speed) values($1,$2,$3,$4,$5,$6::float8,$7,$8,$9,$10,$11,$12,$13,$14) returning id::int,to_json(created_at)",&[&sid,&c.uid,&anon,&name,&score,&jp,&combo,&url,&title,&memo,&show,&vis,&play,&s]).await?
        }
    };
    value["id"] = json!(row.get::<_, i32>(0));
    value["created_at"] = row.get(1);
    Ok((StatusCode::CREATED, Json(value)).into_response())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_search_parts_follow_form_order() {
        let mut fields = Map::new();
        let Fault(code, value) = required_search_parts(true, &fields).unwrap_err();
        assert_eq!(code, 422);
        assert_eq!(value["detail"], json!([
            {"type":"missing","loc":["body","sex"],"msg":"Field required","input":null},
            {"type":"missing","loc":["body","slot"],"msg":"Field required","input":null}
        ]));
        fields.insert("sex".into(), "female".into());
        fields.insert("slot".into(), String::new());
        let Fault(_, value) = required_search_parts(false, &fields).unwrap_err();
        assert_eq!(value["detail"][0]["loc"][1], "image");
        assert_eq!(value["detail"][1]["loc"][1], "slot");
        fields.insert("slot".into(), "top".into());
        assert!(required_search_parts(true, &fields).is_ok());
    }

    #[test]
    fn confined() {
        for v in ["../x.png", "C:/x.png", "abc.jpg", "/tmp/foo.exe"] {
            assert!(!owned(v))
        }
    }
    #[test]
    fn video_allowlist() {
        assert_eq!(
            video_id("https://youtu.be/fixture_123").as_deref(),
            Some("fixture_123")
        );
        for u in [
            "https://youtu.be.local/fixture_123",
            "http://youtu.be/fixture_123",
            "https://localhost/watch?v=fixture_123",
            "https://a@youtu.be/fixture_123",
        ] {
            assert_eq!(video_id(u), None)
        }
    }
}

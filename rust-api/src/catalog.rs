use super::*;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
macro_rules! catalog_fields {
    ($($field:ident: $ty:ty),+ $(,)?) => {
        #[derive(Serialize)]
        struct Song { $($field: $ty),+ }

        #[derive(Serialize)]
        struct Columns<'a> { $($field: Vec<&'a $ty>),+ }

        impl Catalog {
            fn columns(&self) -> Columns<'_> {
                Columns { $($field: self.rows.iter().map(|s| &s.$field).collect()),+ }
            }
        }
    };
}

catalog_fields! {
 id:i64, name:String, korea_name:String, xyx_name:String, artist:String, is_ai:bool,
 level:f64, bpm:f64, real_bpm:Option<f64>, combo:i64, combo_warning:bool, time:String,
 youtube_url:String, is_new:bool, file_order:i64, play_count:i64, youtube_view_count:i64,
 youtube_view_count_only:bool, favorite_count:i64, is_change:bool, image:Option<String>,
 user_level_avg:Option<f64>, user_level_votes:i64, aliases:Vec<String>,artist_aliases:Vec<String>,
 same_music_group_id:Option<i64>,is_removed:bool,
}

#[derive(Serialize)]
struct Compact<'a> {
    columns: Columns<'a>,
}

pub struct Catalog {
    rows: Vec<Song>,
}

fn stripped(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

pub fn int(r: &Row, i: usize) -> Option<i64> {
    use tokio_postgres::types::Type;
    match *r.columns()[i].type_() {
        Type::INT2 => r.get::<_, Option<i16>>(i).map(i64::from),
        Type::INT4 => r.get::<_, Option<i32>>(i).map(i64::from),
        _ => r.get(i),
    }
}
fn text(r: &Row, i: usize) -> String {
    r.get::<_, Option<String>>(i).unwrap_or_default()
}
fn aliases(r: &Row, i: usize) -> Vec<String> {
    r.get::<_, Option<Vec<Option<String>>>>(i)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect()
}
fn dedup(first: &str, exclude: &str, v: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    seen.insert(stripped(exclude).to_owned());
    std::iter::once(first.to_owned())
        .chain(v)
        .map(|a| stripped(&a).to_owned())
        .filter(|a| !a.is_empty() && seen.insert(a.clone()))
        .collect()
}
pub fn picture(s: String, cn: bool, removed: bool) -> Option<String> {
    if !cn {
        return (!s.is_empty()).then_some(s);
    }
    let path = s.trim().replace('\\', "/");
    if path.is_empty() {
        return None;
    }
    if path.starts_with("rnr_image/") {
        let alt = format!("xyx/{path}");
        if removed
            && !path.split('/').any(|a| matches!(a, "." | ".."))
            && !std::path::Path::new(&alt).exists()
            && std::path::Path::new(&path).exists()
        {
            return Some(path);
        }
        return Some(alt);
    }
    Some(path)
}
pub fn video_id(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_owned();
    if s.is_empty() {
        return None;
    }
    if !s.contains("://") {
        s = format!("https://{s}")
    }
    let u = url::Url::parse(&s).ok()?;
    let host = u.host_str()?;
    let mut parts = u.path().split('/').filter(|s| !s.is_empty());
    let id = if matches!(host, "youtu.be" | "www.youtu.be") {
        parts.next()?.to_owned()
    } else if host == "youtube.com" || host.ends_with(".youtube.com") {
        if u.path().trim_end_matches('/') == "/watch" {
            u.query_pairs()
                .find(|(k, v)| k == "v" && !v.is_empty())?
                .1
                .into_owned()
        } else if matches!(parts.next()?, "embed" | "shorts" | "live") {
            parts.next()?.to_owned()
        } else {
            return None;
        }
    } else {
        return None;
    };
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(id)
}
pub fn special(ch: &str) -> bool {
    matches!(ch, "UCAR5Euqj20YJ1R3joEorAxA" | "UCvdDuPYST8jUgmXDeTGRWBQ")
}
fn normalize(a: &str) -> String {
    stripped(a).nfkc().collect::<String>().to_lowercase()
}
pub fn round(x: f64) -> f64 {
    format!("{x:.2}").parse().unwrap_or(x)
}
fn ser<T: Serialize>(v: &T) -> Result<Bytes> {
    serde_json::to_vec(v)
        .map(Bytes::from)
        .map_err(|_| fail(500, "encoding error"))
}
async fn build(
    c: &Ctx,
    history: bool,
    removed: bool,
    admin: bool,
    meta: bool,
    epoch: u64,
    artists: HashSet<String>,
    sql_ms: &mut f64,
) -> Result<Cached> {
    let cn = c.cn();
    let p = c.prefix();
    if meta {
        let count=c.db.query_one(&format!("SELECT COUNT(*), COUNT(*) FILTER (WHERE stat IS TRUE), COUNT(*) FILTER (WHERE change_bpm <> ''), COALESCE(FLOOR(MIN(bpm))::int, 0), COALESCE(CEIL(MAX(bpm))::int, 300), COALESCE(MIN(level)::float, 0.5), COALESCE(MAX(level)::float, 12.0) FROM {p}songs WHERE is_removed IS NOT TRUE"),&[]).await?;
        let played:i64=c.db.query_one(&format!("SELECT COUNT(*) FROM (SELECT DISTINCT s.name,s.artist FROM {p}songs s WHERE s.is_removed IS NOT TRUE AND EXISTS (SELECT 1 FROM {p}play_logs pl WHERE pl.song_id=s.id)) played"),&[]).await?.get(0);
        let artists:Vec<_>=c.db.query(&format!("SELECT artist FROM {p}songs WHERE artist <> '' AND is_removed IS NOT TRUE GROUP BY artist ORDER BY COUNT(*) DESC LIMIT 20"),&[]).await?.iter().map(|r|text(r,0)).collect();
        let v = json!({"total_count":int(&count,0),"new_count":int(&count,1),"change_count":int(&count,2),"played_count":played,"bpm_min":int(&count,3),"bpm_max":int(&count,4),"level_min":count.get::<_,f64>(5),"level_max":count.get::<_,f64>(6),"top_artists":artists});
        return Ok(Cached {
            snapshot: String::new(),
            epoch,
            at: Instant::now(),
            plain: Some(ser(&v)?),
            columns: None,
            rows: None,
            artists: HashSet::new(),
        });
    }
    let sql_start = Instant::now();
    let sql = match (cn, removed) {
        (true, true) => include_str!("../sql/cn_hidden.sql"),
        (true, false) => include_str!("../sql/cn.sql"),
        (false, true) => include_str!("../sql/kr_hidden.sql"),
        (false, false) => include_str!("../sql/kr.sql"),
    };
    let opt = if cn { removed || admin } else { history };
    let rows = if removed && !cn {
        c.db.query(sql, &[]).await?
    } else {
        c.db.query(sql, &[&opt]).await?
    };
    let scope = if removed {
        format!(" WHERE song_id IN (SELECT id FROM {p}songs WHERE is_removed IS TRUE) ")
    } else {
        String::new()
    };
    let plays: HashMap<i64, i64> =
        c.db.query(
            &format!("SELECT song_id,COUNT(*) FROM {p}play_logs{scope} GROUP BY song_id"),
            &[],
        )
        .await?
        .iter()
        .map(|r| (int(r, 0).unwrap_or_default(), r.get(1)))
        .collect();
    let videos:HashMap<_,_>=c.db.query("SELECT DISTINCT ON (video_id) video_id, youtube_view_count::bigint, channel_id FROM youtube_channel_videos ORDER BY video_id,view_count_updated_at DESC NULLS LAST",&[]).await?.iter().map(|r|(text(r,0),(int(r,1).unwrap_or_default(),special(&text(r,2))))).collect();
    *sql_ms = sql_start.elapsed().as_secs_f64() * 1e3;
    let mut totals = HashMap::<_, i64>::new();
    for r in &rows {
        if r.get::<_, bool>(18) == removed {
            *totals.entry((text(r, 1), text(r, 2))).or_default() += plays
                .get(&int(r, 0).unwrap_or_default())
                .copied()
                .unwrap_or_default();
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let name = text(r, 1);
        let artist = text(r, 2);
        let counterpart = text(r, 14);
        let a = aliases(r, 15);
        let aa = aliases(r, 16);
        let youtube_url = text(r, 10);
        let (youtube_view_count, youtube_view_count_only) = video_id(&youtube_url)
            .and_then(|id| videos.get(&id).copied())
            .unwrap_or_default();
        let play_count = totals
            .get(&(name.clone(), artist.clone()))
            .copied()
            .unwrap_or_default();
        out.push(Song {
            id: int(r, 0).unwrap_or_default(),
            name,
            korea_name: if cn {
                counterpart.clone()
            } else {
                String::new()
            },
            xyx_name: if cn {
                String::new()
            } else {
                counterpart.clone()
            },
            is_ai: artists.contains(&normalize(&artist)),
            level: r.get::<_, Option<f64>>(3).unwrap_or_default(),
            bpm: r.get::<_, Option<f64>>(4).unwrap_or_default(),
            real_bpm: r.get(5),
            combo: int(r, 6).unwrap_or_default(),
            combo_warning: r.get::<_, Option<bool>>(7).unwrap_or_default(),
            time: text(r, 8),
            youtube_url,
            is_new: r.get::<_, Option<bool>>(11).unwrap_or_default(),
            file_order: int(r, 12).unwrap_or_default(),
            play_count,
            youtube_view_count,
            youtube_view_count_only,
            favorite_count: int(r, 21).unwrap_or_default(),
            is_change: r.get::<_, Option<bool>>(9).unwrap_or_default(),
            image: picture(text(r, 13), cn, removed),
            user_level_avg: r.get::<_, Option<f64>>(19).map(round),
            user_level_votes: int(r, 20).unwrap_or_default(),
            aliases: if cn { dedup(&counterpart, "", a) } else { a },
            artist_aliases: if cn { dedup("", &artist, aa) } else { aa },
            artist,
            same_music_group_id: int(r, 17),
            is_removed: r.get(18),
        })
    }
    let cat = Catalog { rows: out };
    Ok(Cached {
        snapshot: String::new(),
        epoch,
        at: Instant::now(),
        plain: None,
        columns: None,
        rows: Some(cat),
        artists,
    })
}
pub async fn list(c: &Ctx) -> Result<Response> {
    let start = Instant::now();
    let removed = c.route.ends_with("/removed");
    let meta = c.route.ends_with("/meta");
    if removed {
        c.check().await?
    }
    let admin = c.cn() && !meta && c.admin().await?;
    let history = if c.cn() || removed || meta {
        false
    } else {
        match c
            .q
            .get("include_removed")
            .map(|v| v.to_lowercase())
            .as_deref()
        {
            Some("true" | "1" | "yes" | "t" | "y" | "on") => true,
            None | Some("false" | "0" | "no" | "f" | "n" | "off") => false,
            _ => return Err(fail(422, "Invalid boolean")),
        }
    };
    let compact = !meta
        && header(&c.h, "accept")
            .trim()
            .eq_ignore_ascii_case("application/json; format=columns");
    let data = |entry: &mut Cached| -> Result<Bytes> {
        if let Some(cat) = entry.rows.as_ref() {
            if compact && entry.columns.is_none() {
                entry.columns = Some(if cat.rows.is_empty() {
                    ser(&json!({"columns":{}}))?
                } else {
                    ser(&Compact {
                        columns: cat.columns(),
                    })?
                })
            }
            if !compact && entry.plain.is_none() {
                entry.plain = Some(ser(&cat.rows)?)
            }
            if entry.plain.is_some() && entry.columns.is_some() {
                entry.rows = None
            }
        }
        if compact {
            entry.columns.clone()
        } else {
            entry.plain.clone()
        }
        .ok_or_else(|| fail(500, "encoding error"))
    };
    let mut sql_ms = 0.0;
    let artists: HashSet<_> = if meta {
        HashSet::new()
    } else {
        c.db.query("SELECT artist_name FROM ai_artists", &[])
            .await?
            .iter()
            .map(|r| normalize(&text(r, 0)))
            .collect()
    };
    let (body, hit) = if admin || removed {
        (
            data(&mut build(c, history, removed, admin, meta, 0, artists, &mut sql_ms).await?)?,
            false,
        )
    } else {
        let key = if meta {
            3 + usize::from(c.cn())
        } else if c.cn() {
            2
        } else {
            usize::from(history)
        };
        let mut cached = c.s.cache[key].lock().await;
        let epoch = c.s.epoch.load(Ordering::Acquire);
        let snapshot: String =
            c.db.query_one("SELECT pg_current_snapshot()::text", &[])
                .await?
                .get(0);
        if let Some(entry) = cached.as_mut().filter(|e| {
            e.snapshot == snapshot
                && e.epoch == epoch
                && e.at.elapsed().as_secs() < 8
                && e.artists == artists
        }) {
            (data(entry)?, true)
        } else {
            let mut entry =
                build(c, history, false, false, meta, epoch, artists, &mut sql_ms).await?;
            let d = data(&mut entry)?;
            entry.snapshot = snapshot;
            *cached = Some(entry);
            (d, false)
        }
    };
    let mut r = body.into_response();
    let h = r.headers_mut();
    h.insert(
        "content-type",
        HeaderValue::from_static(if compact {
            "application/json; format=columns"
        } else {
            "application/json"
        }),
    );
    h.insert(
        "cache-control",
        HeaderValue::from_static("private, no-store"),
    );
    if !meta {
        h.insert("vary", HeaderValue::from_static("Accept"));
        h.insert(
            "server-timing",
            HeaderValue::try_from(format!(
                "catalog;dur={:.2}, cache;desc={}, sql;dur={sql_ms:.3}",
                start.elapsed().as_secs_f64() * 1000.,
                if hit { "hit" } else { "miss" }
            ))
            .unwrap(),
        );
    }
    Ok(r)
}
fn pm_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !('\u{1c}'..='\u{1f}').contains(c))
        .collect()
}
#[derive(Serialize)]
struct Pmang {
    id: Option<i64>,
    name: String,
    artist: String,
    level: Option<i64>,
    bpm: f64,
    bpm_max: Option<f64>,
    bpm_display: Option<String>,
    combo: i64,
    image: Option<String>,
    game_index: Option<i64>,
    youtube_url: Option<String>,
    matched_song_id: Option<i64>,
    favorite_count: Option<i64>,
    aliases: Vec<String>,
}
pub async fn pmang(c: &Ctx) -> Result<Response> {
    let start = Instant::now();
    let rows = c.db.query(include_str!("../sql/pmang0.sql"), &[]).await?;
    let matches = c.db.query(include_str!("../sql/pmang1.sql"), &[]).await?;
    let sql = start.elapsed().as_secs_f64() * 1000.;
    let mut exact = HashMap::with_capacity(matches.len());
    let mut alt = HashMap::with_capacity(matches.len());
    for s in &matches {
        let a = pm_key(&text(s, 2));
        if a.is_empty() {
            continue;
        }
        let n = pm_key(&text(s, 1));
        if !n.is_empty() {
            exact.entry((n, a.clone())).or_insert(s);
        }
        for alias in aliases(s, 4) {
            let key = pm_key(&alias);
            if !key.is_empty() {
                alt.entry((key, a.clone())).or_insert(s);
            }
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let name = text(r, 1);
        let artist = text(r, 2);
        let k = (pm_key(&name), pm_key(&artist));
        let matched = exact.get(&k).or_else(|| alt.get(&k)).copied();
        let direct = text(r, 10);
        let media = if !stripped(&direct).is_empty() {
            Some(stripped(&direct).to_owned())
        } else {
            matched.map(|v| text(v, 3)).filter(|s| !s.is_empty())
        };
        out.push(Pmang {
            id: int(r, 0),
            name: name,
            artist: artist,
            level: int(r, 3),
            bpm: r.get::<_, Option<f64>>(4).unwrap_or_default(),
            bpm_max: r.get::<_, Option<f64>>(5),
            bpm_display: r.get::<_, Option<String>>(6).filter(|v| !v.is_empty()),
            combo: int(r, 7).unwrap_or_default(),
            image: r.get::<_, Option<String>>(8),
            game_index: int(r, 9),
            youtube_url: media,
            matched_song_id: matched.and_then(|s| int(s, 0)),
            favorite_count: int(r, 11),
            aliases: matched.map(|s| aliases(s, 4)).unwrap_or_default(),
        })
    }
    let mut response = Json(out).into_response();
    response.headers_mut().insert(
        "server-timing",
        HeaderValue::try_from(format!("sql;dur={sql:.3}")).unwrap(),
    );
    Ok(response)
}
fn timeline(raw: &str, base: f64) -> Vec<V> {
    let mut points = Vec::new();
    for part in raw.split('|') {
        if let Some((f, b)) = part.split_once(':')
            && let (Ok(frame), Ok(bpm)) = (f.trim().parse::<i64>(), b.trim().parse::<f64>())
            && bpm.is_finite()
        {
            let time = format!("{:.1}", frame as f64 / 60.0)
                .parse::<f64>()
                .unwrap_or_default();
            points.push(json!({"time":time,"bpm":bpm}))
        }
    }
    if points.is_empty() || points[0]["time"].as_f64().is_some_and(|v| v > 0.) {
        points.insert(0, json!({"time":0.0,"bpm":base}))
    }
    points
}
pub async fn detail(c: &Ctx) -> Result<Response> {
    let cn = c.cn();
    let p = c.prefix();
    let sid = c.id("song_id")?;
    let fields = if cn {
        "combo,false AS combo_warning,coalesce(korea_name,'') AS korea_name,null::date AS game_release_date,null::date AS game_delete_date"
    } else {
        "coalesce(real_combo,combo) AS combo,coalesce(real_combo>combo,false) AS combo_warning,'' AS korea_name,game_release_date,game_delete_date"
    };
    let mut obj=c.values(&format!("SELECT id,coalesce(name,'') AS name,coalesce(artist,'') AS artist,coalesce(level,0)::float AS level,coalesce(bpm,0)::float AS bpm,real_bpm::float AS real_bpm,{fields},coalesce(real_time,time,'') AS time,change_bpm,coalesce(youtube_url,'') AS youtube_url,coalesce(stat,false) AS is_new,image,coalesce(is_removed,false) AS is_removed FROM {p}songs WHERE id=$1"),&[&sid]).await?.pop().ok_or_else(||fail(404,if cn{"Song not found"}else{"곡을 찾을 수 없습니다"}))?;
    let removed = obj["is_removed"] == true;
    if removed && (cn || obj["game_release_date"].is_null() && obj["game_delete_date"].is_null()) {
        c.check().await?
    }
    let admin = c.admin().await?;
    let (server, other, from) = if cn {
        ("kr", "", "xyx")
    } else {
        ("xyx", "xyx_", "kr")
    };
    let counterpart=c.values(&format!("SELECT '{server}' AS server,x.id,coalesce(x.name,'') AS name,coalesce(x.artist,'') AS artist,coalesce(x.is_removed,false) AS is_removed FROM song_server_links l JOIN {other}songs x ON x.id=l.{server}_song_id JOIN {p}songs s ON s.id=l.{from}_song_id WHERE s.id=$1 AND l.confidence=100 AND (x.is_removed IS NOT TRUE OR $2) ORDER BY coalesce(x.is_removed,false),CASE WHEN abs(coalesce(x.level,0)::float-coalesce(s.level,0)::float)<0.0001 THEN 0 ELSE 1 END,CASE WHEN x.game_index=s.game_index THEN 0 ELSE 1 END,CASE WHEN l.match_source='user_confirmed' THEN 0 ELSE 1 END,l.updated_at DESC,x.id LIMIT 1"),&[&sid,&admin]).await?.pop().unwrap_or(V::Null);
    let counts=c.db.query_one(&format!("SELECT count(*),count(*) filter(where pl.played_at>=now()-interval '7 days') FROM {p}play_logs pl JOIN {p}songs s ON s.id=pl.song_id JOIN {p}songs src ON src.name=s.name AND src.artist=s.artist WHERE src.id=$1 AND s.is_removed IS NOT TRUE"),&[&sid]).await?;
    let media = if let Some(v) = video_id(obj["youtube_url"].as_str().unwrap_or_default()) {
        c.db.query_opt("SELECT youtube_view_count::bigint,channel_id FROM youtube_channel_videos WHERE video_id=$1 ORDER BY view_count_updated_at DESC NULLS LAST LIMIT 1",&[&v]).await?
    } else {
        None
    };
    obj["youtube_view_count"] = json!(media.as_ref().and_then(|r| int(r, 0)).unwrap_or_default());
    obj["youtube_view_count_only"] = json!(media.is_some_and(|r| special(&text(&r, 1))));
    obj["xyx_name"] = json!(if cn {
        ""
    } else {
        counterpart["name"].as_str().unwrap_or_default()
    });
    obj["counterpart"] = counterpart;
    obj["image"] = json!(picture(
        obj["image"].as_str().unwrap_or_default().to_owned(),
        cn,
        removed
    ));
    obj["play_count"] = json!(int(&counts, 0));
    obj["play_count_week"] = json!(int(&counts, 1));
    for field in ["level", "bpm", "real_bpm"] {
        if let Some(f) = obj[field].as_f64() {
            obj[field] = json!(f)
        }
    }
    let m = obj.as_object_mut().unwrap();
    m.remove("is_removed");
    let raw = m.remove("change_bpm").unwrap_or_default();
    let change = raw.as_str().unwrap_or_default();
    obj["is_change"] = json!(!change.is_empty());
    obj["bpm_timeline"] = json!(timeline(change, obj["bpm"].as_f64().unwrap_or_default()));
    Ok(ok(obj))
}
#[test]
fn frame_boundary() {
    assert_eq!(
        timeline("59:141|bad|60:121.5|61:122|120:95", 110.0)
            .iter()
            .map(|v| v["time"].as_f64().unwrap())
            .collect::<Vec<_>>(),
        vec![0., 1., 1., 1., 2.]
    );
}
#[test]
fn video_hosts() {
    assert_eq!(
        video_id("https://youtu.be/ABCDEFGHIJK"),
        Some("ABCDEFGHIJK".into())
    );
    assert!(video_id("https://youtube.com.example.org/watch?v=ABCDEFGHIJK").is_none());
}

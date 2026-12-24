use super::*;
fn norm(v: &V) -> String {
    v.as_str()
        .unwrap_or("")
        .to_lowercase()
        .split_whitespace()
        .collect()
}
fn extra(r: &V) -> V {
    json!({"youtube_candidate":true,"candidate_status":r["status"],"candidate_video_title":r["video_title"],"candidate_rank":r["rank"].as_i64().unwrap_or_default(),"candidate_score":r["score"].as_f64(),"candidate_song_count":r["song_count"].as_i64().filter(|x|*x!=0).unwrap_or(1),"candidate_created_at":r["created_at"]})
}
async fn candidates(c: &Ctx) -> Result<Response> {
    let status = c.q.get("status").map_or("pending", String::as_str);
    if !matches!(
        status,
        "approved" | "rejected" | "applied" | "pending" | "all"
    ) {
        return Err(fail(422, "Invalid status"));
    }
    let mut list = vec![];
    if c.route.contains("/pmang-") {
        let candidates = c
            .values(include_str!("../sql/candidates_p.sql"), &[&status])
            .await?;
        let mut wanted = HashSet::new();
        for candidate in &candidates {
            for v in std::iter::once(&candidate["name"])
                .chain(candidate["aliases"].as_array().into_iter().flatten())
            {
                let title = norm(v);
                if !title.is_empty() {
                    wanted.insert((title, norm(&candidate["artist"])));
                }
            }
        }
        if wanted.is_empty() {
            return Ok(ok(json!([])));
        }
        let clean = |s: &str| s.to_lowercase().split_whitespace().collect::<String>();
        let ids: Vec<i32> =
            c.db.query("select id::int,name,artist from pmang_songs", &[])
                .await?
                .iter()
                .filter_map(|r| {
                    let key = (
                        clean(r.get::<_, Option<&str>>(1).unwrap_or_default()),
                        clean(r.get::<_, Option<&str>>(2).unwrap_or_default()),
                    );
                    wanted.contains(&key).then(|| r.get(0))
                })
                .collect();
        let mut lookup: HashMap<_, Vec<V>> = HashMap::new();
        let filtered = include_str!("../sql/candidates_lookup.sql").replace(
            "ORDER BY p.game_index",
            "WHERE p.id=any($1::int[]) ORDER BY p.game_index",
        );
        for r in c.values(&filtered, &[&ids]).await? {
            if r["youtube_url"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
            {
                continue;
            }
            lookup
                .entry((norm(&r["name"]), norm(&r["artist"])))
                .or_default()
                .push(r);
        }
        let mut seen = HashSet::new();
        for a in candidates {
            for key in std::iter::once(&a["name"]).chain(a["aliases"].as_array().unwrap()) {
                let name = norm(key);
                if name.is_empty() {
                    continue;
                }
                for row in lookup
                    .get(&(name, norm(&a["artist"])))
                    .into_iter()
                    .flatten()
                {
                    if !seen.insert((a["id"].as_i64(), row["id"].as_i64())) {
                        continue;
                    }
                    let mut v = row.clone();
                    v["candidate_id"] = a["id"].clone();
                    v["youtube_url"] = a["youtube_url"].clone();
                    v["aliases"] = a["aliases"].clone();
                    v["matched_song_id"] = a["song_id"].clone();
                    v["bpm"] = json!(v["bpm"].as_f64().unwrap_or_default());
                    v["bpm_max"] = json!(v["bpm_max"].as_f64());
                    if v["bpm_display"] == "" {
                        v["bpm_display"] = V::Null
                    }
                    for k in ["level", "game_index", "combo"] {
                        if v[k].is_null() {
                            v[k] = json!(0)
                        }
                    }
                    v.as_object_mut()
                        .unwrap()
                        .extend(extra(&a).as_object().unwrap().clone());
                    list.push(v)
                }
            }
        }
    } else {
        let sql = format!(
            "select q.*,coalesce(f.cnt,0) fav,coalesce(pl.cnt,0) plays,per.avg,coalesce(per.cnt,0) votes from ({}) q left join (select song_id,count(*) cnt from user_favorites group by song_id) f using(song_id) left join (select song_id,avg(level)::float avg,count(*) cnt from perceived_difficulty group by song_id) per using(song_id) left join (select s.name,s.artist,count(*) cnt from songs s join play_logs p on s.id=p.song_id group by s.name,s.artist) pl on q.name=pl.name and q.artist=pl.artist order by q.created_at desc,q.candidate_id desc",
            include_str!("../sql/candidates.sql")
        );
        for a in c.values(&sql, &[&status]).await? {
            let media = if let Some(video) =
                catalog::video_id(a["youtube_url"].as_str().unwrap_or(""))
            {
                c.db.query_opt("select youtube_view_count::bigint,channel_id from youtube_channel_videos where video_id=$1 order by view_count_updated_at desc nulls last limit 1",&[&video]).await?
            } else {
                None
            };
            let mut v = json!({"candidate_id":a["candidate_id"],"id":a["song_id"],"name":a["name"].as_str().unwrap_or(""),"artist":a["artist"].as_str().unwrap_or(""),"level":a["level"].as_f64().unwrap_or_default(),"bpm":a["bpm"].as_f64().unwrap_or_default(),"combo":a["combo"].as_i64().unwrap_or_default(),"time":a["time"].as_str().unwrap_or(""),"youtube_url":a["youtube_url"].as_str().unwrap_or(""),"is_new":a["stat"]==true,"file_order":a["file_order"].as_i64().unwrap_or_default(),"play_count":a["plays"],"favorite_count":a["fav"],"is_change":a["change_bpm"].as_str().is_some_and(|s|!s.is_empty()),"image":a["image"].as_str().filter(|s|!s.is_empty()),"user_level_avg":a["avg"].as_f64().map(catalog::round),"user_level_votes":a["votes"],"aliases":a["aliases"],"youtube_view_count":media.as_ref().and_then(|r|catalog::int(r,0)).unwrap_or_default(),"youtube_view_count_only":media.as_ref().and_then(|r|r.get::<_,Option<&str>>(1)).is_some_and(catalog::special)});
            v.as_object_mut()
                .unwrap()
                .extend(extra(&a).as_object().unwrap().clone());
            list.push(v)
        }
    }
    Ok(ok(V::Array(list)))
}
pub async fn run(c: &Ctx) -> Result<Response> {
    if c.route == "/api/release-history" {
        let sql = format!(
            "select * from ({}) as t(day,urls,name,artist,image,video,deleted,variants)",
            include_str!("../sql/release.sql")
        );
        let mut groups = Vec::<V>::new();
        for row in c.values(&sql, &[]).await? {
            if groups
                .last()
                .is_none_or(|r| r["release_date"] != row["day"])
            {
                groups.push(json!({"release_date":row["day"],"notice_url":row["urls"][0],"notice_urls":row["urls"],"songs":[]}));
            }
            let mut variants = Vec::<V>::new();
            for entry in row["variants"].as_array().into_iter().flatten() {
                let Some(level) = entry["level"].as_f64() else {
                    continue;
                };
                if variants
                    .last()
                    .is_none_or(|v| v["level"].as_f64() != Some(level))
                {
                    variants.push(json!({"level":level,"id":entry["id"]}))
                }
            }
            let levels = variants
                .iter()
                .map(|v| v["level"].clone())
                .collect::<Vec<_>>();
            groups.last_mut().unwrap()["songs"].as_array_mut().unwrap().push(json!({"name":row["name"].as_str().unwrap_or(""),"artist":row["artist"].as_str().unwrap_or(""),"image":row["image"],"youtube_url":row["video"],"is_deleted":row["deleted"],"variants":variants,"levels":levels}));
        }
        return Ok(ok(V::Array(groups)));
    }
    c.check().await?;
    if !c.route.contains("/note-previews/") {
        return candidates(c).await;
    }
    let song = c.id("song_id")?;
    let timeline = c.route.ends_with("/timeline");
    let file = if timeline {
        "timeline.json"
    } else {
        "audio.mp3"
    };
    let path = deployment::preview().join(song.to_string()).join(file);
    let mut r = if !matches!(song, 8072 | 8734 | 38906) || !path.is_file() {
        fail(404, "미리보기 자료를 찾을 수 없습니다.").into_response()
    } else {
        use tower::ServiceExt;
        let mut req = axum::http::Request::new(axum::body::Body::empty());
        *req.headers_mut() = c.h.clone();
        *req.method_mut() = c.method.clone();
        let mut resp = tower_http::services::ServeFile::new(path)
            .oneshot(req)
            .await
            .unwrap()
            .into_response();
        resp.headers_mut().insert(
            "content-type",
            HeaderValue::from_static(if timeline {
                "application/json"
            } else {
                "audio/mpeg"
            }),
        );
        resp
    };
    for (k, v) in [
        ("cache-control", "private, no-store"),
        ("vary", "Cookie"),
        ("x-content-type-options", "nosniff"),
    ] {
        r.headers_mut().insert(k, HeaderValue::from_static(v));
    }
    Ok(r)
}

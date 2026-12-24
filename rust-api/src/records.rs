use super::*;
fn yes(x: &V) -> bool {
    x.as_str().is_some_and(|s| !s.is_empty())
}
fn float_field(row: &mut V, k: &str) {
    if let Some(x) = row[k].as_f64() {
        row[k] = json!(x)
    }
}
fn transform(mut r: V, uid: Option<i32>) -> V {
    let mine = uid.is_some_and(|id| r["user_id"] == id);
    let show = r["owner_show_screenshot"] == true;
    let video = show || mine || r["is_play_video"] == true;
    let screenshot = if (show || mine) && yes(&r["screenshot_path"]) {
        Some(format!("/api/records/{}/screenshot", r["id"]))
    } else {
        None
    };
    float_field(&mut r, "judgment_percent");
    json!({"id":r["id"],"nickname":r["nickname"].as_str().unwrap_or(""),"score":r["score"],"judgment_percent":r["judgment_percent"],"combo":r["combo"],
 "youtube_url":video.then_some(&r["youtube_url"]),"youtube_title":video.then_some(&r["youtube_title"]),"memo":(mine||r["memo_public"]==true).then_some(&r["memo"]),"memo_public":r["memo_public"]==true,"visibility":r["visibility"].as_str().unwrap_or("public"),"is_mine":mine,"is_manual":r["is_manual"]==true,"speed":r["speed"].as_str().unwrap_or("ultra"),"screenshot_url":screenshot,"owner_show_screenshot":show,"created_at":r["created_at"]})
}
pub async fn run(c: &Ctx) -> Result<Response> {
    let p = c.route.as_str();
    if p.ends_with("/screenshot-filenames") {
        let files:Vec<String>=c.db.query("SELECT screenshot_filename FROM records WHERE user_id=$1 AND screenshot_filename<>''",&[&c.uid()?]).await?.iter().map(|r|r.get(0)).collect();
        return Ok(ok(json!({"filenames":files})));
    }
    let sid = c.id("song_id")?;
    let mine = p.ends_with("/records/me");
    if mine {
        c.uid()?;
    }
    actions::exists(c, sid, false).await?;
    if p.ends_with("/play-videos") {
        let mut videos=c.values(if c.cn(){"SELECT id, nickname, youtube_url, youtube_title, description, created_at FROM xyx_play_videos WHERE song_id=$1 ORDER BY created_at DESC NULLS LAST,id DESC"}else{include_str!("../sql/get_play_videos.sql")},&[&sid]).await?;
        for v in &mut videos {
            if v["source"] == "record" {
                v["id"] = json!(-v["id"].as_i64().unwrap())
            }
            for k in ["nickname", "youtube_url", "created_at"] {
                if v[k].is_null() {
                    v[k] = json!("")
                }
            }
        }
        return Ok(ok(V::Array(videos)));
    }
    let data = if p.ends_with("/ranking") {
        let limit =
            c.q.get("limit")
                .map(|s| s.parse::<i64>())
                .transpose()
                .map_err(|_| fail(422, "Invalid limit"))?
                .unwrap_or(10);
        if !(0..=500).contains(&limit) {
            return Err(fail(422, "Invalid limit"));
        }
        c.values(include_str!("../sql/get_ranking.sql"), &[&sid, &limit])
            .await?
    } else {
        c.values(
            if mine {
                include_str!("../sql/get_my_records_for_song.sql")
            } else {
                include_str!("../sql/get_records.sql")
            },
            &[&sid, &c.uid],
        )
        .await?
    };
    Ok(ok(V::Array(
        data.into_iter().map(|r| transform(r, c.uid)).collect(),
    )))
}
pub async fn group(c: &Ctx) -> Result<Response> {
    let uid = c.uid()?;
    let gid = c.id("gid")?;
    let role = match c
        .db
        .query_opt(
            "SELECT role FROM group_members WHERE group_id=$1 and user_id=$2",
            &[&gid, &uid],
        )
        .await?
    {
        Some(row) => row.get::<_, String>(0),
        None if c.admin().await? => "admin".to_string(),
        None => return Err(fail(403, "그룹 멤버가 아닙니다")),
    };
    let p = c.route.as_str();
    if p.ends_with("/leaderboard") {
        let mut rows = c
            .values(include_str!("../sql/get_group_leaderboard.sql"), &[&gid])
            .await?;
        for row in &mut rows {
            float_field(row, "avg_jp");
        }
        return Ok(ok(V::Array(rows)));
    }
    if p.ends_with("/song-firsts") {
        return Ok(ok(V::Array(
            c.values(include_str!("../sql/get_group_song_firsts.sql"), &[&gid])
                .await?,
        )));
    }
    if p.ends_with("/feed") {
        let limit =
            c.q.get("limit")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|n| *n != 0)
                .unwrap_or(80)
                .clamp(1, 200);
        let rows = c
            .values(
                include_str!("../sql/get_group_feed.sql"),
                &[&gid, &uid, &limit],
            )
            .await?;
        let mut items = vec![];
        for mut r in rows {
            let visible = r["kind"] == "score"
                && (r["user_id"] == uid
                    || (r["owner_show"] == true
                        && (r["visibility"] == "public"
                            || r["visibility"] == "group" && r["shares_group"] == true)));
            let screenshot = if visible && yes(&r["screenshot_path"]) && !r["record_id"].is_null() {
                Some(format!("/api/records/{}/screenshot", r["record_id"]))
            } else {
                None
            };
            float_field(&mut r, "judgment_percent");
            items.push(json!({"kind":r["kind"],"at":r["at"],"user_id":r["user_id"],"nickname":r["nickname"],"role":r["role"],"song_id":r["song_id"],"song_name":r["song_name"],"judgment_percent":r["judgment_percent"],"record_id":r["record_id"],"youtube_url":(visible&&yes(&r["youtube_url"])).then_some(&r["youtube_url"]),"screenshot_url":screenshot}));
        }
        return Ok(ok(V::Array(items)));
    }
    let mut g=c.values("SELECT id,name,description,owner_id,auto_accept,join_code,code_revoked,created_at FROM groups WHERE id=$1",&[&gid]).await?.pop().ok_or_else(||fail(404,"그룹을 찾을 수 없습니다"))?;
    let staff = matches!(role.as_str(), "owner" | "manager" | "admin");
    if !staff {
        g["join_code"] = V::Null
    }
    g["my_role"] = json!(role);
    g["members"] = V::Array(
        c.values(include_str!("../sql/get_group_detail.sql"), &[&gid])
            .await?,
    );
    g["applications"] = V::Array(if staff {
        c.values(include_str!("../sql/get_group_detail1.sql"), &[&gid])
            .await?
    } else {
        vec![]
    });
    Ok(ok(g))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_record() {
        let r = json!({"user_id":2,"id":8,"visibility":"group","memo":"secret","screenshot_path":"never-expose","youtube_url":"internal"});
        for other in [None, Some(3)] {
            let out = transform(r.clone(), other);
            for k in [
                "screenshot_url",
                "memo",
                "youtube_url",
                "screenshot_path",
                "user_id",
            ] {
                assert!(out[k].is_null())
            }
        }
        assert_eq!(transform(r, Some(2))["memo"], "secret");
    }
}

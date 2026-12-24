use super::*;
pub async fn run(c: &Ctx) -> Result<Response> {
    let uid = c.uid;
    if c.route == "/api/rankings/songs" {
        let speed =
            c.q.get("speed")
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "all".to_string());
        if !matches!(speed.as_str(), "all" | "normal" | "fast" | "ultra") {
            return Err(fail(422, "지원하지 않는 속도입니다"));
        }
        let gid =
            c.q.get("group_id")
                .map(|v| v.parse::<i32>())
                .transpose()
                .map_err(|_| fail(422, "Invalid group_id"))?;
        let total =
            c.db.query(include_str!("../sql/overall.sql"), &[&speed])
                .await?;
        let group = if uid.is_some() && !total.is_empty() {
            c.db.query(include_str!("../sql/group.sql"), &[&uid, &gid, &speed])
                .await?
        } else {
            vec![]
        };
        let top = |r: &Row| {
            let owner = r.get::<_, Option<i32>>(1);
            json!({"user_id":owner,"nickname":r.get::<_,Option<String>>(2).unwrap_or_default(),"score":catalog::int(r,3),"judgment_percent":r.get::<_,f64>(4),"combo":catalog::int(r,5),"visibility":r.get::<_,&str>(6),"is_mine":uid.is_some()&&uid==owner,"speed":r.get::<_,Option<&str>>(7).unwrap_or("ultra")})
        };
        let mut groups: HashMap<_, _> =
            group.iter().map(|r| (r.get::<_, i32>(0), top(r))).collect();
        let rows=total.iter().map(|r|{let id=r.get::<_,i32>(0);json!({"song_id":id,"top":top(r),"total_records":r.get::<_,i64>(8),"group_top":groups.remove(&id)})}).collect();
        let mut r = ok(V::Array(rows));
        r.headers_mut().insert(
            "cache-control",
            HeaderValue::from_static("private, no-store"),
        );
        return Ok(r);
    }
    let missing = || fail(404, "사용자를 찾을 수 없습니다");
    if c.route.ends_with("/users") {
        let nick = c.q.get("q").map(|v| v.trim()).unwrap_or("");
        if nick.is_empty() {
            return Ok(ok(json!([])));
        }
        if nick.chars().count() > 30 {
            return Err(fail(422, "검색어가 너무 깁니다"));
        }
        let rows =
            c.db.query(
                include_str!("../sql/search.sql"),
                &[&format!("%{nick}%"), &uid],
            )
            .await?;
        return Ok(ok(V::Array(rows.iter().map(|r|json!({"user_id":r.get::<_,i32>(0),"nickname":r.get::<_,String>(1),"record_count":r.get::<_,i64>(2)})).collect())));
    }
    let lookup = c.route.ends_with("lookup");
    let row = if lookup {
        let nick = c.q.get("nickname").map(|v| v.trim()).unwrap_or("");
        if nick.is_empty() || nick.chars().count() > 30 {
            return Err(missing());
        }
        c.db.query_opt(include_str!("../sql/lookup.sql"), &[&nick, &uid])
            .await?
    } else {
        c.db.query_opt(
            "select id,nickname,searchable from users where id=$1",
            &[&c.id("user_id")?],
        )
        .await?
    }
    .ok_or_else(missing)?;
    let id: i32 = row.get(0);
    let own = uid == Some(id);
    let policy = row.get::<_, Option<&str>>(2).unwrap_or("private");
    let shared=uid.is_some()&&!own&&c.db.query_opt("select 1 from group_members a join group_members b on a.group_id=b.group_id where a.user_id=$1 and b.user_id=$2 limit 1",&[&uid,&id]).await?.is_some();
    if !own && (policy == "private" || policy == "group" && !shared) {
        return Err(if lookup {
            missing()
        } else {
            fail(
                403,
                if policy == "private" {
                    "해당 사용자의 기록은 비공개입니다"
                } else {
                    "해당 사용자의 기록은 그룹 멤버에게만 공개됩니다"
                },
            )
        });
    }
    if lookup {
        return Ok(ok(json!({"user_id":id,"nickname":row.get::<_,String>(1)})));
    }
    let mut rows=c.values("SELECT DISTINCT ON (song_id,speed) song_id,judgment_percent::float as judgment_percent,score,combo,coalesce(is_manual,false) as is_manual,coalesce(speed,'ultra') as speed FROM records WHERE user_id=$1 AND judgment_percent IS NOT NULL AND (visibility='public' OR (($2 OR $3) AND visibility='group') OR ($2 AND visibility='private')) AND ($2 OR (NOT is_manual AND screenshot_path IS NOT NULL)) ORDER BY song_id,speed,judgment_percent DESC NULLS LAST,created_at",&[&id,&own,&shared]).await?;
    for r in &mut rows {
        r["judgment_percent"] = json!(r["judgment_percent"].as_f64());
    }
    Ok(ok(V::Array(rows)))
}
pub async fn practice(c: &Ctx) -> Result<Response> {
    let id = c.id("song_id")?;
    let uid = c.uid;
    let not_found = || fail(404, "연습 구간을 찾을 수 없습니다.");
    let mut created = None;
    if c.method == Method::POST && c.route.ends_with("/recommend") {
        c.check().await?;
        let sid = c.id("section_id")?;
        c.db.query_opt("update song_practice_sections set is_recommended=true,recommended_by=$1,recommended_at=coalesce(recommended_at,now()),updated_at=now() where id=$2 and song_id=$3 returning id",&[&uid,&sid,&id]).await?.ok_or_else(not_found)?;
        created = Some(sid)
    } else if c.method == Method::DELETE {
        let viewer = c.uid()?;
        let sid = c.id("section_id")?;
        let admin = c.admin().await?;
        if c.db.execute("delete from song_practice_sections where id=$1 and song_id=$2 and (user_id=$3 or $4)",&[&sid,&id,&viewer,&admin]).await?==0{
 if c.db.query_opt("select 1 from song_practice_sections where id=$1 and song_id=$2",&[&sid,&id]).await?.is_none(){return Err(not_found())}
 return Err(fail(403,"본인의 연습 구간만 삭제할 수 있습니다."))}
        return Ok(ok(json!({"ok":true})));
    } else {
        actions::exists(c, id, false).await?;
        if c.method == Method::POST {
            c.uid()?;
            c.limit(20, 3600, true).await?;
            let start = c.b["start_seconds"].as_i64().unwrap_or(-1);
            let end = c.b["end_seconds"].as_i64().unwrap_or(-1);
            if start < 0 || end > 21600 || end <= start {
                return Err(fail(422, "종료 시간은 시작 시간보다 뒤여야 합니다."));
            }
            let desc = c.b["description"].as_str().unwrap_or_default().trim();
            if desc.is_empty() || desc.chars().count() > 200 {
                return Err(fail(422, "설명을 입력해주세요."));
            }
            created=Some(c.db.query_one("insert into song_practice_sections(song_id,user_id,start_seconds,end_seconds,description) values($1,$2,$3::int,$4::int,$5) returning id",&[&id,&uid,&(start as i32),&(end as i32),&desc]).await?.get::<_,i32>(0));
        }
    }
    let rows=c.values("select ps.id,ps.song_id,start_seconds::int,end_seconds::int,coalesce(description,'') as description,coalesce(nullif(u.nickname,''),'탈퇴한 사용자') as nickname,coalesce(is_recommended,false) as is_recommended,coalesce(user_id=$1,false) as is_mine,ps.created_at,recommended_at from song_practice_sections ps left join users u on u.id=ps.user_id where song_id=$2 and ($3::int is null or ps.id=$3) and (not $4 or ps.is_recommended) and (not $5 or user_id=$1) order by ps.is_recommended desc,start_seconds,end_seconds,ps.created_at desc,ps.id desc",&[&uid,&id,&created,&c.route.ends_with("/recommended"),&c.route.ends_with("/mine")]).await?;
    if created.is_some() {
        return Ok((
            if c.route.ends_with("/recommend") {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            },
            Json(rows.into_iter().next().ok_or_else(not_found)?),
        )
            .into_response());
    }
    Ok(ok(V::Array(rows)))
}

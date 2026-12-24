use super::*;
const SONG: &[&str] = &["bpm", "combo", "time", "record_delete", "comment_delete"];
fn field<'a>(b: &'a V, k: &str, max: usize) -> Result<&'a str> {
    b[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= max)
        .map(str::trim)
        .ok_or_else(|| {
            fail(
                422,
                if k == "title" {
                    "제목을 입력해주세요"
                } else {
                    "내용을 입력해주세요"
                },
            )
        })
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let uid = c.uid;
    let b = &c.b;
    if c.method == Method::GET {
        let arg = |k: &str| c.q.get(k).map(String::as_str);
        let status = arg("status").unwrap_or("all");
        let q = arg("q").unwrap_or("").trim().to_lowercase();
        let like = format!("%{q}%");
        if c.route.contains("/admin/") {
            c.check().await?;
            let ty = arg("type").unwrap_or("all");
            if !matches!(status, "received" | "processing" | "completed" | "all") {
                return Err(fail(422, "잘못된 status입니다"));
            }
            if ty != "all" && !SONG.contains(&ty) {
                return Err(fail(422, "잘못된 유형입니다"));
            }
            let mut result=c.values("SELECT f.id,f.song_id,s.name AS song_name,s.artist,s.level::float as level,null AS anon_id,f.type,f.body,f.status,f.created_at,f.resolved_at,f.admin_note FROM feedback f left join songs s on s.id=f.song_id where ($1='all' or f.status=$1) and ($2='all' or f.type=$2) and (lower(coalesce(s.name,'')) like $3 or lower(coalesce(s.artist,'')) like $3 or lower(f.body) like $3 or f.song_id::text like $3) order by case f.status when 'received' then 0 when 'processing' then 1 when 'completed' then 2 else 3 end,f.created_at desc limit 300",&[&status,&ty,&like]).await?;
            for r in &mut result {
                if let Some(level) = r["level"].as_f64() {
                    r["level"] = json!(level)
                }
            }
            return Ok(ok(V::Array(result)));
        }
        let tab = arg("tab").unwrap_or("bug");
        if !matches!(tab, "bug" | "feature") {
            return Err(fail(422, "tab은 bug/feature 중 하나여야 합니다"));
        }
        if !matches!(
            status,
            "all" | "open" | "in_review" | "resolved" | "rejected"
        ) {
            return Err(fail(422, "잘못된 status입니다"));
        }
        return Ok(ok(V::Array(c.values("SELECT f.id,f.tab,f.type,f.title,f.body,f.severity,f.song_id,f.song_title,f.status,f.votes,exists(select 1 from feedback_votes fv where fv.feedback_id=f.id and fv.user_id=$1) as voted,coalesce(nullif(coalesce(u.nickname,f.author_nick),''),'익명') as author,coalesce(f.user_id=$1,false) as is_mine,f.created_at FROM feedback_items f left join users u on u.id=f.user_id where f.tab=$2 and ($3='all' or f.status=$3) and (lower(f.title) like $4 or lower(f.body) like $4) order by case f.status when 'open' then 0 when 'in_review' then 1 when 'resolved' then 2 else 3 end,f.votes desc,f.created_at desc limit 200",&[&uid,&tab,&status,&like]).await?)));
    }
    if c.route.ends_with("/vote") {
        let uid = c.uid()?;
        let fid = c.id("fid")?;
        let tx = c.db.transaction().await?;
        if tx
            .query_opt(
                "select id from feedback_items where id=$1 for update",
                &[&fid],
            )
            .await?
            .is_none()
        {
            return Err(fail(404, "피드백을 찾을 수 없습니다"));
        }
        let voted = tx
            .execute(
                "delete from feedback_votes where feedback_id=$1 and user_id=$2",
                &[&fid, &uid],
            )
            .await?
            == 0;
        if voted {
            tx.execute(
                "insert into feedback_votes(feedback_id,user_id) values($1,$2)",
                &[&fid, &uid],
            )
            .await?;
        }
        let votes:i64=tx.query_one("update feedback_items set votes=greatest(0,votes+$2::int) where id=$1 returning votes::bigint",&[&fid,&(if voted{1i32}else{-1})]).await?.get(0);
        tx.commit().await?;
        return Ok(ok(json!({"votes":votes,"voted":voted})));
    }
    let ty = field(b, "type", 30)?;
    let body = field(b, "body", 2000)?;
    if c.route.starts_with("/api/songs/") {
        c.limit(5, 60, false).await?;
        c.limit(20, 3600, false).await?;
        let id = c.id("song_id")?;
        if !SONG.contains(&ty) {
            return Err(fail(422, &format!("잘못된 피드백 유형입니다: {ty}")));
        }
        actions::exists(c, id, false).await?;
        c.db.execute(
            "insert into feedback(song_id,anon_id,type,body) values($1,'anonymous',$2,$3)",
            &[&id, &ty, &body],
        )
        .await?;
        return Ok((StatusCode::CREATED, Json(json!({"ok":true}))).into_response());
    }
    c.limit(10, 3600, false).await?;
    let uid = c.uid()?;
    let author =
        c.db.query_opt("select nickname from users where id=$1", &[&uid])
            .await?
            .and_then(|v| v.get::<_, Option<String>>(0))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| fail(422, "닉네임을 먼저 설정해주세요"))?;
    let title = field(b, "title", 120)?;
    let tab = field(b, "tab", 7)?;
    let valid = match tab {
        "bug" => matches!(
            ty,
            "data" | "record_issue" | "ranking" | "comment" | "ui" | "login" | "other"
        ),
        "feature" => matches!(
            ty,
            "search" | "record_stats" | "ranking" | "community" | "record" | "ux" | "other"
        ),
        _ => false,
    };
    if !valid {
        return Err(fail(422, &format!("잘못된 유형입니다: {ty}")));
    }
    let sev = if tab == "bug" {
        b["severity"].as_str().unwrap_or("med")
    } else {
        "low"
    };
    let sid = b["song_id"]
        .as_i64()
        .filter(|_| tab == "bug")
        .and_then(|n| i32::try_from(n).ok());
    let name = if tab == "bug" {
        b["song_title"].as_str().unwrap_or("").trim()
    } else {
        ""
    };
    if !matches!(sev, "low" | "med" | "high") || name.chars().count() > 200 {
        return Err(fail(422, "Invalid feedback"));
    }
    let r=c.db.query_one("insert into feedback_items(user_id,author_nick,tab,type,title,body,severity,song_id,song_title) values($1,$2,$3,$4,$5,$6,$7,$8,$9) returning json_build_object('id',id,'tab',tab,'type',type,'title',title,'body',body,'severity',severity,'song_id',song_id,'song_title',song_title,'status','open','votes',0,'voted',false,'author',author_nick,'is_mine',true,'created_at',created_at)",&[&uid,&author,&tab,&ty,&title,&body,&sev,&sid,&name]).await?;
    Ok((StatusCode::CREATED, Json(r.get::<_, V>(0))).into_response())
}

use super::*;
const TAKEN: &str = "이미 사용 중인 닉네임입니다";
const CHECK: &str = "SELECT 1 FROM users WHERE LOWER(TRIM(nickname))=LOWER(TRIM($1)) AND ($2::int IS NULL OR id<>$2) LIMIT 1";
fn policy<'a>(c: &'a Ctx, k: &str) -> Result<Option<&'a str>> {
    if c.b[k].is_null() {
        return Ok(None);
    }
    c.b[k]
        .as_str()
        .filter(|v| matches!(*v, "private" | "public" | "group"))
        .map(Some)
        .ok_or_else(|| fail(422, "Invalid visibility"))
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let path = c.route.as_str();
    if path.ends_with("/check-nickname") {
        c.limit(30, 60, false).await?;
        let name = c.q.get("q").map_or("", |q| q.trim());
        if !(1..=30).contains(&name.chars().count()) {
            return Ok(ok(json!({"available":false,"reason":"length"})));
        }
        let free = c.db.query_opt(CHECK, &[&name, &c.uid]).await?.is_none();
        return Ok(ok(json!({"available":free})));
    }
    let uid = c.uid()?;
    if path.ends_with("/comments") {
        return Ok(ok(
            json!({"comments":c.values("SELECT c.id,c.song_id,s.name song_name,s.artist,s.image song_image,c.nickname,c.content,c.created_at from comments c join songs s on s.id=c.song_id where c.user_id=$1 order by c.created_at desc",&[&uid]).await?}),
        ));
    }
    if c.method == Method::DELETE {
        let comment = path.contains("/comments/");
        let id = c.id(if comment { "comment_id" } else { "record_id" })?;
        let tx = c.db.transaction().await?;
        let sql = if comment {
            "select user_id,null::text from comments where id=$1 for update"
        } else {
            "select user_id,screenshot_path from records where id=$1 for update"
        };
        let row = tx.query_opt(sql, &[&id]).await?.ok_or_else(|| {
            fail(
                404,
                if comment {
                    "댓글을 찾을 수 없습니다"
                } else {
                    "기록을 찾을 수 없습니다"
                },
            )
        })?;
        if row.get::<_, Option<i32>>(0) != Some(uid) {
            return Err(fail(
                403,
                if comment {
                    "본인의 댓글만 삭제할 수 있습니다"
                } else {
                    "본인의 기록만 삭제할 수 있습니다"
                },
            ));
        }
        tx.execute(
            if comment {
                "delete from comments where id=$1 and user_id=$2"
            } else {
                "delete from records where id=$1 and user_id=$2"
            },
            &[&id, &uid],
        )
        .await?;
        tx.commit().await?;
        if let Some(file) = row.get::<_, Option<String>>(1)
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !file.starts_with('.')
            && !file.is_empty()
        {
            let _ = tokio::fs::remove_file(deployment::screens().join(file)).await;
        }
        c.invalidate();
        return Ok((
            StatusCode::NO_CONTENT,
            [("content-type", "application/json")],
        )
            .into_response());
    }
    let visible = policy(c, "default_visibility")?.map(str::to_string);
    let searchable = policy(c, "searchable")?.map(str::to_string);
    let show = c.b["show_screenshot"].as_bool();
    let nick = c.b["nickname"].as_str().map(str::trim);
    if nick.is_some_and(|n| !(1..=30).contains(&n.chars().count())) {
        return Err(fail(422, "닉네임을 입력해주세요"));
    }
    if nick.is_none() && show.is_none() && visible.is_none() && searchable.is_none() {
        return Err(fail(422, "변경할 항목이 없습니다"));
    }
    let tx = c.db.transaction().await?;
    if let Some(name) = nick {
        tx.query_one(
            "select pg_advisory_xact_lock(62103,hashtext(lower(trim($1))))",
            &[&name],
        )
        .await?;
        if tx.query_opt(CHECK, &[&name, &uid]).await?.is_some() {
            return Err(fail(409, TAKEN));
        }
    }
    tx.execute("update users set nickname=coalesce($2,nickname),default_visibility=coalesce($3,default_visibility),searchable=coalesce($4,searchable),show_screenshot=coalesce($5,show_screenshot),onboarded=true,updated_at=now() where id=$1",&[&uid,&nick,&visible,&searchable,&show]).await.map_err(|e|if e.code()==Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION){fail(409,TAKEN)}else{Fault::from(e)})?;
    if visible.is_some() {
        tx.execute(
            "update records set visibility=$2 where user_id=$1",
            &[&uid, &visible],
        )
        .await?;
    }
    tx.commit().await?;
    c.invalidate();
    let user=c.values("SELECT id,nickname,default_visibility,searchable,onboarded,provider,created_at,is_admin is true is_admin,COALESCE(show_screenshot,false) show_screenshot FROM users WHERE id=$1",&[&uid]).await?.pop();
    Ok(ok(json!({"user":user})))
}

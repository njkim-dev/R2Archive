use super::*;
fn code(raw: &str) -> Result<String> {
    categories::code(raw).ok_or_else(|| fail(422, "가입 코드 형식이 올바르지 않습니다"))
}
fn text<'a>(c: &'a Ctx, k: &str, max: usize) -> Result<&'a str> {
    let v = match c.b.get(k) {
        Some(v) => v.as_str().ok_or_else(|| fail(422, "Invalid text"))?,
        None => "",
    };
    if v.chars().count() > max {
        return Err(fail(422, "Invalid text"));
    }
    Ok(v.trim())
}
fn empty() -> Response {
    (
        StatusCode::NO_CONTENT,
        [("content-type", "application/json")],
    )
        .into_response()
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let uid = c.uid()?;
    let p = c.route.as_str();
    let name = text(c, "name", 40)?.to_string();
    let description = text(c, "description", 240)?.to_string();
    let bio = text(c, "bio", 80)?.to_string();
    let auto = c.b["auto_accept"].as_bool();
    let create = p == "/api/groups";
    let join = p.ends_with("/join");
    let lookup = p.contains("/by-code/");
    if create || join {
        if c.db
            .query_opt(
                "SELECT id FROM users WHERE id=$1 and coalesce(trim(nickname),'')<>''",
                &[&uid],
            )
            .await?
            .is_none()
        {
            return Err(fail(422, "닉네임을 먼저 설정해주세요"));
        }
    }
    let group = c.id("gid");
    let application = c.id("aid");
    let mid = c.id("mid");
    let tx = c.db.transaction().await?;
    let success = || ok(json!({"ok":true}));
    if create {
        if name.chars().count() < 2 {
            return Err(fail(422, "그룹 이름은 2자 이상 입력해주세요"));
        }
        for _ in 0..6 {
            let generated = categories::generate();
            let Some(row)=tx.query_opt("insert into groups(name,description,owner_id,auto_accept,join_code) values($1,$2,$3,$4,$5) on conflict(join_code) do nothing returning id,to_json(created_at)",&[&name,&description,&uid,&auto.unwrap_or(true),&generated]).await? else{continue};
            let id: i32 = row.get(0);
            tx.execute(
                "insert into group_members(group_id,user_id,bio,role) values($1,$2,$3,'owner')",
                &[&id, &uid, &bio],
            )
            .await?;
            tx.commit().await?;
            return Ok((StatusCode::CREATED,Json(json!({"id":id,"name":name,"description":description,"owner_id":uid,"auto_accept":auto.unwrap_or(true),"join_code":generated,"code_revoked":false,"created_at":row.get::<_,V>(1),"my_role":"owner","member_count":1,"pending_count":0}))).into_response());
        }
        return Err(fail(503, "코드 생성에 실패했습니다"));
    }
    if lookup || join {
        let normalized = code(if lookup {
            &c.path["code"]
        } else {
            c.b["code"].as_str().unwrap_or_default()
        })?;
        let row=tx.query_opt("select id,name,description,auto_accept,code_revoked from groups where join_code=$1 for update",&[&normalized]).await?.ok_or_else(||fail(404,"유효하지 않은 가입 코드입니다"))?;
        if row.get::<_, bool>(4) {
            return Err(fail(410, "폐기된 가입 코드입니다"));
        }
        let id: i32 = row.get(0);
        let name: String = row.get(1);
        let auto: bool = row.get(3);
        let member = tx
            .query_opt(
                "select 1 from group_members where group_id=$1 and user_id=$2",
                &[&id, &uid],
            )
            .await?
            .is_some();
        if lookup {
            let n: i64 = tx
                .query_one(
                    "select count(*) from group_members where group_id=$1",
                    &[&id],
                )
                .await?
                .get(0);
            tx.commit().await?;
            return Ok(ok(
                json!({"id":id,"name":name,"description":row.get::<_,Option<String>>(2),"auto_accept":auto,"member_count":n,"is_member":member}),
            ));
        }
        if member {
            return Err(fail(409, "이미 가입된 그룹입니다"));
        }
        if auto{
 tx.execute("insert into group_members(group_id,user_id,bio,role) values($1,$2,$3,'member')",&[&id,&uid,&bio]).await?;
 }else if tx.execute("insert into group_applications(group_id,user_id,bio) values($1,$2,$3) on conflict do nothing",&[&id,&uid,&bio]).await?==0{return Err(fail(409,"이미 신청한 그룹입니다"))}
        tx.commit().await?;
        return Ok(ok(
            json!({"group_id":id,"group_name":name,"status":if auto{"joined"}else{"applied"}}),
        ));
    }
    let gid = group?;
    let target = c.b["to_user_id"]
        .as_i64()
        .and_then(|x| i32::try_from(x).ok());
    let transfer = p.ends_with("/transfer-owner");
    if transfer && target == Some(uid) {
        return Err(fail(400, "본인에게 양도할 수 없습니다"));
    }
    let patch = p.ends_with("{gid}") && c.method == Method::PATCH;
    let num = (!c.b["name"].is_null()) as u8
        + (!c.b["description"].is_null()) as u8
        + auto.is_some() as u8;
    if patch && num == 0 {
        return Ok(ok(json!({"ok":true,"updated":0})));
    }
    tx.query_opt("select 1 from groups where id=$1 for update", &[&gid])
        .await?;
    let member = tx
        .query_opt(
            "select role from group_members where group_id=$1 and user_id=$2 for update",
            &[&gid, &uid],
        )
        .await?
        .ok_or_else(|| fail(403, "그룹 멤버가 아닙니다"))?;
    let role = member.get::<_, &str>(0);
    let staff = p.contains("/applications/") || p.ends_with("{mid}");
    if !p.ends_with("/leave") && role != "owner" && !(role == "manager" && staff) {
        return Err(fail(403, "권한이 없습니다"));
    }
    let response = if patch {
        let n = (!c.b["name"].is_null()).then_some(name);
        let d = (!c.b["description"].is_null()).then_some(description);
        if n.as_ref().is_some_and(|s| s.chars().count() < 2) {
            return Err(fail(422, "그룹 이름은 2자 이상 입력해주세요"));
        }
        tx.execute("update groups set name=coalesce($1,name),description=coalesce($2,description),auto_accept=coalesce($3,auto_accept) where id=$4",&[&n,&d,&auto,&gid]).await?;
        ok(json!({"ok":true,"updated":num}))
    } else if p.ends_with("{gid}") {
        tx.execute("delete from groups where id=$1", &[&gid])
            .await?;
        empty()
    } else if p.ends_with("/leave") {
        if role == "owner" {
            return Err(fail(
                400,
                "owner는 다른 멤버에게 양도하거나 그룹을 삭제해야 탈퇴할 수 있습니다",
            ));
        }
        tx.execute(
            "delete from group_members where group_id=$1 and user_id=$2",
            &[&gid, &uid],
        )
        .await?;
        empty()
    } else if p.ends_with("/regen-code") {
        let generated = categories::generate();
        tx.execute(
            "update groups set join_code=$1,code_revoked=false where id=$2",
            &[&generated, &gid],
        )
        .await?;
        ok(json!({"join_code":generated,"code_revoked":false}))
    } else if p.ends_with("/revoke-code") {
        tx.execute("update groups set code_revoked=true where id=$1", &[&gid])
            .await?;
        success()
    } else if transfer {
        let to = target.ok_or_else(|| fail(422, "Invalid member"))?;
        if tx
            .query_opt(
                "select id from group_members where group_id=$1 and user_id=$2",
                &[&gid, &to],
            )
            .await?
            .is_none()
        {
            return Err(fail(404, "대상 사용자가 그룹 멤버가 아닙니다"));
        }
        tx.execute(
            "update group_members set role='manager' where group_id=$1 and user_id=$2",
            &[&gid, &uid],
        )
        .await?;
        tx.execute(
            "update group_members set role='owner' where group_id=$1 and user_id=$2",
            &[&gid, &to],
        )
        .await?;
        tx.execute("update groups set owner_id=$2 where id=$1", &[&gid, &to])
            .await?;
        success()
    } else if p.contains("/applications/") {
        let aid = application?;
        if p.ends_with("/accept"){
 let row=tx.query_opt("SELECT user_id,bio,status FROM group_applications where id=$1 and group_id=$2 for update",&[&aid,&gid]).await?.ok_or_else(||fail(404,"신청을 찾을 수 없습니다"))?;
 if row.get::<_,&str>(2)!="pending"{return Err(fail(409,"이미 처리된 신청입니다"))}
 tx.execute("update group_applications set status='accepted' where id=$1 and group_id=$2",&[&aid,&gid]).await?;
 tx.execute("insert into group_members(group_id,user_id,bio,role) values($1,$2,$3,'member') on conflict do nothing",&[&gid,&row.get::<_,i32>(0),&row.get::<_,Option<String>>(1)]).await?;
 }else if tx.execute("update group_applications set status='rejected' where id=$1 and group_id=$2 and status='pending'",&[&aid,&gid]).await?==0{return Err(fail(404,"처리할 신청이 없습니다"))}
        success()
    } else {
        let id = mid?;
        let row = tx
            .query_opt(
                "select user_id,role from group_members where id=$1 and group_id=$2 for update",
                &[&id, &gid],
            )
            .await?
            .ok_or_else(|| fail(404, "멤버를 찾을 수 없습니다"))?;
        let other = row.get::<_, &str>(1);
        let mine = row.get::<_, i32>(0) == uid;
        if p.ends_with("/role") {
            if other == "owner" {
                return Err(fail(400, "owner 역할은 양도로만 변경됩니다"));
            }
            if mine {
                return Err(fail(400, "본인 역할은 변경할 수 없습니다"));
            }
            let next = c.b["role"]
                .as_str()
                .filter(|v| matches!(*v, "manager" | "member"))
                .ok_or_else(|| fail(422, "Invalid role"))?;
            tx.execute(
                "update group_members set role=$1 where id=$2 and group_id=$3",
                &[&next, &id, &gid],
            )
            .await?;
            success()
        } else {
            if other == "owner" {
                return Err(fail(400, "owner는 강퇴할 수 없습니다"));
            }
            if mine {
                return Err(fail(400, "본인은 강퇴할 수 없습니다 (탈퇴를 사용해주세요)"));
            }
            if role == "manager" && other != "member" {
                return Err(fail(403, "매니저는 일반 멤버만 강퇴할 수 있습니다"));
            }
            tx.execute(
                "delete from group_members where id=$1 and group_id=$2",
                &[&id, &gid],
            )
            .await?;
            empty()
        }
    };
    tx.commit().await?;
    Ok(response)
}

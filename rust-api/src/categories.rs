use super::*;
const ERR: &[(&str, &str)] = &[
    (
        "카테고리 코드 형식이 올바르지 않습니다",
        "Invalid category code",
    ),
    ("카테고리를 찾을 수 없습니다", "Category not found"),
    (
        "카테고리 수정 권한이 없습니다",
        "No category edit permission",
    ),
    (
        "카테고리 관리 권한이 없습니다",
        "No category manage permission",
    ),
    (
        "비공개 카테고리 접근 권한이 없습니다",
        "비공개 카테고리 접근 권한이 없습니다",
    ),
    (
        "카테고리에 곡을 추가할 권한이 없습니다",
        "You cannot add songs to this category",
    ),
    (
        "카테고리에서 곡을 삭제할 권한이 없습니다",
        "You cannot delete songs from this category",
    ),
    ("카테고리 이름을 입력해주세요", "Category name is required"),
    (
        "카테고리 코드 생성 실패: {last_err}",
        "Category code generation failed: {last_err}",
    ),
    ("카테고리를 찾을 수 없습니다", "Category not found"),
    ("카테고리를 찾을 수 없습니다", "Category not found"),
    ("카테고리를 찾을 수 없습니다", "Category not found"),
    ("카테고리 이름을 입력해주세요", "Category name is required"),
    (
        "공동 편집 설정은 소유자만 변경할 수 있습니다",
        "Only the owner can change collaboration settings",
    ),
    (
        "소유자 권한은 변경할 수 없습니다",
        "Owner role cannot be changed",
    ),
    ("구독자를 찾을 수 없습니다", "Subscriber not found"),
    ("소유자는 삭제할 수 없습니다", "Owner cannot be removed"),
    ("구독자를 찾을 수 없습니다", "Subscriber not found"),
    ("곡을 찾을 수 없습니다", "Song not found"),
    ("저장된 곡을 찾을 수 없습니다", "Saved song not found"),
];
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub fn code(raw: &str) -> Option<String> {
    let s = raw.trim().to_uppercase().replace('-', "");
    if s.len() != 8 || !s.bytes().all(|c| ALPHABET.contains(&c)) {
        return None;
    }
    Some(format!("{}-{}", &s[..4], &s[4..]))
}
pub fn generate() -> String {
    let raw: String = (0..8)
        .map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char)
        .collect();
    code(&raw).unwrap()
}
async fn songs(c: &Ctx, id: i32, cn: bool) -> Result<Vec<V>> {
    let q = if cn {
        include_str!("../sql/xyx_songs.sql")
    } else {
        include_str!("../sql/personal_songs.sql")
    };
    let stmt =
        c.db.prepare_cached(&format!("select row_to_json(q) from ({q}) q"))
            .await?;
    let raw = if cn {
        c.db.query(&stmt, &[&id, &c.admin().await?]).await?
    } else {
        c.db.query(&stmt, &[&id]).await?
    };
    let mut rows: Vec<V> = raw.into_iter().map(|row| row.get(0)).collect();
    let ids: Vec<String> = rows
        .iter()
        .filter_map(|r| r["youtube_url"].as_str().and_then(catalog::video_id))
        .collect();
    let media = if ids.is_empty() {
        vec![]
    } else {
        c.values("SELECT DISTINCT ON (video_id) video_id,youtube_view_count,channel_id FROM youtube_channel_videos WHERE video_id = ANY($1::text[]) ORDER BY video_id,view_count_updated_at DESC NULLS LAST",&[&ids]).await?
    };
    let videos: HashMap<_, _> = media
        .iter()
        .filter_map(|v| Some((v["video_id"].as_str()?, v)))
        .collect();
    for row in &mut rows {
        let r = row.as_object_mut().unwrap();
        for k in ["time", "youtube_url", "name", "artist"] {
            if r[k].is_null() {
                r.insert(k.into(), json!(""));
            }
        }
        for k in ["level", "bpm"] {
            r.insert(k.into(), json!(r[k].as_f64().unwrap_or_default()));
        }
        for k in ["combo", "file_order"] {
            if r[k].is_null() {
                r.insert(k.into(), json!(0));
            }
        }
        let change = r
            .remove("change_bpm")
            .is_some_and(|x| x.as_str().is_some_and(|y| !y.is_empty()));
        let new = r.remove("stat") == Some(json!(true));
        let avg = r.remove("avg_level").unwrap().as_f64().map(catalog::round);
        let votes = r.remove(if cn { "vote_count" } else { "votes" }).unwrap();
        r.insert("user_level_avg".into(), json!(avg));
        r.insert("user_level_votes".into(), votes);
        r.insert("is_new".into(), json!(new));
        r.insert("is_change".into(), json!(change));
        let v = r["youtube_url"]
            .as_str()
            .and_then(catalog::video_id)
            .and_then(|v| videos.get(v.as_str()));
        r.insert(
            "youtube_view_count".into(),
            json!(
                v.and_then(|x| x["youtube_view_count"].as_i64())
                    .unwrap_or(0)
            ),
        );
        r.insert(
            "youtube_view_count_only".into(),
            json!(
                v.and_then(|x| x["channel_id"].as_str())
                    .is_some_and(catalog::special)
            ),
        );
        if cn {
            let kr = r["korea_name"].as_str().unwrap_or("").to_string();
            if !kr.is_empty() {
                r.get_mut("aliases")
                    .unwrap()
                    .as_array_mut()
                    .unwrap()
                    .insert(0, json!(kr))
            }
            r.insert("korea_name".into(), json!(kr));
            r.insert(
                "image".into(),
                json!(catalog::picture(
                    r["image"].as_str().unwrap_or("").into(),
                    true,
                    false
                )),
            );
        }
    }
    Ok(rows)
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let route = &c.route;
    let cn = route.contains("xyx");
    let p = if cn { "xyx" } else { "personal" };
    let err = |status: u16, i: usize| fail(status, if cn { ERR[i].1 } else { ERR[i].0 });
    let post = c.method == Method::POST;
    let read = c.method == Method::GET;
    let uid = if read { c.uid } else { Some(c.uid()?) };
    let name = c.b["name"].as_str().map(str::trim);
    let boolean = |k: &str| -> Result<Option<bool>> {
        if c.b[k].is_null() {
            Ok(None)
        } else {
            Ok(Some(
                c.b[k].as_bool().ok_or_else(|| fail(422, "Invalid flag"))?,
            ))
        }
    };
    let edits = boolean("allow_edits")?;
    let contribute = boolean("allow_contributions")?;
    let public = boolean("is_public")?;
    let create = route.ends_with("-categories") && post;
    if (create || name.is_some()) && !name.is_some_and(|s| (1..=40).contains(&s.chars().count())) {
        return Err(err(422, 7));
    }
    let cat_id = c.id("category_id");
    let member_id = c.id("member_user_id");
    let song_id = c.id("song_id");
    let tx = c.db.transaction().await?;
    let id = if let Some(raw) = c.path.get("code") {
        let normalized = code(raw).ok_or_else(|| err(422, 0))?;
        tx.query_opt(
            &format!("select id from {p}_categories where category_code=$1"),
            &[&normalized],
        )
        .await?
        .ok_or_else(|| err(404, 1))?
        .get(0)
    } else if create {
        let mut result = None;
        for _ in 0..6 {
            let random = generate();
            let change = edits.unwrap_or(false);
            result=tx.query_opt(&format!("insert into {p}_categories(owner_id,name,is_public,category_code,allow_contributions,allow_edits) values($1,$2,$3,$4,$5,$6) on conflict(category_code) do nothing returning id"),&[&uid,&name,&public.unwrap_or(true),&random,&(contribute.unwrap_or(false)||change),&change]).await?;
            if result.is_some() {
                break;
            }
        }
        result
            .ok_or_else(|| fail(503, "Category unavailable"))?
            .get(0)
    } else {
        cat_id?
    };
    let locked = if read { "" } else { "FOR UPDATE OF pc" };
    let mut info:V=tx.query_opt(&format!("select row_to_json(t) from (select pc.id,pc.name,pc.owner_id,pc.is_public,pc.created_at,pc.category_code,pc.allow_contributions,pc.allow_edits,coalesce(u.nickname,'') owner_nickname,m.role,ARRAY[]::int[] song_ids from {p}_categories pc left join users u on u.id=pc.owner_id left join {p}_category_members m on m.category_id=pc.id and m.user_id=$2 where pc.id=$1 {locked}) t"),&[&id,&uid]).await?.ok_or_else(||err(404,1))?.get(0);
    let owner = uid.is_some_and(|u| info["owner_id"] == u);
    let edit = owner || info["role"] == "editor";
    if read || create {
        tx.commit().await?;
        let admin_view = if !owner && info["role"].is_null() {
            c.admin().await?
        } else {
            false
        };
        views::decorate(c, &mut info, false, admin_view);
        if create {
            return Ok((StatusCode::CREATED, Json(info)).into_response());
        }
        let entries = songs(c, id, cn).await?;
        let members = if owner {
            c.values(&format!("SELECT m.user_id,COALESCE(u.nickname,'') AS nickname,m.role,m.joined_at,'subscribe' AS source FROM {p}_category_members m LEFT JOIN users u ON u.id=m.user_id WHERE m.category_id=$1 ORDER BY CASE m.role WHEN 'editor' THEN 0 ELSE 1 END,m.joined_at"),&[&id]).await?
        } else {
            vec![]
        };
        info["song_count"] = json!(entries.len());
        return Ok(ok(
            json!({"category":info,"songs":entries,"members":members}),
        ));
    }
    let result = if route.ends_with("/subscribe") {
        let mut v =
            json!({"ok":true,"category_id":id,"category_name":info["name"],"already":owner});
        if !owner {
            if post {
                let role:String=tx.query_one(&format!("insert into {p}_category_members(category_id,user_id,role,source) values($1,$2,'viewer','subscribe') on conflict(category_id,user_id) do update set role=case when {p}_category_members.role='editor' then 'editor' else 'viewer' end,source='subscribe' returning role"),&[&id,&uid]).await?.get(0);
                v["role"] = json!(role)
            } else {
                let removed=tx.query_opt(&format!("delete from {p}_category_members where category_id=$1 and user_id=$2 returning role"),&[&id,&uid]).await?;
                v["already"] = json!(removed.is_none());
                v["removed_role"] = json!(removed.map(|r| r.get::<_, String>(0)));
            }
        }
        v
    } else if route.contains("/members/") {
        if !owner {
            return Err(err(403, 3));
        }
        let mid = member_id?;
        if c.method == Method::DELETE {
            if Some(mid) == uid {
                return Err(err(400, 16));
            }
            if tx
                .execute(
                    &format!(
                        "delete from {p}_category_members where category_id=$1 and user_id=$2"
                    ),
                    &[&id, &mid],
                )
                .await?
                == 0
            {
                return Err(err(404, 15));
            }
            json!({"ok":true,"category_id":id,"user_id":mid})
        } else {
            if Some(mid) == uid {
                return Err(err(400, 14));
            }
            let role = c.b["role"]
                .as_str()
                .filter(|s| matches!(*s, "editor" | "viewer"))
                .ok_or_else(|| fail(422, "Invalid role"))?;
            tx.query_opt(&format!("with upd as(update {p}_category_members set role=$3,source='subscribe' where category_id=$1 and user_id=$2 returning *) select json_build_object('ok',true,'category_id',category_id,'user_id',user_id,'nickname',coalesce(u.nickname,''),'role',upd.role,'source',source,'joined_at',joined_at) from upd left join users u on u.id=upd.user_id"),&[&id,&mid,&role]).await?.ok_or_else(||err(404,15))?.get(0)
        }
    } else if route.contains("/songs") {
        if info["is_public"] != true && !owner && info["role"].is_null() {
            let raw =
                c.q.get("access_code")
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| err(403, 4))?;
            if info["category_code"] != code(raw).ok_or_else(|| err(422, 0))? {
                return Err(err(403, 4));
            }
        }
        if !edit && info["allow_edits"] != true && (!post || info["allow_contributions"] != true) {
            return Err(err(403, if post { 5 } else { 6 }));
        }
        if post {
            let sid = c.b["song_id"]
                .as_i64()
                .and_then(|x| i32::try_from(x).ok())
                .ok_or_else(|| fail(422, "Invalid song"))?;
            let title: Option<String> = tx
                .query_opt(
                    if cn {
                        "select name from xyx_songs where id=$1"
                    } else {
                        "select name from songs where id=$1 and is_removed is not true"
                    },
                    &[&sid],
                )
                .await?
                .ok_or_else(|| err(404, 18))?
                .get(0);
            let added=tx.execute(&format!("insert into {p}_category_songs(category_id,song_id) values($1,$2) on conflict(category_id,song_id) do nothing"),&[&id,&sid]).await?>0;
            json!({"ok":true,"added":added,"category_id":id,"category_name":info["name"],"song_id":sid,"song_name":title})
        } else {
            let sid = song_id?;
            if tx
                .execute(
                    &format!("delete from {p}_category_songs where category_id=$1 and song_id=$2"),
                    &[&id, &sid],
                )
                .await?
                == 0
            {
                return Err(err(404, 19));
            }
            json!({"ok":true,"category_id":id,"song_id":sid})
        }
    } else {
        if !edit {
            return Err(err(403, 2));
        }
        let flags = edits.is_some() || contribute.is_some();
        if flags && !owner {
            return Err(err(403, 13));
        }
        let count = name.is_some() as u8 + public.is_some() as u8 + 2 * flags as u8;
        if count > 0 {
            let allow = edits.unwrap_or(info["allow_edits"] == true);
            let add = contribute.unwrap_or(info["allow_contributions"] == true) || (flags && allow);
            tx.execute(&format!("update {p}_categories set name=coalesce($2,name),is_public=coalesce($3,is_public),allow_contributions=$4,allow_edits=$5,updated_at=now() where id=$1"),&[&id,&name,&public,&add,&allow]).await?;
        }
        json!({"ok":true,"updated":count})
    };
    tx.commit().await?;
    Ok((
        if post {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result),
    )
        .into_response())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized() {
        let x = generate();
        assert_eq!(code(&x.to_lowercase()), Some(x));
        assert!(code("BAD").is_none());
    }
}

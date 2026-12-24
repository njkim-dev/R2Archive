use super::*;
pub async fn run(c: &Ctx) -> Result<Response> {
    let route = c.route.as_str();
    if route == "/api/users/me/records" {
        let uid = c.uid()?;
        let mut records=c.values("SELECT r.id,r.song_id,s.name AS song_name,s.artist,s.level AS song_level,s.image AS song_image,r.nickname,r.score,r.judgment_percent,r.combo,r.youtube_url,r.youtube_title,r.memo,r.visibility,r.created_at,coalesce(r.screenshot_filename,'')<>'' AS has_screenshot,r.memo_public is true memo_public,r.is_manual is true is_manual,coalesce(nullif(r.speed,''),'ultra') speed FROM records r JOIN songs s ON s.id=r.song_id WHERE r.user_id=$1 ORDER BY r.created_at DESC",&[&uid]).await?;
        for r in records.iter_mut() {
            for key in ["song_level", "judgment_percent"] {
                if let Some(x) = r[key].as_f64() {
                    r[key] = json!(x)
                }
            }
        }
        return Ok(ok(json!({"records":records})));
    }
    if route == "/api/pmang-songs/{song_id}/records" {
        let sid = c.id("song_id")?;
        return Ok(ok(V::Array(c.values("SELECT r.id,COALESCE(u.nickname,r.nickname,'') nickname,r.youtube_url,r.youtube_title,CASE WHEN r.memo_public OR r.user_id=$2 THEN r.memo END memo,coalesce(r.user_id=$2,false) is_mine,r.created_at FROM pmang_achievements r LEFT JOIN users u ON u.id=r.user_id WHERE r.song_id=$1 AND r.youtube_url IS NOT NULL AND (r.visibility='public' OR r.user_id=$2) ORDER BY r.created_at DESC",&[&sid,&c.uid]).await?)));
    }
    if route == "/api/me/groups" {
        let uid = c.uid()?;
        let admin = c.admin().await?;
        let rows=c.values("SELECT g.id,g.name,g.description,g.owner_id,g.auto_accept,
 CASE WHEN coalesce(gm.role,'admin') IN ('owner','manager','admin') THEN g.join_code END join_code,g.code_revoked,g.created_at,coalesce(gm.role,'admin') my_role,
 (SELECT COUNT(*) FROM group_members x WHERE x.group_id=g.id) member_count,
 (SELECT COUNT(*) FROM group_applications a WHERE a.group_id=g.id AND a.status='pending') pending_count,
 (SELECT COUNT(DISTINCT r.song_id) FROM records r JOIN group_members gm2 ON gm2.user_id=r.user_id AND gm2.group_id=g.id WHERE r.judgment_percent IS NOT NULL AND r.user_id IS NOT NULL AND NOT r.is_manual AND r.screenshot_path IS NOT NULL AND r.visibility IN ('public','group')) ranked_song_count
 FROM groups g LEFT JOIN group_members gm ON gm.group_id=g.id AND gm.user_id=$1 WHERE gm.user_id IS NOT NULL OR $2 ORDER BY (gm.user_id IS NULL),coalesce(gm.joined_at,g.created_at),g.id",&[&uid,&admin]).await?;
        return Ok(ok(V::Array(rows)));
    }
    if route == "/api/shop/couples" {
        let uid = c.uid()?;
        let rows=c.values("SELECT r.id::text,r.status,(r.recipient_id=own.id) AS incoming,coalesce(u.nickname,peer.name) requester_name,json_build_object('id',own.id::text,'name',own.name,'sex',own.sex) AS character,json_build_object('id',peer.id::text,'name',peer.name,'sex',peer.sex) partner,'/myhome/partners/'||own.id AS url FROM shop_couple_members m JOIN shop_characters own ON own.id=m.character_id JOIN shop_couple_relationships r ON r.id=m.relationship_id JOIN shop_characters peer ON peer.id=CASE WHEN r.sender_id=own.id THEN r.recipient_id ELSE r.sender_id END JOIN users u ON u.id=peer.user_id WHERE own.user_id=$1 ORDER BY r.created_at,r.id",&[&uid]).await?;
        let mut resp = ok(json!({"relationships":rows}));
        resp.headers_mut().insert(
            "cache-control",
            HeaderValue::from_static("private, no-store"),
        );
        resp.headers_mut().insert(
            "x-robots-tag",
            HeaderValue::from_static("noindex, nofollow"),
        );
        return Ok(resp);
    }
    categories(c).await
}
async fn categories(c: &Ctx) -> Result<Response> {
    let route = c.route.as_str();
    let p = if route.contains("xyx") {
        "xyx"
    } else {
        "personal"
    };
    let filter = route.ends_with("/filters");
    let public = route.ends_with("/public");
    let song = route.contains("{song_id}");
    if !filter && !public {
        c.uid()?;
    }
    let admin = (song || public) && c.admin().await?;
    let sid = if song { Some(c.id("song_id")?) } else { None };
    let (cond, order) = if filter {
        (
            "pc.is_public OR pc.owner_id=$1",
            "case when pc.owner_id=$1 then 0 else 1 end,pc.name,pc.id",
        )
    } else if song {
        (
            "($2 OR pc.is_public OR pc.owner_id=$1 OR pcm.user_id IS NOT NULL) AND EXISTS(SELECT 1 FROM matching s WHERE s.category_id=pc.id)",
            "case when pc.owner_id=$1 then 0 when pcm.role is not null then 1 when pc.is_public then 2 else 3 end,pc.created_at desc",
        )
    } else if public {
        ("$2 OR pc.is_public", "pc.created_at desc")
    } else if route.ends_with("/editable") {
        (
            "pc.owner_id=$1 or pcm.role='editor' or ((pc.allow_contributions or pc.allow_edits) and (pc.is_public or pcm.user_id is not null))",
            "pc.created_at desc",
        )
    } else if route.ends_with("-subscriptions") {
        ("pcm.user_id=$1 AND pc.owner_id<>$1", "pcm.joined_at desc")
    } else {
        ("pc.owner_id=$1", "pc.created_at desc")
    };
    let sql=format!("WITH matching AS (SELECT category_id FROM {p}_category_songs WHERE song_id=$3::int)
 SELECT pc.id,pc.name,pc.is_public,pc.category_code,pc.created_at,pc.owner_id,coalesce(u.nickname,'') owner_nickname,pc.allow_contributions,pc.allow_edits,pcm.role,ARRAY(SELECT DISTINCT song_id FROM {p}_category_songs s WHERE s.category_id=pc.id AND song_id IS NOT NULL ORDER BY song_id) song_ids
 FROM {p}_categories pc LEFT JOIN users u ON u.id=pc.owner_id LEFT JOIN {p}_category_members pcm ON pcm.user_id=$1 AND pcm.category_id=pc.id WHERE ($2::bool IS NOT NULL) AND ({cond}) ORDER BY {order}");
    let mut rows = c.values(&sql, &[&c.uid, &admin, &sid]).await?;
    for row in &mut rows {
        decorate(c, row, filter, admin);
    }
    Ok(ok(V::Array(rows)))
}
pub fn decorate(c: &Ctx, row: &mut V, filter: bool, admin: bool) {
    let o = row.as_object_mut().unwrap();
    let own = c.uid.is_some_and(|uid| o["owner_id"] == uid);
    let role = o.remove("role").unwrap_or_default();
    let role = if filter { None } else { role.as_str() };
    let special = admin && !own && role.is_none();
    let edit = own || role == Some("editor");
    let count = o["song_ids"].as_array().map_or(0, Vec::len);
    if !filter {
        o.remove("song_ids");
    }
    let write = edit || c.uid.is_some() && o["allow_edits"] == true;
    let add = write || c.uid.is_some() && o["allow_contributions"] == true;
    o.extend(json!({"song_count":count,"is_owner":own,"is_subscribed":role.is_some()&&!own,"my_role":if own{"owner"}else{role.unwrap_or(if special{"admin"}else{"guest"})},"can_edit":edit,"can_manage":own,"is_admin_view":special,"can_add_songs":add,"can_delete_songs":write}).as_object().unwrap().clone());
}

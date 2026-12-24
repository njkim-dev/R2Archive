use super::*;
pub fn private(data: V) -> Response {
    (
        [
            ("cache-control", "private, no-store"),
            ("x-robots-tag", "noindex, nofollow"),
        ],
        Json(data),
    )
        .into_response()
}
pub async fn catalog(c: &Ctx) -> Result<V> {
    let version = c.q.get("version").filter(|x| !x.is_empty());
    if version.is_some_and(|v| {
        !(12..=64).contains(&v.len())
            || !v
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
        return Err(fail(400, "상점 데이터 버전이 올바르지 않습니다"));
    }
    c.values("SELECT revision,bases FROM shop_catalogs WHERE CASE WHEN $1::text IS NULL THEN active ELSE revision=$1 END ORDER BY created_at DESC LIMIT 1",&[&version]).await?.pop().ok_or_else(||fail(if version.is_some(){404}else{503},"상점 데이터를 준비 중이거나 해당 버전이 없습니다"))
}
pub async fn run(c: &Ctx) -> Result<Response> {
    let path = c.route.as_str();
    if path.ends_with("/meta") {
        let mut data = catalog(c).await?;
        let revision = data["revision"].as_str().unwrap().to_owned();
        let mut counts = json!({});
        for row in
            c.db.query(include_str!("../sql/shop_counts.sql"), &[&revision])
                .await?
        {
            counts[row.get::<_, String>(0)] = json!(row.get::<_, i64>(1))
        }
        data["counts"] = counts;
        if let Some(bases) = data["bases"].as_object_mut() {
            for (_, val) in bases.iter_mut() {
                *val = json!(
                    val.as_str()
                        .filter(|v| !v.is_empty())
                        .map(|v| format!("/api/shop/assets/{revision}/models/{v}"))
                );
            }
        }
        preview::bases(&mut data);
        data["admin_only"] = json!(false);
        return Ok(private(data));
    }
    let uid = c.uid()?;
    if c.db
        .query_opt("select 1 from users where id=$1", &[&uid])
        .await?
        .is_none()
    {
        return Err(fail(401, "로그인이 필요합니다"));
    }
    if path.ends_with("/actions") {
        let id = c.path["search_id"].replace('-', "");
        if id.len() != 32
            || !id.bytes().all(|v| v.is_ascii_hexdigit())
            || !matches!(
                c.b["action"].as_str(),
                Some("select" | "deselect" | "preview" | "favorite")
            )
            || !c.b["item_ids"].as_array().is_some_and(|a| {
                a.iter().all(|x| {
                    x.as_str().is_some_and(|v| {
                        v.bytes().all(|b| b.is_ascii_digit())
                            && v.parse::<u64>()
                                .is_ok_and(|n| (1..1_000_000_000_000_000_000).contains(&n))
                    })
                })
            })
        {
            return Err(fail(422, "아이템 번호가 올바르지 않습니다."));
        }
        return Ok(private(json!({"ok":true,"ignored":"disabled"})));
    }
    let list = |rows: Vec<Row>| {
        rows.iter()
            .map(|r| r.get::<_, String>(0))
            .collect::<Vec<_>>()
    };
    if path.contains("/wardrobe") {
        if c.method != Method::GET {
            return Err(fail(409, "의상을 저장할 캐릭터를 선택해주세요"));
        }
        catalog(c).await?;
        let ids=list(c.db.query("SELECT item_id::text FROM (SELECT DISTINCT ci.item_id FROM shop_character_items ci JOIN shop_characters c ON c.id=ci.character_id WHERE c.user_id=$1 ORDER BY ci.item_id) t",&[&uid]).await?);
        return Ok(private(json!({"ids":ids,"mains":[]})));
    }
    if !c
        .db
        .query_one(
            "SELECT to_regclass('public.shop_favorites') IS NOT NULL",
            &[],
        )
        .await?
        .get::<_, bool>(0)
    {
        return Err(fail(503, "즐겨찾기 저장소를 준비 중입니다"));
    }
    if path.ends_with("/favorites") {
        if c.method == Method::GET {
            return Ok(private(
                json!({"ids":list(c.db.query("SELECT item_id::text FROM shop_favorites WHERE user_id=$1 ORDER BY shop_favorites.item_id",&[&uid]).await?)}),
            ));
        }
        let slot = c.q.get("slot");
        if slot.is_some_and(|s| {
            !matches!(
                s.as_str(),
                "hair" | "face" | "top" | "bottom" | "shoes" | "pet" | "accessory" | "summon"
            )
        }) {
            return Err(fail(422, "아이템 부위가 올바르지 않습니다"));
        }
        let removed = list(
            c.db.query(include_str!("../sql/shop_clear.sql"), &[&uid, &slot])
                .await?,
        );
        return Ok(private(
            json!({"count":removed.len(),"removed_ids":removed}),
        ));
    }
    let id = c.path["item_id"]
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| fail(422, "아이템 번호가 올바르지 않습니다"))?;
    let add = c.method == Method::POST;
    if add {
        let data = catalog(c).await?;
        if c.db
            .query_opt(
                include_str!("../sql/shop_allowed.sql"),
                &[&data["revision"].as_str().unwrap(), &id],
            )
            .await?
            .is_none()
        {
            return Err(fail(404, "즐겨찾기에 추가할 수 없는 아이템입니다"));
        }
        c.db.execute(
            "INSERT INTO shop_favorites(user_id,item_id) values($1,$2) ON CONFLICT DO NOTHING",
            &[&uid, &id],
        )
        .await?;
    } else {
        c.db.execute(
            "delete from shop_favorites where user_id=$1 and item_id=$2",
            &[&uid, &id],
        )
        .await?;
    }
    Ok(private(json!({"id":id.to_string(),"favorite":add})))
}

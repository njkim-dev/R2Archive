use super::*;
use shop::private;
use tokio::fs;
fn version(v: &str) -> bool {
    (12..=64).contains(&v.len())
        && v.bytes()
            .all(|x| x.is_ascii_digit() || matches!(x, b'a'..=b'f'))
}
async fn asset(c: &Ctx) -> Result<Response> {
    let missing = || fail(404, "파일을 찾을 수 없습니다");
    let mut rev = c.path["version"].to_string();
    let kind = c.path["kind"].as_str();
    let filename = &c.path["filename"];
    let (hash, ext) = filename.split_once('.').ok_or_else(missing)?;
    if hash.len() != 64 || !version(hash) {
        return Err(missing());
    }
    let mime = match (kind, ext) {
        ("models" | "motions", "json.gz") => "application/json",
        ("textures" | "thumbnails", "webp") => "image/webp",
        ("audio", "mp3") => "audio/mpeg",
        ("audio", "ogg") => "audio/ogg",
        _ => return Err(missing()),
    };
    let root = fs::canonicalize(deployment::shop().join("assets"))
        .await
        .map_err(|_| missing())?;
    let mut seen = HashSet::new();
    for _ in 0..8 {
        if !version(&rev) || !seen.insert(rev.clone()) {
            return Err(missing());
        }
        let dir = root.join(&rev);
        if let Ok(p) = fs::canonicalize(dir.join(kind).join(filename)).await {
            if !p.starts_with(&root) || !fs::metadata(&p).await.is_ok_and(|m| m.is_file()) {
                return Err(missing());
            }
            let file = fs::File::open(&p).await.map_err(|_| missing())?;
            let len = file.metadata().await.map_err(|_| missing())?.len();
            let mut res = Response::builder()
                .header("content-type", mime)
                .header("content-length", len)
                .header("x-robots-tag", "noindex, nofollow");
            if ext == "json.gz" {
                res = res.header("content-encoding", "gzip")
            }
            return res
                .header("cache-control", "public, max-age=31536000, immutable")
                .body(axum::body::Body::from_stream(
                    tokio_util::io::ReaderStream::new(file),
                ))
                .map_err(|_| missing());
        }
        let parent = fs::canonicalize(dir.join("parent.json"))
            .await
            .map_err(|_| missing())?;
        if !parent.starts_with(&root)
            || !fs::metadata(&parent)
                .await
                .is_ok_and(|m| m.is_file() && m.len() <= 256)
        {
            return Err(missing());
        }
        let data: V = serde_json::from_slice(&fs::read(parent).await.map_err(|_| missing())?)
            .map_err(|_| missing())?;
        if data["schema"] != "shop-assets-parent-v1" {
            return Err(missing());
        }
        rev = data["revision"].as_str().ok_or_else(missing)?.to_string();
    }
    Err(missing())
}
pub async fn run(c: &Ctx) -> Result<Response> {
    if c.route.contains("/assets/") {
        return asset(c).await;
    }
    let q = |key: &str| c.q.get(key).filter(|x| !x.is_empty()).map(String::as_str);
    let flag = |k: &str| matches!(q(k), Some("true" | "1" | "yes" | "on"));
    let invalid = || fail(422, "Invalid query");
    let number = |k: &str| {
        q(k).map(|v| v.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(invalid))
            .transpose()
    };
    let page = number("page")?.unwrap_or(1);
    let size = number("page_size")?.unwrap_or(24);
    if page > 10000 || size > 60 {
        return Err(invalid());
    }
    let mut sex = q("sex").map(str::to_owned);
    let department = q("department");
    let slot = q("slot");
    let category = q("category");
    let group = q("group");
    let sub = q("subgroup");
    let mut cid = number("character_id")?;
    let peer = number("partner_of")?;
    let home = q("home");
    let public = peer.is_some() || home.is_some();
    let favorites = flag("favorites_only");
    let owned = flag("owned_only");
    let paired = flag("paired_only");
    let preview = flag("preview_only");
    if home.is_some() && (favorites || owned || cid.is_some() || peer.is_some()) {
        return Err(fail(422, "공개 마이홈은 공개 목록 조건으로 조회해주세요"));
    }
    if peer.is_some() && (favorites || owned || cid.is_some()) {
        return Err(fail(422, "커플 마이홈 조회 조건을 확인해주세요"));
    }
    if q("q").is_some_and(|s| s.chars().count() > 120)
        || sex
            .as_deref()
            .is_some_and(|v| !matches!(v, "male" | "female" | "common"))
        || slot.is_some_and(|v| {
            !matches!(
                v,
                "hair" | "face" | "top" | "bottom" | "shoes" | "pet" | "accessory" | "summon"
            )
        })
        || department.is_some_and(|v| !matches!(v, "wearable" | "functional" | "other"))
    {
        return Err(invalid());
    }
    let mut uid = if favorites || owned || cid.is_some() || peer.is_some() {
        Some(c.uid()?)
    } else {
        None
    };
    if let Some(v) = home {
        let row=c.db.query_opt("select ch.id::bigint,ch.user_id,ch.sex from shop_myhome_links l join shop_characters ch on ch.id=l.character_id and ch.user_id=l.user_id where l.handle_key=$1 and l.active",&[&v.to_lowercase()]).await?.ok_or_else(||fail(404,"존재하지 않거나 공유가 해제된 마이홈입니다"))?;
        cid = Some(row.get(0));
        uid = Some(row.get(1));
        sex = Some(row.get(2))
    } else if let Some(owner) = peer {
        let row=c.db.query_opt("select ch.id::bigint,ch.user_id,ch.sex from shop_couple_members m join shop_characters own on own.id=m.character_id join shop_couple_relationships r on r.id=m.relationship_id join shop_couple_members p on p.relationship_id=r.id and p.character_id<>m.character_id join shop_characters ch on ch.id=p.character_id where m.character_id=$1::bigint and own.user_id=$2 and r.status='accepted'",&[&owner,&uid]).await?.ok_or_else(||fail(404,"등록된 커플이 없습니다"))?;
        cid = Some(row.get(0));
        uid = Some(row.get(1));
        sex = Some(row.get(2))
    } else if let Some(id) = cid {
        let row =
            c.db.query_opt(
                "select sex from shop_characters where id=$1::bigint and user_id=$2",
                &[&id, &uid],
            )
            .await?
            .ok_or_else(|| fail(404, "캐릭터를 찾을 수 없습니다"))?;
        if owned {
            sex = Some(row.get(0))
        }
    }
    let v = shop::catalog(c).await?;
    let rev = v["revision"].as_str().unwrap();
    let query = q("q")
        .unwrap_or_default()
        .split_whitespace()
        .collect::<String>();
    let unreleased = flag("include_unreleased") || public;
    let by_owner = owned || public;
    let effects = if preview && !favorites && !paired {
        preview::effect_ids()
    } else {
        vec![]
    };
    let mut params: Vec<&(dyn ToSql + Sync)> = vec![
        &rev,
        &unreleased,
        &preview,
        &paired,
        &favorites,
        &uid,
        &by_owner,
        &cid,
        &public,
        &query,
        &department,
        &slot,
        &category,
        &group,
        &sub,
        &sex,
        &effects,
    ];
    let mut sql = include_str!("../sql/inventory.sql").to_string();
    let cursor = c.q.get("cursor");
    let pos = q("cursor");
    let simple = pos.is_none()
        && !unreleased
        && !preview
        && !paired
        && !favorites
        && !by_owner
        && cid.is_none()
        && query.is_empty()
        && [department, slot, category, group, sub, sex.as_deref()]
            .iter()
            .all(Option::is_none);
    let total = if simple {
        sql = include_str!("../sql/inventory_public.sql").to_string();
        params.truncate(1);
        Some(c.db.query_one("select count(*)::bigint from shop_items where revision=$1 and item_id<>30851 and show",&[&rev]).await?.get::<_,i64>(0))
    } else if pos.is_none() {
        let statement =
            c.db.prepare_cached(&format!("SELECT count(*)::bigint FROM ({sql}) base"))
                .await?;
        Some(c.db.query_one(&statement, &params).await?.get::<_, i64>(0))
    } else {
        None
    };
    let desc = pos.is_none_or(|s| s.starts_with("d:"));
    let dir = if desc { "DESC" } else { "ASC" };
    let order: i32;
    let id: i64;
    if let Some(p) = pos {
        let bad = || fail(400, "목록 위치가 올바르지 않습니다");
        let (a, b) = p
            .strip_prefix("d:")
            .unwrap_or(p)
            .split_once(':')
            .ok_or_else(bad)?;
        if a.len() > 10 || b.len() > 19 || !a.bytes().chain(b.bytes()).all(|x| x.is_ascii_digit()) {
            return Err(bad());
        }
        order = a.parse().map_err(|_| bad())?;
        id = b.parse().map_err(|_| bad())?;
        sql.push_str(if desc {
            " AND (_sort_order,id)<($18::int,$19::bigint)"
        } else {
            " AND (_sort_order,id)>($18::int,$19::bigint)"
        });
        params.push(&order);
        params.push(&id)
    }
    let offset = if cursor.is_some() {
        0
    } else {
        (page - 1) * size
    };
    let limit = size + 1;
    sql.push_str(&format!(
        " ORDER BY _sort_order {dir},id {dir} LIMIT ${}::bigint OFFSET ${}::bigint",
        params.len() + 1,
        params.len() + 2
    ));
    params.push(&limit);
    params.push(&offset);
    let statement =
        c.db.prepare_cached(&format!("select row_to_json(q) from ({sql}) q"))
            .await?;
    let mut rows =
        c.db.query(&statement, &params)
            .await?
            .into_iter()
            .map(|r| r.get::<_, V>(0))
            .collect::<Vec<_>>();
    let more = rows.len() as i64 > size;
    rows.truncate(size as usize);
    let next = if more && cursor.is_some() {
        rows.last().map(|r| {
            format!(
                "{}{}:{}",
                if desc { "d:" } else { "" },
                r["_sort_order"],
                r["id"]
            )
        })
    } else {
        None
    };
    let mut items = rows
        .into_iter()
        .map(|mut r| {
            r.as_object_mut().unwrap().remove("_sort_order");
            characters::item(r)
        })
        .collect::<Vec<_>>();
    if owned && !public && !items.is_empty() {
        let ids = items
            .iter()
            .filter_map(|r| r["id"].as_str()?.parse::<i64>().ok())
            .collect::<Vec<_>>();
        let owners=c.values("select ci.item_id::text item_id, ci.is_private,c.id::text id,c.name from shop_character_items ci join shop_characters c on c.id=ci.character_id where c.user_id=$1 and ci.item_id=any($2::bigint[]) and ($3::bigint is null or c.id=$3) order by c.id",&[&uid,&ids,&cid]).await?;
        for item in &mut items {
            let owners = owners
                .iter()
                .filter(|r| r["item_id"] == item["id"])
                .cloned()
                .map(|mut r| {
                    r.as_object_mut().unwrap().remove("item_id");
                    r
                })
                .collect::<Vec<_>>();
            item["is_private"] =
                json!(!owners.is_empty() && owners.iter().all(|v| v["is_private"] == true));
            item["owners"] = V::Array(owners)
        }
    }
    Ok(private(
        json!({"version":rev,"items":items,"total":total,"page":page,"page_size":size,"has_more":more,"next_cursor":next}),
    ))
}

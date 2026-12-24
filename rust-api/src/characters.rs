use super::*;
use deadpool_postgres::Transaction;
use sha2::{Digest, Sha256};
use shop::private;
fn no_content() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            ("cache-control", "private, no-store"),
            ("x-robots-tag", "noindex, nofollow"),
        ],
    )
        .into_response()
}
fn member(s: &str) -> bool {
    matches!(
        s,
        "hair" | "face" | "top" | "bottom" | "shoes" | "pet" | "accessory" | "summon"
    )
}
pub fn item(mut data: V) -> V {
    let obj = data.as_object_mut().unwrap();
    let rev = obj.remove("revision").unwrap();
    let revision = rev.as_str().unwrap();
    for (k, kind) in [("thumbnail", "thumbnails"), ("model", "models")] {
        let path = obj[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| format!("/api/shop/assets/{revision}/{kind}/{s}"));
        obj.insert(k.into(), json!(path));
    }
    for (old, new) in [("item_group", "group"), ("item_subgroup", "subgroup")] {
        let value = obj.remove(old).unwrap_or_default();
        obj.insert(new.into(), value);
    }
    for k in ["id", "counterpart_id"] {
        if let Some(id) = obj[k].as_i64() {
            obj.insert(k.into(), json!(id.to_string()));
        }
    }
    if obj["is_unreleased"] == true {
        obj.insert("prices".into(), json!([]));
        obj.insert("is_new".into(), json!(false));
    }
    obj.insert("version".into(), rev);
    preview::decorate(&mut data);
    data
}
async fn state(tx: &Transaction<'_>, id: i64, rev: &str, public: bool) -> Result<V> {
    let r = tx
        .query_opt(
            "select name,sex,thumbnail_key from shop_characters where id=$1::bigint",
            &[&id],
        )
        .await?
        .ok_or_else(|| fail(404, "캐릭터를 찾을 수 없습니다"))?;
    let sex = r.get::<_, &str>(1);
    let mut ids = vec![];
    let mut private_ids = vec![];
    for row in tx.query("select item_id::text,is_private from shop_character_items where character_id=$1::bigint and (not $2::bool or not is_private) order by shop_character_items.item_id",&[&id,&public]).await?{
 let item:String=row.get(0);if row.get::<_,bool>(1){private_ids.push(item.clone())}ids.push(item)
 }
    let mut items = HashMap::new();
    for row in tx
        .query(
            include_str!("../sql/character_mains.sql"),
            &[&rev, &id, &public],
        )
        .await?
    {
        let it = item(row.get(0));
        items.insert(it["id"].as_str().unwrap().to_owned(), it);
    }
    let mut mains = vec![];
    let mut keys = vec![rev.to_owned(), sex.to_owned()];
    for row in tx.query("select slot,item_id::text from shop_character_mains where character_id=$1::bigint order by slot",&[&id]).await?{
 let slot=row.get::<_,&str>(0);let iid=row.get::<_,&str>(1);
 if let Some(it)=items.get(iid){mains.push(json!({"sex":sex,"slot":slot,"item":it}));keys.push(format!("{slot}:{iid}"))}
 }
    keys[2..].sort();
    let hash = format!("{:x}", Sha256::digest(keys.join("|").as_bytes()));
    let key = &hash[..24];
    let mut answer = json!({"character":{"id":id.to_string(),"name":r.get::<_,&str>(0),"sex":sex},"ids":ids,"mains":mains,"thumbnail_key":key});
    if !public {
        answer["private_ids"] = json!(private_ids);
        answer["thumbnail"] = json!(
            (r.get::<_, Option<&str>>(2) == Some(key))
                .then(|| format!("/api/shop/characters/{id}/thumbnail?key={key}"))
        );
    }
    Ok(answer)
}
fn parse_id(raw: &str) -> Result<i64> {
    raw.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| fail(422, "아이템 번호가 올바르지 않습니다"))
}
async fn owner(tx: &Transaction<'_>, id: i64, uid: i32, lock: bool) -> Result<String> {
    if id <= 0 {
        return Err(fail(422, "캐릭터 번호가 올바르지 않습니다"));
    }
    tx.query_opt(
        if lock {
            "select sex from shop_characters where id=$1::bigint and user_id=$2 for update"
        } else {
            "select sex from shop_characters where id=$1::bigint and user_id=$2"
        },
        &[&id, &uid],
    )
    .await?
    .map(|r| r.get(0))
    .ok_or_else(|| fail(404, "캐릭터를 찾을 수 없습니다"))
}
async fn published(tx: &Transaction<'_>, h: &str) -> Result<(String, i64, i32)> {
    let (_, key) = sharing::handle(h)?;
    let r=tx.query_opt("select l.handle,c.id::bigint,c.user_id from shop_myhome_links l join shop_characters c on c.id=l.character_id where l.handle_key=$1 and l.active",&[&key]).await?.ok_or_else(||fail(404,"존재하지 않거나 공유가 해제된 마이홈입니다"))?;
    Ok((r.get(0), r.get(1), r.get(2)))
}
async fn couple(c: &mut Ctx, uid: i32, id: i64, rev: &str) -> Result<Response> {
    let tx = c.db.transaction().await?;
    if c.method == Method::GET {
        let row=tx.query_opt("select peer.character_id::bigint from shop_couple_members m join shop_characters own on own.id=m.character_id join shop_couple_relationships r on r.id=m.relationship_id join shop_couple_members peer on peer.relationship_id=r.id and peer.character_id<>m.character_id where m.character_id=$1::bigint and own.user_id=$2 and r.status='accepted'",&[&id,&uid]).await?.ok_or_else(||fail(404,"등록된 커플이 없습니다"))?;
        let v = state(&tx, row.get(0), rev, true).await?;
        tx.commit().await?;
        return Ok(private(v));
    }
    tx.query_one("select pg_advisory_xact_lock(742113061)", &[])
        .await?;
    owner(&tx, id, uid, true).await?;
    if c.method == Method::POST && !c.route.ends_with("/accept") {
        let invalid = || fail(422, "상대 캐릭터의 마이홈 URL을 입력해주세요");
        let raw = c.b["url"].as_str().ok_or_else(invalid)?;
        let path = raw
            .strip_prefix("https://r2archive.com/myhome/")
            .ok_or_else(invalid)?
            .split(['?', '#'])
            .next()
            .unwrap()
            .trim_end_matches('/');
        if path.contains('/') || path.is_empty() {
            return Err(invalid());
        }
        let h = url::form_urlencoded::parse(format!("h={path}").as_bytes())
            .next()
            .ok_or_else(invalid)?
            .1
            .into_owned();
        let (_, other, other_uid) = published(&tx, &h).await?;
        if other == id {
            return Err(fail(422, "같은 캐릭터는 커플로 등록할 수 없습니다"));
        }
        if tx.query("select id from shop_characters where id in ($1::bigint,$2::bigint) order by id for update",&[&id,&other]).await?.len()!=2{return Err(fail(404,"캐릭터를 찾을 수 없습니다"))}
        if !tx
            .query(
                "select 1 from shop_couple_members where character_id in ($1::bigint,$2::bigint)",
                &[&id, &other],
            )
            .await?
            .is_empty()
        {
            return Err(fail(
                409,
                "이미 커플이 등록되어 있거나 진행 중인 요청이 있습니다",
            ));
        }
        let status = if uid == other_uid {
            "accepted"
        } else {
            "pending"
        };
        let rid:i64=tx.query_one("insert into shop_couple_relationships(sender_id,recipient_id,status) values($1::bigint,$2::bigint,$3) returning id::bigint",&[&id,&other,&status]).await?.get(0);
        tx.execute("insert into shop_couple_members(character_id,relationship_id) values($1::bigint,$3::bigint),($2::bigint,$3::bigint)",&[&id,&other,&rid]).await?;
        tx.commit().await?;
        let mut response = private(json!({"ok":true,"status":status}));
        *response.status_mut() = StatusCode::CREATED;
        return Ok(response);
    }
    let row=tx.query_opt("select r.id::bigint,r.recipient_id::bigint,r.status from shop_couple_members m join shop_couple_relationships r on r.id=m.relationship_id where character_id=$1::bigint for update",&[&id]).await?.ok_or_else(||fail(404,"커플 요청 또는 등록 정보를 찾을 수 없습니다"))?;
    let rid: i64 = row.get(0);
    let status: &str = row.get(2);
    if c.q
        .get("relationship_id")
        .is_some_and(|s| s.parse::<i64>().ok() != Some(rid))
        || c.q.get("expected_status").is_some_and(|s| s != status)
    {
        return Err(fail(
            409,
            "커플 정보가 변경되었습니다. 현재 상태를 다시 확인해주세요",
        ));
    }
    if c.method == Method::DELETE {
        tx.execute(
            "delete from shop_couple_members where relationship_id=$1::bigint",
            &[&rid],
        )
        .await?;
        tx.execute(
            "delete from shop_couple_relationships where id=$1::bigint",
            &[&rid],
        )
        .await?;
        tx.commit().await?;
        return Ok(no_content());
    }
    if status != "pending" || row.get::<_, i64>(1) != id {
        return Err(fail(409, "수락할 수 있는 요청이 아닙니다"));
    }
    tx.execute(
        "update shop_couple_relationships set status='accepted' where id=$1::bigint",
        &[&rid],
    )
    .await?;
    tx.commit().await?;
    Ok(private(json!({"ok":true})))
}

pub async fn run(c: &mut Ctx, body: &Bytes) -> Result<Response> {
    let p = c.route.as_str();
    let get = c.method == Method::GET;
    let delete = c.method == Method::DELETE;
    let id = c
        .path
        .get("character_id")
        .map(|s| parse_id(s))
        .transpose()?;
    let iid = c.path.get("item_id").map(|s| parse_id(s)).transpose()?;
    let public = p.starts_with("/api/share/homes/");
    let single = p.starts_with("/api/shop/items/");
    let uid = if public || single { 0 } else { c.uid()? };
    let rev = if !delete || p.contains("/items/") || p.contains("/mains/") {
        shop::catalog(c).await?["revision"]
            .as_str()
            .unwrap()
            .to_string()
    } else {
        String::new()
    };
    if p.starts_with("/api/shop/couples/") {
        return couple(c, uid, id.unwrap(), &rev).await;
    }
    let tx = if get {
        c.db.build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await?
    } else {
        c.db.transaction().await?
    };
    if public {
        let (h, cid, _) = published(&tx, &c.path["handle"]).await?;
        let mut v = state(&tx, cid, &rev, true).await?;
        v["handle"] = json!(h);
        tx.commit().await?;
        return Ok(private(v));
    }
    if single {
        let r = tx
            .query_opt(include_str!("../sql/item.sql"), &[&rev, &iid])
            .await?
            .ok_or_else(|| fail(404, "표시할 수 없는 아이템입니다"))?;
        tx.commit().await?;
        return Ok(private(item(r.get(0))));
    }
    let Some(id) = id else {
        if get {
            let mut items = vec![];
            for r in tx
                .query(
                    "select id::bigint from shop_characters where user_id=$1 order by id",
                    &[&uid],
                )
                .await?
            {
                items.push(state(&tx, r.get(0), &rev, false).await?)
            }
            tx.commit().await?;
            return Ok(private(json!({"characters":items,"limit":17})));
        }
        let (name, key) = sharing::handle(c.b["name"].as_str().unwrap_or(""))?;
        let sex = c.b["sex"]
            .as_str()
            .filter(|s| matches!(*s, "male" | "female"))
            .ok_or_else(|| fail(422, "Invalid sex"))?;
        tx.query_one("select id from users where id=$1 for update", &[&uid])
            .await?;
        if tx
            .query_one(
                "select count(*) from shop_characters where user_id=$1",
                &[&uid],
            )
            .await?
            .get::<_, i64>(0)
            >= 17
        {
            return Err(fail(409, "캐릭터는 최대 17개까지 생성할 수 있습니다"));
        }
        let row=tx.query_opt("insert into shop_characters(user_id,name,name_key,sex) values($1,$2,$3,$4) on conflict(user_id,name_key) do nothing returning id::bigint",&[&uid,&name,&key,&sex]).await?.ok_or_else(||fail(409,"이미 사용 중인 캐릭터 이름입니다"))?;
        let result = state(&tx, row.get(0), &rev, false).await?;
        tx.commit().await?;
        let mut r = private(result);
        *r.status_mut() = StatusCode::CREATED;
        return Ok(r);
    };
    if delete && iid.is_none() {
        tx.query_one("select pg_advisory_xact_lock(742113061)", &[])
            .await?;
    }
    let sex = owner(&tx, id, uid, !get).await?;
    if delete && iid.is_none() {
        tx.execute(
            "update shop_myhome_links set active=false where character_id=$1::bigint",
            &[&id],
        )
        .await?;
        tx.execute(
            "delete from shop_characters where id=$1::bigint and user_id=$2",
            &[&id, &uid],
        )
        .await?;
        tx.commit().await?;
        return Ok(no_content());
    }
    if p.ends_with("/thumbnail") {
        if get {
            let data: Option<Vec<u8>> = tx
                .query_one(
                    "select thumbnail from shop_characters where id=$1::bigint",
                    &[&id],
                )
                .await?
                .get(0);
            let bytes = data
                .filter(|b| !b.is_empty())
                .ok_or_else(|| fail(404, "썸네일을 준비 중입니다"))?;
            let tag = format!("\x22{:x}\x22", Sha256::digest(&bytes));
            let mut r = if header(&c.h, "if-none-match") == tag {
                StatusCode::NOT_MODIFIED.into_response()
            } else {
                ([("content-type", "image/webp")], bytes).into_response()
            };
            r.headers_mut()
                .insert("etag", HeaderValue::try_from(tag).unwrap());
            r.headers_mut().insert(
                "cache-control",
                HeaderValue::from_static("private, max-age=0, must-revalidate"),
            );
            return Ok(r);
        }
        if body.len() > 196608 {
            return Err(fail(413, "썸네일 용량이 큽니다"));
        }
        let err = || fail(422, "올바른 WebP 썸네일이 아닙니다");
        let dims =
            image::ImageReader::with_format(std::io::Cursor::new(body), image::ImageFormat::WebP)
                .into_dimensions()
                .map_err(|_| err())?;
        if !(1..=512).contains(&dims.0) || !(1..=768).contains(&dims.1) {
            return Err(err());
        }
        image::load_from_memory_with_format(body, image::ImageFormat::WebP).map_err(|_| err())?;
        let key = c.q.get("key").ok_or_else(err)?;
        if state(&tx, id, &rev, false).await?["thumbnail_key"] != *key {
            return Err(fail(409, "의상이 변경되었습니다"));
        }
        tx.execute(
            "update shop_characters set thumbnail=$1,thumbnail_key=$2 where id=$3::bigint",
            &[&&body[..], &key, &id],
        )
        .await?;
        tx.commit().await?;
        return Ok(no_content());
    }
    if p.ends_with("/privacy") {
        let hidden = c.b["is_private"]
            .as_bool()
            .ok_or_else(|| fail(422, "Invalid privacy"))?;
        if tx.execute("update shop_character_items set is_private=$3 where character_id=$1::bigint and item_id=$2::bigint",&[&id,&iid,&hidden]).await?==0{return Err(fail(404,"저장한 아이템을 찾을 수 없습니다"))}
    } else if p.ends_with("/items") {
        let mut ids: Vec<i64> = c.b["ids"]
            .as_array()
            .filter(|v| (1..=8).contains(&v.len()))
            .ok_or_else(|| fail(422, "Invalid items"))?
            .iter()
            .map(|v| {
                parse_id(
                    &v.as_str()
                        .map(String::from)
                        .unwrap_or_else(|| v.to_string()),
                )
            })
            .collect::<Result<_>>()?;
        ids.sort();
        ids.dedup();
        let result = tx
            .query(
                include_str!("../sql/character_available.sql"),
                &[&rev, &ids, &sex],
            )
            .await?;
        if result.len() != ids.len() {
            return Err(fail(
                422,
                "캐릭터 성별에 맞는 의상ㆍ커플링ㆍ단짝링만 저장할 수 있습니다",
            ));
        }
        let mut occupied: HashSet<String> = tx
            .query(
                include_str!("../sql/character_worn.sql"),
                &[&rev, &id, &sex],
            )
            .await?
            .iter()
            .filter_map(|r| r.get(0))
            .collect();
        for r in result {
            let iid: i64 = r.get(0);
            let slot = r.get::<_, Option<String>>(1).unwrap_or_default();
            tx.execute("insert into shop_character_items(character_id,item_id) values ($1::bigint,$2::bigint) on conflict do nothing",&[&id,&iid]).await?;
            if r.get::<_, &str>(2) == "wearable" && member(&slot) && occupied.insert(slot.clone()) {
                tx.execute("insert into shop_character_mains(character_id,slot,item_id) values ($1::bigint,$2,$3::bigint) on conflict do nothing",&[&id,&slot,&iid]).await?;
            }
        }
    } else if delete {
        let removed=tx.query("delete from shop_character_mains where character_id=$1::bigint and item_id=$2::bigint returning slot",&[&id,&iid]).await?;
        if p.contains("/items/") {
            tx.execute("delete from shop_character_items where character_id=$1::bigint and item_id=$2::bigint",&[&id,&iid]).await?;
            for old in removed {
                let slot = old.get::<_, &str>(0);
                if let Some(r) = tx
                    .query(
                        include_str!("../sql/character_worn.sql"),
                        &[&rev, &id, &sex],
                    )
                    .await?
                    .into_iter()
                    .find(|r| r.get::<_, Option<&str>>(0) == Some(slot))
                {
                    tx.execute("insert into shop_character_mains(character_id,slot,item_id) values ($1::bigint,$2,$3::bigint) on conflict do nothing",&[&id,&slot,&r.get::<_,i64>(1)]).await?;
                }
            }
        }
    } else if let Some(iid) = iid {
        let row = tx
            .query_opt(
                include_str!("../sql/character_available.sql"),
                &[&rev, &vec![iid], &sex],
            )
            .await?;
        let slot = row
            .as_ref()
            .filter(|r| r.get::<_, &str>(2) == "wearable")
            .and_then(|r| r.get::<_, Option<&str>>(1))
            .filter(|s| member(s));
        if slot.is_none()||tx.query_opt("select 1 from shop_character_items where character_id=$1::bigint and item_id=$2::bigint",&[&id,&iid]).await?.is_none(){return Err(fail(422,"저장한 꾸미기 아이템만 메인으로 지정할 수 있습니다"))}
        tx.execute("insert into shop_character_mains(character_id,slot,item_id) values ($1::bigint,$2,$3::bigint) on conflict (character_id,slot) do update set item_id=excluded.item_id",&[&id,&slot,&iid]).await?;
    }
    let result = state(&tx, id, &rev, false).await?;
    tx.commit().await?;
    Ok(private(result))
}

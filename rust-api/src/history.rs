use super::*;
use sha2::{Digest, Sha256};
use shop::private;
use std::path::PathBuf;
use tokio::fs;
fn missing() -> Fault {
    fail(404, "검색 기록을 찾을 수 없습니다.")
}
fn bad() -> Fault {
    fail(422, "Invalid request")
}
fn uuid(v: &str) -> Result<&str> {
    if v.len() != 36
        || !v.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err(bad());
    }
    Ok(v)
}
fn path(name: &str) -> Result<PathBuf> {
    if !uploads::owned(name) {
        return Err(missing());
    }
    Ok(deployment::history().join(name))
}
async fn image(row: &V, thumb: bool) -> Result<Response> {
    let p = path(row["image_key"].as_str().unwrap_or_default())?;
    let absent = || fail(404, "보관된 이미지가 없습니다.");
    if !fs::symlink_metadata(&p)
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= (80 << 20))
    {
        return Err(absent());
    }
    let mut bytes = fs::read(&p).await.map_err(|_| absent())?;
    if thumb {
        bytes = uploads::heavy(move || {
            let (im, _) = uploads::decode(&bytes, 4096)?;
            let mut v = std::io::Cursor::new(Vec::new());
            let im = if im.width() > 240 || im.height() > 360 {
                im.resize(240, 360, ::image::imageops::FilterType::Triangle)
            } else {
                im
            };
            im.write_to(&mut v, ::image::ImageFormat::WebP)
                .map_err(|_| bad())?;
            Ok(v.into_inner())
        })
        .await?
    }
    let content = if thumb {
        "image/webp"
    } else {
        match row["image_format"].as_str() {
            Some("PNG") => "image/png",
            Some("JPEG") => "image/jpeg",
            Some("WEBP") => "image/webp",
            _ => return Err(absent()),
        }
    };
    Ok((
        [
            ("cache-control", "private, no-store"),
            ("x-robots-tag", "noindex, nofollow"),
            ("content-type", content),
        ],
        bytes,
    )
        .into_response())
}
fn public(r: &mut V) {
    r.as_object_mut().unwrap().remove("image_key");
    r["image_url"] = json!(format!(
        "/api/shop/image-search/admin/history/{}/image",
        r["id"].as_str().unwrap()
    ));
}
async fn shared(c: &Ctx) -> Result<Response> {
    c.limit(120, 60, false).await?;
    let t = &c.path["token"];
    if t.len() != 80
        || !t
            .bytes()
            .all(|x| x.is_ascii_digit() || matches!(x, b'a'..=b'f'))
    {
        return Err(fail(404, "공유 결과를 찾을 수 없습니다."));
    }
    let row=c.values("select id,user_id,result,sex,slot,catalog_revision,image_key,image_format from shop_image_search_history where id=$1::text::uuid and status='completed' and result->'shares' @> $2::jsonb",&[&&t[..32],&json!([{"token":t}])]).await?.pop().ok_or_else(||fail(404,"존재하지 않거나 삭제된 공유 결과입니다."))?;
    if c.route.ends_with("/image") {
        return image(&row, false).await;
    }
    let id = row["id"].as_str().ok_or_else(missing)?;
    let r = &row["result"];
    let share = r["shares"]
        .as_array()
        .and_then(|s| s.iter().find(|v| v["token"] == t.as_str()))
        .ok_or_else(missing)?;
    let owner = c.uid.is_some_and(|uid| row["user_id"] == uid);
    let votes = if owner {
        c.values("select slot,item_id::text as item_id,value from shop_image_search_votes where search_id=$1::text::uuid",&[&id]).await?
    } else {
        vec![]
    };
    Ok(private(
        json!({"items":r["items"],"groups":r["groups"],"version":row["catalog_revision"],"sex":row["sex"],"slot":row["slot"],"shared":true,"url":share["url"],"image_url":format!("/api/shop/image-search/shared/{t}/image"),"selected_ids":share["selected_ids"],"search_id":owner.then_some(id),"votes":votes,"preview_votes":if owner{r.get("preview_votes").cloned().unwrap_or(json!([]))}else{json!([])}}),
    ))
}
fn slot(s: &str) -> bool {
    matches!(s, "hair" | "top" | "bottom" | "shoes")
}
fn item(v: &V) -> Result<&str> {
    v.as_str()
        .filter(|s| {
            (1..=18).contains(&s.len())
                && !s.starts_with('0')
                && s.bytes().all(|x| x.is_ascii_digit())
        })
        .ok_or_else(bad)
}
async fn mutate(c: &mut Ctx) -> Result<Response> {
    let uid = c.uid()?;
    let publish = c.route.ends_with("/share");
    let preview = c.route.ends_with("/preview-votes");
    c.limit(if publish { 30 } else { 120 }, 60, false).await?;
    let id = uuid(&c.path["search_id"])?;
    let b = &c.b;
    let val = if publish {
        0
    } else {
        b["value"]
            .as_i64()
            .filter(|x| (-1..=1).contains(x))
            .ok_or_else(bad)? as i32
    };
    let tx = c.db.transaction().await?;
    let row=tx.query_opt("select status,result,sex,catalog_revision from shop_image_search_history where id=$1::text::uuid and user_id=$2 for update",&[&id,&uid]).await?.ok_or_else(missing)?;
    if row.get::<_, String>(0) != "completed" {
        return Err(fail(409, "검색 완료 후 평가할 수 있습니다."));
    }
    let result: V = row.get(1);
    let mut candidates = HashMap::new();
    for group in result["groups"].as_array().into_iter().flatten() {
        for i in group["items"].as_array().into_iter().flatten() {
            if let (Some(k), Some(s)) = (i["id"].as_str(), group["slot"].as_str()) {
                candidates.insert(
                    k,
                    (
                        s,
                        i["preview_available"] == true
                            && i["model"].as_str().is_some_and(|m| !m.is_empty()),
                    ),
                );
            }
        }
    }
    if !publish && !preview {
        let s = b["slot"].as_str().filter(|s| slot(s)).ok_or_else(bad)?;
        let k = item(&b["item_id"])?;
        let n = k.parse::<i64>().map_err(|_| bad())?;
        if !candidates.get(k).is_some_and(|v| v.0 == s) {
            return Err(fail(
                422,
                "이 검색 결과에 포함된 아이템만 평가할 수 있습니다.",
            ));
        }
        if val == 0 {
            tx.execute("delete from shop_image_search_votes where search_id=$1::text::uuid and slot=$2 and item_id=$3::bigint",&[&id,&s,&n]).await?;
        } else {
            tx.execute("insert into shop_image_search_votes(search_id,slot,item_id,user_id,value) values($1::text::uuid,$2,$3::bigint,$4,$5::int) on conflict(search_id,slot,item_id) do update set value=excluded.value,updated_at=now()",&[&id,&s,&n,&uid,&val]).await?;
        }
        tx.commit().await?;
        return Ok(private(json!({"slot":s,"item_id":k,"value":val})));
    }
    let key = if publish { "selected_ids" } else { "item_ids" };
    let input = b.get(key).cloned().unwrap_or(json!([]));
    let list = input
        .as_array()
        .filter(|a| a.len() <= 4 && (publish || !a.is_empty()))
        .ok_or_else(bad)?;
    let mut ids = list.iter().map(item).collect::<Result<Vec<_>>>()?;
    ids.sort_unstable();
    ids.dedup();
    let mut parts = HashSet::new();
    let valid = ids.iter().all(|i| {
        candidates.get(i).is_some_and(|(s, p)| {
            parts.insert(*s);
            publish || *p
        })
    });
    if preview {
        if !valid || ids.len() != list.len() {
            return Err(fail(
                422,
                "이 검색 결과에서 미리보기 가능한 아이템만 평가할 수 있습니다.",
            ));
        }
        if parts.len() != ids.len() {
            return Err(fail(422, "부위별로 한 아이템만 평가할 수 있습니다."));
        }
        ids.sort_by_key(|k| k.parse::<i64>().unwrap());
        let mut votes = result["preview_votes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let v = json!(ids);
        let prev = votes
            .iter()
            .find(|r| r["item_ids"] == v)
            .map(|r| r["created_at"].clone());
        if val != 0 && prev.is_none() && votes.len() >= 64 {
            return Err(fail(
                422,
                "이 검색에서 평가할 수 있는 의상 조합 수를 초과했습니다.",
            ));
        }
        votes.retain(|r| r["item_ids"] != v);
        let now = chrono::Local::now().to_rfc3339();
        let saved = json!({"item_ids":v,"value":val,"updated_at":now});
        if val != 0 {
            let mut vote = saved.clone();
            vote["created_at"] = prev.unwrap_or(json!(now));
            votes.push(vote)
        }
        tx.execute("update shop_image_search_history set result=jsonb_set(result,'{preview_votes}',$1) where id=$2::text::uuid",&[&V::Array(votes),&id]).await?;
        tx.commit().await?;
        return Ok(private(saved));
    }
    if !valid || parts.len() != ids.len() {
        return Err(fail(
            422,
            "검색 결과에서 부위별로 한 아이템만 선택해주세요.",
        ));
    }
    let mut shares = result["shares"].as_array().cloned().unwrap_or_default();
    let v = json!(ids);
    if let Some(s) = shares.iter().find(|s| s["selected_ids"] == v) {
        return Ok(private(json!({"url":s["url"]})));
    }
    if shares.len() >= 32 {
        return Err(fail(
            422,
            "이 검색에서 저장할 수 있는 공유 결과 수를 초과했습니다.",
        ));
    }
    let token = format!(
        "{}{:032x}{:016x}",
        id.replace('-', ""),
        rand::random::<u128>(),
        rand::random::<u64>()
    );
    let target = sharing::target(&format!(
        "/shop?imageResult={token}&v={}&sex={}",
        row.get::<_, String>(3),
        row.get::<_, String>(2)
    ))?;
    let hash = format!("{:x}", Sha256::digest(target.as_bytes()));
    for _ in 0..32 {
        let code: String = (0..4)
            .map(|_| b"abcdefghijklmnopqrstuvwxyz0123456789"[rand::random_range(0..36)] as char)
            .collect();
        if tx.execute("insert into shop_short_links(code,target,target_hash) values($1,$2,$3) on conflict do nothing",&[&code,&target,&hash]).await?==1{
 let url=format!("https://r2archive.com/short/{code}");
 shares.push(json!({"token":token,"selected_ids":ids,"url":url}));
 tx.execute("update shop_image_search_history set result=jsonb_set(result,'{shares}',$1) where id=$2::text::uuid",&[&V::Array(shares),&id]).await?;
 tx.commit().await?;return Ok(private(json!({"url":url})))
 }
    }
    Err(fail(
        503,
        "짧은 URL을 생성하지 못했습니다. 다시 시도해주세요.",
    ))
}
async fn list(c: &Ctx) -> Result<Response> {
    let param = |k: &str| c.q.get(k).map(String::as_str).unwrap_or("");
    let count =
        c.q.get("limit")
            .map_or(Ok(24), |v| v.parse::<usize>())
            .map_err(|_| bad())?;
    if !(1..=60).contains(&count) {
        return Err(bad());
    }
    let vote = match param("vote") {
        "like" => 1,
        "dislike" => -1,
        "" => 0,
        _ => return Err(bad()),
    };
    let before = c.q.get("before").map(|v| uuid(v)).transpose()?;
    let mut rows=c.values("SELECT h.id,h.user_id,(h.diagnostics ? 'guest_id') AS is_guest,h.created_at,h.completed_at,h.status,h.sex,h.slot,h.catalog_revision,h.model,
 h.image_bytes,h.original_filename,h.review_status,h.review_version,h.error,COALESCE(h.result->'preview_votes','[]'::jsonb) AS preview_votes,
 (SELECT count(*) FROM shop_image_search_votes v WHERE v.search_id=h.id AND value=1) AS likes,
 (SELECT count(*) FROM shop_image_search_votes v WHERE v.search_id=h.id AND value=-1) AS dislikes,
 (SELECT count(*) FROM shop_image_search_examples e WHERE e.search_id=h.id) AS example_count
 FROM shop_image_search_history h WHERE ($1='' or h.review_status=$1) and ($2='' or h.sex=$2) and ($3='' or h.slot=$3) and ($4::int=0 or exists(select 1 from shop_image_search_votes v where v.search_id=h.id and v.value=$4)) and ($5::text is null or (h.created_at,h.id)<(select created_at,id from shop_image_search_history where id=$5::text::uuid)) order by h.created_at desc,h.id desc limit $6",&[&param("status"),&param("sex"),&param("slot"),&vote,&before,&(count as i64+1)]).await?;
    let more = rows.len() > count;
    rows.truncate(count);
    for r in &mut rows {
        public(r)
    }
    let stats=c.values("select count(*) as total,coalesce(sum(image_bytes),0) as image_bytes,count(*) filter(where review_status='pending') as pending,count(*) filter(where review_status='approved') as approved,(select count(*) from shop_image_search_examples) as examples,(select generation from shop_image_search_training_state where id=1) as generation from shop_image_search_history",&[]).await?.pop();
    let next = if more {
        rows.last().map(|v| &v["id"])
    } else {
        None
    };
    Ok(private(
        json!({"items":rows,"has_more":more,"next_cursor":next,"stats":stats}),
    ))
}
async fn admin(c: &mut Ctx, uri: &Uri) -> Result<Response> {
    c.check().await?;
    if c.route.ends_with("/history") {
        return list(c).await;
    }
    if c.route.ends_with("/feedback") {
        let ids = url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
            .filter(|p| p.0 == "ids")
            .map(|(_, v)| uuid(&v).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        if !(1..=60).contains(&ids.len()) {
            return Err(bad());
        }
        let rows=c.values("select h.id,count(*) filter(where v.value=1) likes,count(*) filter(where v.value=-1) dislikes,
 coalesce(jsonb_agg(jsonb_build_object('slot',v.slot,'item_id',v.item_id::text,'value',v.value,'updated_at',v.updated_at) order by v.slot,v.item_id) filter(where v.value is not null),'[]') votes,
 coalesce(h.result->'preview_votes','[]'::jsonb) preview_votes
 from shop_image_search_history h left join shop_image_search_votes v on v.search_id=h.id where h.id=any($1::text[]::uuid[]) group by h.id order by h.id",&[&ids]).await?;
        return Ok(private(json!({"items":rows})));
    }
    let id = uuid(&c.path["search_id"])?;
    if c.method == Method::GET {
        let img = c.route.ends_with("/image");
        let mut r = c
            .values(
                "select * from shop_image_search_history where id=$1::text::uuid",
                &[&id],
            )
            .await?
            .pop()
            .ok_or_else(|| {
                if img {
                    fail(404, "이미지를 찾을 수 없습니다.")
                } else {
                    missing()
                }
            })?;
        if img {
            return image(
                &r,
                c.q.get("thumbnail")
                    .is_some_and(|s| s == "true" || s == "1"),
            )
            .await;
        }
        for (k, sql) in [
            (
                "votes",
                "select slot,item_id::text as item_id,value,updated_at from shop_image_search_votes where search_id=$1::text::uuid order by slot,item_id",
            ),
            (
                "actions",
                "select action,item_ids,created_at from shop_image_search_actions where search_id=$1::text::uuid order by id",
            ),
            (
                "reviews",
                "select version,reviewer_id,decision,labels,notes,created_at from shop_image_search_reviews where search_id=$1::text::uuid order by version",
            ),
        ] {
            r[k] = V::Array(c.values(sql, &[&id]).await?);
        }
        public(&mut r);
        return Ok(private(r));
    }
    let uid = c.uid()?;
    let tx = c.db.transaction().await?;
    let row:V=tx.query_opt("select row_to_json(h) from shop_image_search_history h where id=$1::text::uuid for update",&[&id]).await?.ok_or_else(missing)?.get(0);
    if c.method == Method::DELETE {
        let p = path(row["image_key"].as_str().ok_or_else(missing)?)?;
        let tmp = p.with_extension(format!("deleting-{:032x}", rand::random::<u128>()));
        tx.execute(
            "delete from shop_image_search_history where id=$1::text::uuid",
            &[&id],
        )
        .await?;
        tx.execute(
            "update shop_image_search_training_state set generation=generation+1 where id=1",
            &[],
        )
        .await?;
        let moved = match fs::symlink_metadata(&p).await {
            Ok(m) if m.is_file() => {
                fs::rename(&p, &tmp)
                    .await
                    .map_err(|_| fail(503, "storage unavailable"))?;
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            _ => return Err(missing()),
        };
        if let Err(e) = tx.commit().await {
            if moved {
                let _ = fs::rename(tmp, p).await;
            }
            return Err(e.into());
        }
        if moved && fs::remove_file(tmp).await.is_err() {
            return Ok(private(
                json!({"deleted":true,"warning":"기록은 삭제됐지만 보관 파일 정리가 필요합니다."}),
            ));
        }
        return Ok(private(json!({"deleted":true})));
    }
    let expected = c.b["expected_version"]
        .as_i64()
        .filter(|v| (0..i32::MAX as i64).contains(v))
        .ok_or_else(bad)? as i32;
    if row["review_version"] != expected {
        return Err(fail(
            409,
            "다른 검수 내용이 반영됐습니다. 기록을 다시 열어주세요.",
        ));
    }
    let decision = c.b["decision"].as_str().ok_or_else(bad)?;
    let notes = c.b["notes"].as_str().unwrap_or("");
    if notes.chars().count() > 2000 || !matches!(decision, "excluded" | "approved") {
        return Err(bad());
    }
    let mut verified = json!({});
    let mut examples = vec![];
    if decision == "approved" {
        let labels = c.b["labels"]
            .as_object()
            .filter(|m| !m.is_empty())
            .ok_or_else(|| fail(422, "최소 한 부위의 정답을 지정해주세요."))?;
        if !labels.keys().all(|k| slot(k)) {
            return Err(fail(422, "지원하지 않는 부위입니다."));
        }
        if row["slot"] != "all" && !labels.keys().all(|k| row["slot"] == k.as_str()) {
            return Err(fail(422, "이 검색에서 분석한 부위만 승인할 수 있습니다."));
        }
        if labels.len() > 4 {
            return Err(bad());
        }
        let file = path(row["image_key"].as_str().ok_or_else(missing)?)?;
        for (s, l) in labels {
            let k = item(&l["item_id"])?;
            let n = k.parse::<i64>().map_err(|_| bad())?;
            let wrong = || fail(422, "정답 아이템의 부위와 성별을 확인해주세요.");
            let data: V = tx
                .query_opt(
                    include_str!("../sql/item.sql"),
                    &[&row["catalog_revision"].as_str().ok_or_else(missing)?, &n],
                )
                .await?
                .ok_or_else(wrong)?
                .get(0);
            if data["slot"] != s.as_str()
                || data["sex"] != "common" && data["sex"] != row["sex"]
                || !data["thumbnail"].is_string()
            {
                return Err(wrong());
            }
            let region = if l["region"].is_object() {
                l["region"].clone()
            } else {
                row["diagnostics"]["localization"][s].clone()
            };
            let (encoder, vector) = outfit::vector(file.clone(), region.clone()).await?;
            verified[s] = json!({"item_id":k,"name":data["name"],"region":region});
            examples.push((s, n, data, region, encoder, vector));
        }
    }
    tx.execute(
        "delete from shop_image_search_examples where search_id=$1::text::uuid",
        &[&id],
    )
    .await?;
    for (s, n, data, region, encoder, vector) in &examples {
        tx.execute("insert into shop_image_search_examples(search_id,slot,item_id,sex,thumbnail,source_sha256,encoder_sha256,feature,region) values($1::text::uuid,$2,$3::bigint,$4,$5,$6,$7,$8,$9)",&[&id,s,n,&data["sex"].as_str(),&data["thumbnail"].as_str(),&row["source_sha256"].as_str(),encoder,vector,region]).await?;
    }
    tx.execute("update shop_image_search_history set review_status=$1,review_version=review_version+1,review_labels=$5,review_notes=$2,reviewed_by=$3,reviewed_at=now() where id=$4::text::uuid",&[&decision,&notes,&uid,&id,&verified]).await?;
    tx.execute("insert into shop_image_search_reviews(search_id,version,reviewer_id,decision,labels,notes) values($1::text::uuid,$2,$3,$4,$6,$5)",&[&id,&(expected+1),&uid,&decision,&notes,&verified]).await?;
    let generation:i64=tx.query_one("update shop_image_search_training_state set generation=generation+1 where id=1 returning generation::bigint",&[]).await?.get(0);
    tx.commit().await?;
    Ok(private(
        json!({"status":decision,"review_version":expected+1,"examples":examples.len(),"generation":generation}),
    ))
}
pub async fn run(c: &mut Ctx, uri: &Uri) -> Result<Response> {
    if c.route.contains("/admin/") {
        admin(c, uri).await
    } else if c.route.contains("/shared/") {
        shared(c).await
    } else {
        mutate(c).await
    }
}

use super::*;
use sha2::{Digest, Sha256};
use shop::private;
use unicode_normalization::UnicodeNormalization;
pub fn handle(s: &str) -> Result<(String, String)> {
    let h: String = s.nfc().collect();
    if !(1..=20).contains(&h.len())||!h.chars().all(|c|c.is_ascii_alphanumeric()||matches!(c,'\u{1100}'..='\u{11ff}'|'\u{3130}'..='\u{318f}'|'\u{ac00}'..='\u{d7af}'|'['|']'|'_'|'-')){return Err(fail(422,"ID는 영어ㆍ숫자ㆍ한글ㆍ[ㆍ]ㆍ-ㆍ_만 사용할 수 있으며 최대 20byte입니다"))}
    let key = h.to_ascii_lowercase();
    Ok((h, key))
}
fn number(n: f64) -> String {
    if n.fract() == 0.0 {
        return format!("{n:.0}");
    }
    let digits = n.abs().log10().floor() as i32;
    if digits < -4 {
        let s = format!("{n:.7e}");
        let (sig, exp) = s.split_once('e').unwrap();
        format!(
            "{}e{:+03}",
            sig.trim_end_matches('0').trim_end_matches('.'),
            exp.parse::<i32>().unwrap()
        )
    } else {
        format!("{:.*}", (7 - digits) as usize, n)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}
pub fn target(raw: &str) -> Result<String> {
    let (path, query) = raw.split_once('?').unwrap_or((raw, ""));
    if path != "/shop" || raw.contains('#') || raw.chars().count() > 4096 {
        return Err(fail(422, "상점 공유 URL만 저장할 수 있습니다"));
    }
    if query.split('&').count() > 48 {
        return Err(fail(422, "공유 URL이 올바르지 않습니다"));
    }
    let mut fields = std::collections::BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if fields.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(fail(422, "공유 URL에 중복된 항목이 있습니다"));
        }
    }
    if fields.contains_key("imageResult")
        && fields
            .keys()
            .any(|s| !matches!(s.as_str(), "imageResult" | "v" | "sex"))
    {
        return Err(fail(422, "이미지 검색 결과 URL이 올바르지 않습니다"));
    }
    for (k, v) in fields.iter_mut() {
        let hex = || {
            v.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        };
        let valid = match k.as_str() {
            "sex" | "partnerSex" => matches!(v.as_str(), "male" | "female"),
            "view" => matches!(v.as_str(), "preview" | "couple"),
            "pair" => matches!(v.as_str(), "0" | "1"),
            "price" => {
                (1..=8).contains(&v.len())
                    && v.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            }
            "v" => (12..=64).contains(&v.len()) && hex(),
            "imageResult" => v.len() == 80 && hex(),
            "angle" | "zoom" | "panX" | "panY" => {
                let (low, high) = match k.as_str() {
                    "angle" => (0., 360.),
                    "zoom" => (75., 135.),
                    _ => (-75., 75.),
                };
                let n = v
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && (low..=high).contains(n))
                    .ok_or_else(|| fail(422, "카메라 값이 올바르지 않습니다"))?;
                *v = number(n);
                true
            }
            _ => {
                (k == "item"
                    || matches!(
                        k.strip_prefix("partner_").unwrap_or(k),
                        "hair"
                            | "face"
                            | "top"
                            | "bottom"
                            | "shoes"
                            | "pet"
                            | "accessory"
                            | "summon"
                    ))
                    && (1..=12).contains(&v.len())
                    && v.bytes().all(|b| b.is_ascii_digit())
            }
        };
        if !valid {
            return Err(fail(422, "공유 URL 항목이 올바르지 않습니다"));
        }
    }
    if fields.is_empty() {
        return Ok("/shop".into());
    }
    Ok(format!(
        "/shop?{}",
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
    ))
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let p = c.route.as_str();
    if p.ends_with("/short") {
        c.limit(60, 60, false).await?;
        let t = target(c.b["target"].as_str().unwrap_or(""))?;
        let hash = format!("{:x}", Sha256::digest(t.as_bytes()));
        for _ in 0..32 {
            let code: String = (0..4)
                .map(|_| b"abcdefghijklmnopqrstuvwxyz0123456789"[rand::random_range(0..36)] as char)
                .collect();
            let existing =
                c.db.query_opt(
                    "select code from shop_short_links where target_hash=$1",
                    &[&hash],
                )
                .await?;
            if existing.is_some()||c.db.execute("insert into shop_short_links(code,target,target_hash) values($1,$2,$3) on conflict do nothing",&[&code,&t,&hash]).await?>0{
 let key=existing.map_or(code,|r|r.get(0));
 return Ok(private(json!({"url":format!("https://r2archive.com/short/{key}")})))
 }
        }
        return Err(fail(
            503,
            "짧은 URL을 생성하지 못했습니다. 다시 시도해주세요",
        ));
    }
    if let Some(key) = c.path.get("code") {
        c.limit(120, 60, false).await?;
        let missing = || fail(404, "존재하지 않거나 만료된 공유 URL입니다");
        if key.len() != 4
            || !key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(missing());
        }
        let row =
            c.db.query_opt("select target from shop_short_links where code=$1", &[&key])
                .await?
                .ok_or_else(missing)?;
        return Ok(private(json!({"target":target(row.get(0))?})));
    }
    let uid = c.uid()?;
    let check = p.ends_with("/check");
    let write = c.method == Method::PUT;
    if check {
        c.limit(60, 60, false).await?
    } else if write {
        c.limit(20, 60, false).await?
    }
    let id = if write {
        c.b["character_id"].as_i64()
    } else {
        c.q.get("character_id").and_then(|s| s.parse::<i64>().ok())
    };
    if id.is_none() && !check && c.method == Method::GET {
        return Ok(private(json!({"handle":V::Null})));
    }
    if id.is_none() && !check || id.is_some_and(|i| i < 1) {
        return Err(fail(422, "캐릭터 번호가 올바르지 않습니다"));
    }
    let tx = c.db.transaction().await?;
    if let Some(id) = id
        && tx
            .query_opt(
                "select id from shop_characters where id=$1::bigint and user_id=$2 for update",
                &[&id, &uid],
            )
            .await?
            .is_none()
    {
        return Err(fail(404, "캐릭터를 찾을 수 없습니다"));
    }
    let value = if check {
        let (h, key) = handle(c.q.get("handle").map_or("", String::as_str))?;
        let result=tx.query_opt("select user_id,character_id::bigint,active from shop_myhome_links where handle_key=$1",&[&key]).await?;
        let available = result.is_none_or(|r| {
            r.get::<_, i32>(0) == uid && (!r.get::<_, bool>(2) || Some(r.get::<_, i64>(1)) == id)
        });
        json!({"handle":h,"available":available})
    } else if c.method == Method::DELETE {
        tx.execute("update shop_myhome_links set active=false where character_id=$1::bigint and user_id=$2",&[&id,&uid]).await?;
        json!({"handle":V::Null})
    } else {
        let row = tx
            .query_opt(
                "select handle from shop_myhome_links where character_id=$1::bigint and active",
                &[&id],
            )
            .await?;
        if write {
            let (h, key) = handle(c.b["handle"].as_str().unwrap_or(""))?;
            let saved = if let Some(r) = row {
                r.get::<_, String>(0)
            } else {
                tx.query_opt("insert into shop_myhome_links(handle_key,handle,user_id,character_id) values ($1,$2,$3,$4::bigint) on conflict(handle_key) do update set active=true,character_id=excluded.character_id where shop_myhome_links.user_id=excluded.user_id and (not shop_myhome_links.active or shop_myhome_links.character_id=excluded.character_id) returning handle",&[&key,&h,&uid,&id]).await?.ok_or_else(||fail(409,"이미 사용 중인 ID입니다"))?.get(0)
            };
            let part = url::form_urlencoded::byte_serialize(saved.as_bytes()).collect::<String>();
            json!({"handle":saved,"url":format!("https://r2archive.com/myhome/{part}")})
        } else {
            json!({"handle":row.map(|r|r.get::<_,String>(0))})
        }
    };
    tx.commit().await?;
    Ok(private(value))
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn normalize() {
        assert_eq!(
            target("/shop?zoom=87.5&hair=3").unwrap(),
            "/shop?hair=3&zoom=87.5"
        );
        for bad in [
            "//other.invalid/shop",
            "/shop?price=1&price=9",
            "/shop?angle=NaN",
            "/shop?other=2",
            "/shop#x",
        ] {
            assert!(target(bad).is_err())
        }
    }
}

use super::*;
use std::{sync::Arc, time::SystemTime};
type Cached = (SystemTime, u64, Arc<V>);
static CACHE: StdMutex<[Option<Cached>; 3]> = StdMutex::new([None, None, None]);
tokio::task_local! {static SHOP: [Arc<V>;3];}
fn hex(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn file(s: &str, suffix: &str) -> bool {
    s.strip_suffix(suffix)
        .is_some_and(|n| n.len() == 64 && hex(n))
}
fn asset(v: &V) -> bool {
    v.as_str().is_some_and(|s| file(s, ".json.gz"))
}
fn effect(v: &V) -> bool {
    asset(&v["model"]) && asset(&v["animation"]) && v.get("particles").is_none_or(asset)
}
fn timed(v: &V) -> bool {
    v["duration"].as_f64().is_some_and(|t| t > 0. && t <= 180.)
}
fn motion(v: &V) -> bool {
    asset(&v["motion"])
        && v["audio"]
            .as_str()
            .is_some_and(|s| file(s, ".mp3") || file(s, ".ogg"))
        && timed(v)
        && v.get("ornament").is_none_or(effect)
        && v.get("effects").is_none_or(|e| {
            e.as_array().is_some_and(|a| {
                a.len() <= 8
                    && a.iter().all(|item| {
                        effect(item) && matches!(item["sex"].as_str(), Some("female" | "male"))
                    })
            })
        })
}
fn section(v: &V, check: fn(&V) -> bool) -> bool {
    v.as_object().is_some_and(|x| {
        x.len() <= 1000
            && x.iter().all(|(k, t)| {
                (1..=12).contains(&k.len()) && k.bytes().all(|d| d.is_ascii_digit()) && check(t)
            })
    })
}
fn valid(i: usize, v: &V) -> bool {
    let Some(revision) = v["revision"].as_str() else {
        return false;
    };
    if !hex(revision) {
        return false;
    }
    match i {
        0 => {
            revision.len() == 20
                && v["schema"] == "shop-couple-motion-v1"
                && asset(&v["bindings"])
                && section(&v["rings"], motion)
        }
        1 => {
            revision.len() == 20
                && v["schema"] == "shop-couple-preview-extension-v1"
                && v.get("motions").is_none_or(|s| section(s, motion))
                && v.get("ornaments").is_none_or(|s| section(s, effect))
                && v.get("effects")
                    .is_none_or(|s| section(s, |e| effect(e) && timed(e)))
        }
        _ => {
            (12..=64).contains(&revision.len())
                && v["schema"] == "shop-static-pose-v1"
                && v["models"]
                    .as_object()
                    .is_some_and(|a| a.iter().all(|(k, t)| file(k, ".json.gz") && asset(t)))
        }
    }
}
fn read(i: usize) -> Option<Arc<V>> {
    let path = deployment::shop().join(
        [
            "couple-catalog.json",
            "couple-preview-extension.json",
            "pose-catalog.json",
        ][i],
    );
    let meta = path.symlink_metadata().ok()?;
    let limit = if i == 2 { 8 << 20 } else { 1 << 20 };
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let modified = meta.modified().ok()?;
    if let Some((m, l, v)) = &CACHE.lock().ok()?[i] {
        if *m == modified && *l == meta.len() {
            return Some(v.clone());
        }
    }
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut b)
        .ok()?;
    if b.len() as u64 != meta.len() {
        return None;
    }
    let v: V = serde_json::from_slice(&b).ok()?;
    let v = Arc::new(if valid(i, &v) { v } else { V::Null });
    CACHE.lock().ok()?[i] = Some((modified, meta.len(), v.clone()));
    Some(v)
}
pub async fn serve(req: Request, next: Next) -> Response {
    let p = req.uri().path();
    if (!p.starts_with("/api/shop/") && !p.starts_with("/api/share/homes/"))
        || p.starts_with("/api/shop/assets/")
    {
        return next.run(req).await;
    }
    let manifests =
        tokio::task::spawn_blocking(|| std::array::from_fn(|i| read(i).unwrap_or_default()))
            .await
            .unwrap_or_default();
    SHOP.scope(manifests, next.run(req)).await
}
fn url(rev: &V, kind: &str, name: &V) -> V {
    json!(format!(
        "/api/shop/assets/{}/{}/{}",
        rev.as_str().unwrap(),
        kind,
        name.as_str().unwrap()
    ))
}
fn fx(rev: &V, x: &V) -> V {
    let mut v = json!({"model":url(rev,"models",&x["model"]),"animation":url(rev,"motions",&x["animation"])});
    if let Some(s) = x.get("particles") {
        v["particles"] = url(rev, "motions", s)
    }
    v
}
pub fn effect_ids() -> Vec<i64> {
    SHOP.with(|m| {
        m[1]["effects"]
            .as_object()
            .into_iter()
            .flat_map(|a| a.keys())
            .filter_map(|k| k.parse().ok())
            .collect()
    })
}
fn pose(v: &mut V, poses: &V) -> bool {
    let Some(k) = v.as_str().and_then(|u| u.rsplit('/').next()) else {
        return false;
    };
    if let Some(file) = poses["models"].get(k) {
        *v = url(&poses["revision"], "models", file);
        true
    } else {
        false
    }
}
pub fn bases(v: &mut V) {
    SHOP.with(|m| {
        let mut replaced = false;
        if let Some(b) = v["bases"].as_object_mut() {
            for val in b.values_mut() {
                replaced |= pose(val, &m[2])
            }
        }
        if replaced {
            v["texture_revision"] = m[2]["revision"].clone()
        }
    })
}
pub fn decorate(v: &mut V) {
    SHOP.with(|m|{
        let [base,ext,poses]=m;
        pose(&mut v["model"],poses);
        let id=v["id"].as_str().unwrap_or_default().to_owned();
        if v["category"]=="507" {v["couple_preview"]=V::Null}
        else if let Some(e)=ext["effects"].get(&id){
            let mut f=fx(&ext["revision"],e);
            f["duration"]=e["duration"].clone();
            v["effect_preview"]=f;
        }
        if base.is_null()||!matches!(v["category"].as_str(),Some("507"|"504")){return}
        let (rev,x)=if let Some(x)=base["rings"].get(&id){(&base["revision"],x)}
            else if let Some(x)=ext["motions"].get(&id){(&ext["revision"],x)}
            else{return};
        let mut p=json!({"motion":url(rev,"motions",&x["motion"]),"bindings":url(&base["revision"],"motions",&base["bindings"]),"duration":x["duration"],"audio":url(rev,"audio",&x["audio"])});
        if let Some(e)=ext["ornaments"].get(&id){p["ornament"]=fx(&ext["revision"],e)}
        else if let Some(e)=x.get("ornament"){p["ornament"]=fx(rev,e)}
        if let Some(e)=x["effects"].as_array().filter(|a|!a.is_empty()){
            p["effects"]=V::Array(e.iter().map(|f|{let mut item=fx(rev,f);item["sex"]=f["sex"].clone();item}).collect());
        }
        v["couple_preview"]=p;
    })
}
#[test]
fn invalid_paths_are_unusable() {
    assert!(!file("../file.json.gz", ".json.gz"));
    assert!(!timed(&json!({"duration":181})));
    assert!(!valid(
        1,
        &json!({"schema":"shop-couple-preview-extension-v1","revision":"a".repeat(20),"effects":{"12":{"model":"../../x","duration":5}}})
    ));
}

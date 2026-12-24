use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgb, RgbImage, imageops};
use rand::{SeedableRng, seq::SliceRandom};
use sha2::{Digest, Sha256};
use std::{fs, io::Cursor, path::PathBuf};
static CACHE: StdMutex<Vec<(String, Instant, V)>> = StdMutex::new(Vec::new());
static BUSY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
fn root() -> PathBuf {
    deployment::shop().join("image-search")
}
pub fn configured() -> bool {
    (if deployment::DEPLOY {
        env::var("OPENAI_API_KEY").is_ok_and(|k| !k.trim().is_empty())
    } else {
        env::var("TRIAL_ANALYSIS").as_deref() == Ok("fixture")
    }) && root().join("outfit-manifest.json").is_file()
}
fn bad() -> Fault {
    fail(422, "원본 이미지와 정답 부위의 영역을 확인해주세요.")
}
fn failed() -> Fault {
    fail(
        503,
        "이미지 분석을 완료하지 못했습니다. 잠시 후 다시 시도해주세요.",
    )
}
fn unavailable() -> Fault {
    fail(
        503,
        "이미지 분석 서비스가 응답하지 않습니다. 잠시 후 다시 시도해주세요.",
    )
}
const BG: Rgb<u8> = Rgb([31, 46, 64]);
struct Part {
    crop: RgbImage,
    rgb: RgbImage,
    mask: Vec<bool>,
}
fn region(im: &RgbImage, info: &V) -> Result<Part> {
    let (w, h) = im.dimensions();
    let point = |x: &V, y: &V| -> Result<(i32, i32)> {
        let val = |v: &V, n: u32| {
            v.as_f64()
                .filter(|p| (0.0..=1000.).contains(p))
                .map(|p| (p * n as f64 / 1000.).round_ties_even() as i32)
                .ok_or_else(bad)
        };
        Ok((val(x, w)?, val(y, h)?))
    };
    let b = info["bbox_xyxy"]
        .as_array()
        .filter(|v| v.len() == 4)
        .ok_or_else(bad)?;
    let (x, y) = point(&b[0], &b[1])?;
    let (r, d) = point(&b[2], &b[3])?;
    if r - x < 2 || d - y < 2 {
        return Err(bad());
    }
    let pts = info["polygon_xy"]
        .as_array()
        .filter(|p| (3..=64).contains(&p.len()))
        .ok_or_else(bad)?
        .iter()
        .map(|p| {
            if p.as_array().is_none_or(|a| a.len() != 2) {
                return Err(bad());
            }
            point(&p[0], &p[1])
        })
        .collect::<Result<Vec<_>>>()?;
    let crop =
        imageops::crop_imm(im, x as u32, y as u32, (r - x) as u32, (d - y) as u32).to_image();
    let mut rgb = RgbImage::from_pixel(crop.width(), crop.height(), BG);
    let mut mask = vec![false; (crop.width() * crop.height()) as usize];
    for j in y..d {
        let mut hits = vec![];
        for i in 0..pts.len() {
            let (a, b) = pts[i];
            let (u, v) = pts[(i + 1) % pts.len()];
            if (b > j) != (v > j) {
                hits.push(a as f64 + (u - a) as f64 * (j - b) as f64 / (v - b) as f64)
            }
        }
        hits.sort_by(f64::total_cmp);
        for pair in hits.chunks_exact(2) {
            for col in x.max(pair[0].ceil() as i32)..=(r - 1).min(pair[1].floor() as i32) {
                let (px, py) = ((col - x) as u32, (j - y) as u32);
                mask[(py * rgb.width() + px) as usize] = true;
                rgb.put_pixel(px, py, *crop.get_pixel(px, py));
            }
        }
    }
    Ok(Part { rgb, crop, mask })
}
pub async fn vector(file: PathBuf, region_info: V) -> Result<(String, Vec<u8>)> {
    uploads::heavy(move || {
        if !file
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 8 << 20)
        {
            return Err(bad());
        }
        let (im, _) = engine::decoded(&fs::read(file).map_err(|_| bad())?)?;
        let part = region(&im, &region_info)?;
        let (tag, values) = engine::vector(&part.rgb)?;
        Ok((tag, values.into_iter().flat_map(f32::to_le_bytes).collect()))
    })
    .await
}
fn palette(part: &Part, view: usize) -> (Vec<f32>, f32) {
    let mut hist = vec![0f32; 512];
    let (w, h) = part.rgb.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let mut n = 0;
    for pass in 0..2 {
        hist.fill(0.);
        n = 0;
        for (i, p) in part.rgb.pixels().enumerate() {
            if !part.mask[i] {
                continue;
            }
            let [r, g, b] = p.0.map(|c| c as f32);
            if view == 5 && pass == 0 && r > 145. && r > g * 1.06 && g > b * 1.12 {
                continue;
            }
            let lum = (0.299 * r + 0.587 * g + 0.114 * b).round();
            let idx = [r, g, b].into_iter().fold(0usize, |bin, c| {
                let v = match view {
                    1 => c * 0.8,
                    2 => c * 1.25,
                    3 => lum + (c - lum) * 0.65,
                    4 => lum + (c - lum) * 1.5,
                    _ => c,
                };
                bin * 8 + (v.clamp(0., 255.) as usize / 32)
            });
            hist[idx] += 1.;
            n += 1;
            let (x, y) = (i as u32 % w, i as u32 / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        if view != 5 || n >= 20 {
            break;
        }
    }
    let norm = hist.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    for x in &mut hist {
        *x /= norm
    }
    (
        hist,
        if n == 0 {
            1.
        } else {
            (x1 - x0 + 1) as f32 / (y1 - y0 + 1) as f32
        },
    )
}
fn numbers(bytes: &[u8]) -> Result<Vec<f32>> {
    if bytes.len() % 4 != 0 {
        return Err(failed());
    }
    let row = bytes
        .chunks_exact(4)
        .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
        .collect::<Vec<_>>();
    if row.iter().any(|x| !x.is_finite()) {
        return Err(failed());
    }
    Ok(row)
}
fn array(bytes: &[u8], n: usize, k: usize) -> Result<Vec<f32>> {
    if !bytes.starts_with(b"\x93NUMPY\x01\x00") || bytes.len() < 10 {
        return Err(failed());
    }
    let off = 10 + u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let hdr = std::str::from_utf8(bytes.get(10..off).ok_or_else(failed)?).map_err(|_| failed())?;
    let shape = if k == 1 {
        format!("({n},)")
    } else {
        format!("({n}, {k})")
    };
    if !hdr.contains("'<f4'")
        || !hdr.contains("'fortran_order': False")
        || !hdr.contains(&shape)
        || off + n * k * 4 != bytes.len()
    {
        return Err(failed());
    }
    numbers(&bytes[off..])
}
type Hair = HashMap<String, Vec<f32>>;
type Data = (Vec<V>, Vec<f32>, Vec<f32>, Vec<f32>, Hair);
fn palettes(digest: &str, items: &[V]) -> Result<Hair> {
    use std::io::Read;
    let path = root().join("outfit-hair-palettes.npz");
    if !path.metadata().is_ok_and(|m| m.len() <= 210 << 20) {
        return Err(failed());
    }
    let src = fs::read(path).map_err(|_| failed())?;
    if format!("{:x}", Sha256::digest(&src)) != digest {
        return Err(failed());
    }
    let mut start = 0;
    let mut parts = HashMap::new();
    for _ in 0..2 {
        let buf = src
            .get(start..)
            .filter(|b| b.len() >= 30 && b.starts_with(b"PK\x03\x04"))
            .ok_or_else(failed)?;
        let u16at = |i| u16::from_le_bytes([buf[i], buf[i + 1]]) as usize;
        let u32at = |i| u32::from_le_bytes(buf[i..i + 4].try_into().unwrap()) as usize;
        if u16at(6) != 0 {
            return Err(failed());
        }
        let (mut packed, mut size) = (u32at(18), u32at(22));
        let n = 30 + u16at(26);
        let off = n + u16at(28);
        let name = std::str::from_utf8(buf.get(30..n).ok_or_else(failed)?).map_err(|_| failed())?;
        if !matches!(name, "ids.npy" | "palettes.npy") {
            return Err(failed());
        }
        if packed == u32::MAX as usize && size == u32::MAX as usize {
            let extra = buf
                .get(n..off)
                .filter(|b| b.len() >= 20 && b[..4] == [1, 0, 16, 0])
                .ok_or_else(failed)?;
            size = u64::from_le_bytes(extra[4..12].try_into().unwrap()) as usize;
            packed = u64::from_le_bytes(extra[12..20].try_into().unwrap()) as usize;
        }
        if packed > 210 << 20 || size > 210 << 20 || name == "ids.npy" && size > 9 << 20 {
            return Err(failed());
        }
        let content = buf.get(off..off + packed).ok_or_else(failed)?;
        let bytes = match u16at(8) {
            0 => content.to_vec(),
            8 => {
                let mut dest = vec![];
                flate2::read::DeflateDecoder::new(content)
                    .take(size as u64 + 1)
                    .read_to_end(&mut dest)
                    .map_err(|_| failed())?;
                dest
            }
            _ => return Err(failed()),
        };
        if bytes.len() != size || crc32fast::hash(&bytes) as usize != u32at(14) {
            return Err(failed());
        }
        parts.insert(name, bytes);
        start += off + packed;
    }
    let expected = items
        .iter()
        .filter(|r| r["slot"] == "hair")
        .map(|r| {
            r["id"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| r["id"].to_string())
        })
        .collect::<Vec<_>>();
    let ids = parts
        .get("ids.npy")
        .filter(|b| b.len() >= 10 && b.starts_with(b"\x93NUMPY\x01\x00"))
        .ok_or_else(failed)?;
    let off = 10 + u16::from_le_bytes([ids[8], ids[9]]) as usize;
    let header = std::str::from_utf8(ids.get(10..off).ok_or_else(failed)?).map_err(|_| failed())?;
    let stride = header
        .split("'<U")
        .nth(1)
        .and_then(|s| s.split_once('\''))
        .and_then(|v| v.0.parse::<usize>().ok())
        .filter(|n| (1..=32).contains(n))
        .ok_or_else(failed)?
        * 4;
    if off + stride * expected.len() != ids.len() {
        return Err(failed());
    }
    let hist = array(
        parts.get("palettes.npy").ok_or_else(failed)?,
        expected.len(),
        512,
    )?;
    let mut data = HashMap::new();
    for (i, name) in expected.into_iter().enumerate() {
        let code = ids[off + i * stride..off + (i + 1) * stride]
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .take_while(|x| *x != 0)
            .map(|x| char::from_u32(x).unwrap_or('?'))
            .collect::<String>();
        if code != name {
            return Err(failed());
        }
        data.insert(name, hist[i * 512..(i + 1) * 512].to_vec());
    }
    Ok(data)
}
fn hair_order(scores: &[(String, f32)], part: &Part, hair: &Hair) -> Result<Vec<String>> {
    let views = (0..5).map(|i| palette(part, i).0).collect::<Vec<_>>();
    let tones = scores
        .iter()
        .map(|(id, _)| {
            let p = hair.get(id).ok_or_else(failed)?;
            let s = views.iter().map(|v| dot(p, v)).collect::<Vec<_>>();
            Ok((s[0], s.into_iter().fold(f32::NEG_INFINITY, f32::max)))
        })
        .collect::<Result<Vec<_>>>()?;
    let sorted = |f: &dyn Fn(usize) -> f32| {
        let mut idx = (0..scores.len()).collect::<Vec<_>>();
        idx.sort_by(|a, b| {
            f(*b)
                .partial_cmp(&f(*a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        idx
    };
    let ranks = |order: &[usize]| {
        let mut r = vec![0f32; order.len()];
        for (i, k) in order.iter().enumerate() {
            r[*k] = (i + 1) as f32
        }
        r
    };
    let shape = sorted(&|i| scores[i].1);
    let rank = ranks(&shape);
    let fusion = |alternate: bool| {
        let color = ranks(&sorted(&|i| {
            if alternate { tones[i].1 } else { tones[i].0 }
        }));
        sorted(&|i| 1. / (60. + rank[i]) + 1. / (60. + color[i]))
    };
    let mut used = HashSet::new();
    let base = shape
        .into_iter()
        .take(40)
        .chain(fusion(false))
        .filter(|i| used.insert(*i))
        .take(120)
        .collect::<Vec<_>>();
    used.clear();
    Ok(base
        .iter()
        .copied()
        .take(108)
        .chain(fusion(true))
        .chain(base.iter().copied())
        .filter(|i| used.insert(*i))
        .take(120)
        .map(|i| scores[i].0.clone())
        .collect())
}
fn index(rev: &str) -> Result<Data> {
    let path = root().join("outfit-manifest.json");
    let m: V =
        serde_json::from_slice(&fs::read(path).map_err(|_| failed())?).map_err(|_| failed())?;
    if m["schema"] != "shop-outfit-search-v1"
        || m["catalog_revision"] != rev
            && !m["compatible_catalog_revisions"]
                .as_array()
                .is_some_and(|a| a.iter().any(|r| r == rev))
    {
        return Err(fail(
            503,
            "현재 상점 버전의 이미지 검색 데이터를 준비 중입니다.",
        ));
    }
    let n = m["count"]
        .as_u64()
        .filter(|n| *n > 0 && *n <= 100000)
        .ok_or_else(failed)? as usize;
    let file = |name: &str| -> Result<Vec<u8>> {
        let p = root().join(name);
        if !p.metadata().is_ok_and(|s| s.len() <= 210 << 20) {
            return Err(failed());
        }
        let bytes = fs::read(p).map_err(|_| failed())?;
        if format!("{:x}", Sha256::digest(&bytes)) != m["sha256"][name] {
            return Err(failed());
        }
        Ok(bytes)
    };
    let items: Vec<V> =
        serde_json::from_slice(&file("outfit-items.json")?).map_err(|_| failed())?;
    if items.len() != n {
        return Err(failed());
    }
    let hair = if let Some(hash) = m["hair_palettes"].as_str() {
        palettes(hash, &items)?
    } else {
        Hair::new()
    };
    Ok((
        items,
        array(&file("outfit-features.npy")?, n, 384)?,
        array(&file("outfit-colors.npy")?, n, 512)?,
        array(&file("outfit-aspects.npy")?, n, 1)?,
        hair,
    ))
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn candidate_ids(
    data: &Data,
    part: &Part,
    allowed: &HashMap<String, V>,
    sex: &str,
    slot: &str,
    examples: &[(String, String, String, String, Vec<f32>)],
) -> Result<Vec<String>> {
    let (items, features, colors, aspects, hair) = data;
    let (tag, q) = engine::vector(&part.rgb)?;
    let mut candidates = vec![];
    for (i, r) in items.iter().enumerate() {
        let id = r["id"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| r["id"].to_string());
        if allowed.get(&id).is_some_and(|item| {
            item["slot"] == slot
                && (item["sex"] == sex || item["sex"] == "common")
                && item["thumbnail"] == r["thumbnail"]
        }) {
            candidates.push((i, id))
        }
    }
    let mut learned = HashMap::<String, f32>::new();
    for (k, s, t, hash, v) in examples {
        if s == slot && hash == &tag && allowed.get(k).is_some_and(|r| r["thumbnail"] == t.as_str())
        {
            let score = dot(v, &q);
            learned
                .entry(k.clone())
                .and_modify(|x| *x = x.max(score))
                .or_insert(score);
        }
    }
    if slot == "shoes" {
        let (hist, a) = palette(part, 5);
        let score = |i: usize| {
            dot(&colors[i * 512..(i + 1) * 512], &hist)
                - 0.12 * (aspects[i].max(0.01) / a.max(0.01)).ln().abs()
        };
        candidates.sort_by_cached_key(|(i, _)| {
            std::cmp::Reverse(
                score(*i).to_bits()
                    ^ (if score(*i).is_sign_negative() {
                        u32::MAX
                    } else {
                        1 << 31
                    }),
            )
        });
        let mut tail = if candidates.len() > 800 {
            candidates.split_off(800)
        } else {
            vec![]
        };
        tail.retain(|(_, id)| learned.contains_key(id));
        candidates.extend(tail);
    }
    let mut ranked = candidates
        .into_iter()
        .map(|(i, id)| {
            let v = dot(&features[i * 384..(i + 1) * 384], &q);
            let score = learned.get(&id).copied().unwrap_or(v).max(v);
            (id, score)
        })
        .collect::<Vec<_>>();
    if slot == "hair" && !hair.is_empty() {
        return hair_order(&ranked, part, hair);
    }
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    Ok(ranked.into_iter().take(120).map(|(id, _)| id).collect())
}
const PROMPT0: &str = "Analyze this whole video game screenshot and locate these wearable parts: @slots@. hair means hairstyle; top means shirt/jacket upper part; bottom means pants/shorts/skirt; shoes means skates INCLUDING socks belonging to that item. No regions or correct IDs supplied. Return compact JSON with sex (male or female), and parts containing exactly these keys: @slots@. Each part contains bbox_xyxy (4 integers normalized 0..1000 relative to the WHOLE image), polygon_xy (8..24 [x,y] outline points in the same coordinates). For hair include ALL visible lengths and braids but exclude face/neck where possible. For top exclude hands, gloves, props, arms and skirt. For bottom exclude legs and props. For shoes include both shoes and socks, exclude floor. Preserve item silhouettes. Do not output descriptions, item names or IDs.";
const PROMPT1: &str = "Find the exact @slot@ item worn in image 1, the original full screenshot. Image 2 is an automatic crop generated by the API without human coordinates. Remaining images show shuffled shop catalogue thumbnails labelled ONLY with item IDs. Match appearance and geometry, allowing frontal versus three-quarter views. Ignore other outfit pieces and mannequin faces. For shoes compare socks, bands, toe, sole and wheels. Similar color alone is insufficient. No correct item ID is supplied. Return compact JSON with selected_id (one listed string ID or null if none matches), alternative_ids (up to 3 strings), confidence (high/medium/low), exact_match_supported (boolean). Do not output explanations. Candidates: ";
const PROMPT2: &str = "You are retrieving wearable lower-body items for a video game avatar. Image 1 is the user screenshot and image 2 is the automatic lower-body crop from that screenshot. The remaining panels are a random subset of catalogue thumbnails, with random numeric labels and no item names. Select plausible matches for the actual pants, shorts, or skirt worn. Ignore hair, tops, skin, shoes, sparkling overlays, and background. Compare the garment silhouette, waistband, pattern, panels and hems. The thumbnails may show an angled pose or baseline shading. Similar color alone is insufficient. A match may be absent from any one panel. Aim to retain the correct garment candidate if it is visually plausible. Return JSON {\"candidates\":[\"label\", ...]} with up to 8 different catalogue labels in decreasing order of visual match. Never return labels that are not displayed. Include no explanation.";
const PROMPT3: &str = "Find the exact lower-body garment worn by the avatar in image 1. Image 2 is the automatic lower-body crop. The later panels show the proposed candidate thumbnails with random numeric labels. Compare shape, waistband, fabric panels and hem against the reference. Ignore hair, skin, shoes, and sparkle overlays. Treat different viewpoint and lighting as possible. Return compact JSON {\"selected\": \"label\" or null, \"alternatives\": [up to 3 displayed labels], \"confidence\": \"high\", \"medium\", or \"low\"}. Return null if you cannot identify an exact match.";
fn encoded(im: &RgbImage) -> Result<V> {
    let mut cur = Cursor::new(vec![]);
    im.write_to(&mut cur, image::ImageFormat::Png)
        .map_err(|_| failed())?;
    Ok(
        json!({"type":"input_image","image_url":format!("data:image/png;base64,{}",STANDARD.encode(cur.into_inner())),"detail":"high"}),
    )
}
async fn call(prompt: String, refs: Vec<V>, limit: u32) -> Result<V> {
    if !configured() {
        return Err(unavailable());
    }
    let mut content = vec![json!({"type":"input_text","text":prompt})];
    content.extend(refs);
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(if deployment::DEPLOY { 65 } else { 5 }))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| failed())?;
    let req = json!({"model":"gpt-6.1-terra","store":false,"service_tier":"default","reasoning":{"effort":"low"},"max_output_tokens":limit,"text":{"format":{"type":"json_object"}},"input":[{"role":"user","content":content}]});
    let builder = if deployment::DEPLOY {
        client
            .post("https://api.openai.com/v1/responses")
            .bearer_auth(env::var("OPENAI_API_KEY").map_err(|_| unavailable())?)
    } else {
        client.post("http://127.0.0.1:5325/v1/responses")
    };
    let data = oauth::get_json(builder.json(&req), "image")
        .await
        .map_err(|_| unavailable())?;
    if data["status"] != "completed" {
        return Err(failed());
    }
    let mut s = String::new();
    for item in data["output"].as_array().into_iter().flatten() {
        for block in item["content"].as_array().into_iter().flatten() {
            if block["type"] == "output_text" {
                s.push_str(block["text"].as_str().unwrap_or(""))
            }
        }
    }
    serde_json::from_str::<V>(&s)
        .ok()
        .filter(|v| v.is_object())
        .ok_or_else(failed)
}
fn draw(canvas: &mut RgbImage, text: &str, left: u32, top: u32) {
    const DIGITS: [u16; 10] = [
        0b111101101101111,
        0b010110010010111,
        0b111001111100111,
        0b111001111001111,
        0b101101111001001,
        0b111100111001111,
        0b111100111101111,
        0b111001001001001,
        0b111101111101111,
        0b111101111001111,
    ];
    for (i, n) in text
        .chars()
        .take(18)
        .filter_map(|c| c.to_digit(10))
        .enumerate()
    {
        for bit in 0..15 {
            if DIGITS[n as usize] & (1 << (14 - bit)) == 0 {
                continue;
            }
            for y in 0..3 {
                for x in 0..2 {
                    let px = left + i as u32 * 8 + (bit % 3) * 2 + x;
                    if px < canvas.width() && top + bit / 3 * 3 + y < canvas.height() {
                        canvas.put_pixel(px, top + bit / 3 * 3 + y, Rgb([16, 26, 48]))
                    }
                }
            }
        }
    }
}
fn panels(entries: &[(String, String)], rev: &str, kind: usize) -> Result<Vec<V>> {
    let mut out = vec![];
    let (cols, rows, w, h) = match kind {
        1 => (9, 10, 118, 113),
        2 => (6, 6, 158, 143),
        _ => (6usize, 5usize, 160u32, 180u32),
    };
    let root = fs::canonicalize(deployment::shop().join("assets")).map_err(|_| failed())?;
    let folder = root.join(rev).join("thumbnails");
    for chunk in entries.chunks(cols * rows) {
        let mut board = RgbImage::from_pixel(
            cols as u32 * w,
            if kind == 0 {
                rows as u32 * h
            } else {
                chunk.len().div_ceil(cols) as u32 * h
            },
            Rgb([230, 232, 237]),
        );
        for (i, (label, name)) in chunk.iter().enumerate() {
            if name.contains(['/', '\\', ':']) || !name.ends_with(".webp") {
                return Err(failed());
            }
            let file = fs::canonicalize(folder.join(name)).map_err(|_| failed())?;
            if !file.starts_with(&root)
                || !file
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= 8 << 20)
            {
                return Err(failed());
            }
            let (im, _) = uploads::decode(&fs::read(file).map_err(|_| failed())?, 2048)?;
            let tile = im
                .thumbnail((w - 12).min(im.width()), (h - 28).min(im.height()))
                .to_rgba8();
            let left = (i % cols) as u32 * w;
            let top = (i / cols) as u32 * h;
            let x0 = left + (w - tile.width()) / 2;
            let y0 = top + (h - 24 - tile.height()) / 2;
            for (x, y, p) in tile.enumerate_pixels() {
                let a = p[3] as u32;
                let bg = board.get_pixel_mut(x + x0, y + y0);
                for j in 0..3 {
                    bg[j] = ((p[j] as u32 * a + bg[j] as u32 * (255 - a) + 127) / 255) as u8
                }
            }
            draw(&mut board, label, left + 4, top + h - 22)
        }
        out.push(encoded(&board)?)
    }
    Ok(out)
}
fn pick(
    values: &V,
    labels: &[(String, String)],
    limit: usize,
    exclude: Option<&str>,
) -> Vec<String> {
    let mut selected = vec![];
    for v in values.as_array().into_iter().flatten() {
        let key = v
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string());
        let formatted = format!("{key:0>4}");
        if let Some((_, id)) = labels.iter().find(|(label, _)| *label == formatted) {
            if !selected.contains(id) && exclude != Some(id) {
                selected.push(id.clone())
            }
        }
        if selected.len() >= limit {
            break;
        }
    }
    selected
}
fn confidence(result: &V) -> &str {
    result["confidence"]
        .as_str()
        .filter(|s| matches!(*s, "high" | "medium" | "low"))
        .unwrap_or("low")
}
fn none() -> V {
    json!({"id":null,"alternatives":[],"confidence":"low","exact_match_supported":false})
}
async fn compare(
    slot: &str,
    refs: Vec<V>,
    ids: Vec<String>,
    allowed: &HashMap<String, V>,
    rev: &str,
) -> Result<V> {
    if ids.is_empty() {
        return Ok(none());
    }
    let files = |labels: &[(String, String)]| {
        labels
            .iter()
            .map(|(label, id)| {
                Ok((
                    label.clone(),
                    allowed
                        .get(id)
                        .and_then(|r| r["thumbnail"].as_str())
                        .ok_or_else(failed)?
                        .to_owned(),
                ))
            })
            .collect::<Result<Vec<_>>>()
    };
    let bottom = slot == "bottom";
    let mut order = ids.clone();
    order.shuffle(&mut rand::rngs::StdRng::seed_from_u64(if bottom {
        20261124
    } else {
        20261102
    }));
    let mut labels = order
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            (
                if bottom {
                    format!("{:04}", i + 1)
                } else {
                    id.clone()
                },
                id,
            )
        })
        .collect::<Vec<_>>();
    if bottom {
        let mut short = vec![];
        for batch in labels.chunks(180) {
            let mut images = refs.clone();
            let entries = files(batch)?;
            let version = rev.to_owned();
            images.extend(uploads::heavy(move || panels(&entries, &version, 1)).await?);
            let r = call(PROMPT2.to_owned(), images, 1000).await.map_err(|_| {
                fail(
                    503,
                    "일부 하의 후보를 확인하지 못했습니다. 잠시 후 다시 시도해주세요.",
                )
            })?;
            if !r["candidates"].is_array() {
                return Err(failed());
            }
            for id in pick(&r["candidates"], batch, 8, None) {
                if let Some(pair) = batch.iter().find(|p| p.1 == id) {
                    short.push(pair.clone())
                }
            }
        }
        if short.is_empty() {
            return Ok(none());
        }
        short.shuffle(&mut rand::rngs::StdRng::seed_from_u64(20261125));
        labels = short;
    }
    let mut images = refs;
    let entries = files(&labels)?;
    let version = rev.to_owned();
    images.extend(
        uploads::heavy(move || panels(&entries, &version, if bottom { 2 } else { 0 })).await?,
    );
    let prompt = if bottom {
        PROMPT3.to_string()
    } else {
        format!(
            "{}{}",
            PROMPT1.replace("@slot@", slot),
            serde_json::to_string(&ids).unwrap().replace(",", ", ")
        )
    };
    let r = call(prompt, images, if bottom { 1000 } else { 1100 }).await?;
    let conf = confidence(&r);
    let (selected, alts) = if bottom {
        let value = r.get("selected").ok_or_else(failed)?;
        let chosen = pick(&json!([value]), &labels, 1, None).pop();
        if !value.is_null() && chosen.is_none() {
            return Err(fail(
                503,
                "하의 검색 결과를 확인하지 못했습니다. 다시 시도해주세요.",
            ));
        }
        let alts = pick(&r["alternatives"], &labels, 3, chosen.as_deref());
        (chosen, alts)
    } else {
        let key = |v: &V| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        };
        let chosen = (!r["selected_id"].is_null()).then(|| key(&r["selected_id"]));
        if chosen.as_ref().is_some_and(|s| !ids.contains(s)) {
            return Err(fail(
                503,
                "이미지 검색 결과를 확인하지 못했습니다. 다시 시도해주세요.",
            ));
        }
        let mut alts = vec![];
        for v in r["alternative_ids"].as_array().into_iter().flatten() {
            let k = key(v);
            if chosen.as_ref() != Some(&k) && ids.contains(&k) && !alts.contains(&k) {
                alts.push(k)
            }
            if alts.len() == 3 {
                break;
            }
        }
        (chosen, alts)
    };
    Ok(
        json!({"id":selected,"alternatives":alts,"confidence":conf,"exact_match_supported":selected.is_some()&&conf=="high"&&(bottom||r["exact_match_supported"]==true)}),
    )
}
pub async fn run(
    c: &Ctx,
    im: image::RgbImage,
    sex: &str,
    slot: &str,
    rev: &str,
    id: &str,
) -> Result<V> {
    let _permit = BUSY
        .try_acquire()
        .map_err(|_| fail(429, "잠시 후 다시 시도해주세요"))?;
    let start = Instant::now();
    let all = c.values(include_str!("../sql/outfit.sql"), &[&rev]).await?;
    let generation =
        c.db.query_one(
            "select generation::bigint from shop_image_search_training_state where id=1",
            &[],
        )
        .await?
        .get::<_, i64>(0);
    let mut hash = Sha256::new();
    hash.update(im.as_raw());
    hash.update(im.width().to_be_bytes());
    hash.update(format!("{rev}/{sex}/{slot}/{generation}/{:?}", c.uid));
    hash.update(serde_json::to_vec(&all).unwrap());
    let key = format!("{:x}", hash.finalize());
    let mut cached = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|r| r.0 == key && r.1.elapsed().as_secs() < 900)
        .map(|r| r.2.clone());
    if let Some(ref mut v) = cached {
        v["cached"] = json!(true);
        v["elapsed_seconds"] = json!(0);
        v["search_id"] = json!(id);
        return Ok(cached.unwrap());
    }
    let allowed = Arc::new(
        all.into_iter()
            .filter_map(|v| Some((v["id"].as_i64()?.to_string(), v)))
            .collect::<HashMap<_, _>>(),
    );
    let mut examples = vec![];
    for r in c.db.query("select distinct on (e.source_sha256,e.slot) e.item_id::text,e.slot,e.thumbnail,e.encoder_sha256,e.feature from shop_image_search_examples e join shop_image_search_history h on h.id=e.search_id and h.review_status='approved' where e.sex in ($1,'common') order by e.source_sha256,e.slot,e.created_at desc,e.search_id desc",&[&sex]).await?{
 let values=numbers(r.get(4))?;
 if values.len()==384&&(0.99..1.01).contains(&dot(&values,&values).sqrt()){examples.push((r.get(0),r.get(1),r.get(2),r.get(3),values))}
 }
    let examples = Arc::new(examples);
    let slots = if slot == "all" {
        vec!["hair", "top", "bottom", "shoes"]
    } else {
        vec![slot]
    };
    let prompt = format!(
        "{} The user has specified the character sex as {sex}.",
        PROMPT0.replace("@slots@", &slots.join(", "))
    );
    let im = Arc::new(im);
    let input = im.clone();
    let version = rev.to_owned();
    let (original, data) =
        uploads::heavy(move || Ok((encoded(&input)?, Arc::new(index(&version)?)))).await?;
    let coords = call(prompt, vec![original.clone()], 1900).await?;
    if !coords["parts"].is_object() {
        return Err(fail(
            503,
            "캐릭터를 인식하지 못했습니다. 다른 이미지를 사용해주세요.",
        ));
    }
    let mut groups = vec![];
    let mut items = vec![];
    for s in slots {
        let (original_im, allowed_copy, idx, ex) =
            (im.clone(), allowed.clone(), data.clone(), examples.clone());
        let gender = sex.to_owned();
        let part = s.to_owned();
        let info = coords["parts"][s].clone();
        let (crop, ids) = uploads::heavy(move || {
            let p = region(&original_im, &info).map_err(|_| {
                fail(
                    503,
                    "부위를 인식하지 못했습니다. 다른 이미지를 사용해주세요.",
                )
            })?;
            let ids = if part == "bottom" {
                let mut rows = allowed_copy
                    .iter()
                    .filter(|(_, r)| {
                        r["slot"] == "bottom"
                            && (r["sex"] == gender || r["sex"] == "common")
                            && r["thumbnail"].is_string()
                    })
                    .map(|(id, _)| id.clone())
                    .collect::<Vec<_>>();
                rows.sort_by_key(|k| k.parse::<i64>().unwrap_or_default());
                rows
            } else {
                candidate_ids(&idx, &p, &allowed_copy, &gender, &part, &ex)?
            };
            Ok((encoded(&p.crop)?, ids))
        })
        .await?;
        let selection = compare(s, vec![original.clone(), crop], ids, &allowed, rev).await?;
        let mut candidates = vec![];
        for k in std::iter::once(&selection["id"])
            .chain(selection["alternatives"].as_array().into_iter().flatten())
        {
            if let Some(r) = k.as_str().and_then(|k| allowed.get(k)) {
                candidates.push(characters::item(r.clone()))
            }
        }
        groups.push(json!({"slot":s,"items":candidates,"selected_id":selection["id"],"confidence":selection["confidence"],"exact_match_supported":selection["exact_match_supported"]}));
        items.extend(candidates);
    }
    let response = json!({"items":items,"groups":groups,"sex":sex,"version":rev,"elapsed_seconds":(start.elapsed().as_secs_f64()*1000.).round()/1000.,"cached":false,"search_id":id});
    c.db.execute("update shop_image_search_history set diagnostics=diagnostics || $1::jsonb where id=$2::text::uuid",&[&json!({"localization":coords["parts"],"dataset_generation":generation,"cached":false}),&id]).await?;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|e| e.1.elapsed().as_secs() < 900 && e.0 != key);
    if cache.len() >= 32 {
        cache.remove(0);
    }
    let mut clean = response.clone();
    clean["search_id"] = V::Null;
    cache.push((key, Instant::now(), clean));
    Ok(response)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_bounds() {
        let im = RgbImage::new(16, 16);
        let info =
            json!({"bbox_xyxy":[0,0,1000,1000],"polygon_xy":[[0,0],[1000,0],[1000,1000],[0,1000]]});
        assert_eq!(
            region(&im, &info)
                .unwrap()
                .mask
                .iter()
                .filter(|x| **x)
                .count(),
            256
        );
        for v in [
            json!([-1, 0, 1000, 1000]),
            json!([0, 0, 10, 10]),
            json!([0, 0, 2000, 2000]),
        ] {
            let mut r = info.clone();
            r["bbox_xyxy"] = v;
            assert!(region(&im, &r).is_err())
        }
    }
    #[test]
    fn selection_limits() {
        let labels = vec![("0001".into(), "123".into()), ("0002".into(), "124".into())];
        assert_eq!(
            pick(&json!([1, "0001", 20, 2]), &labels, 3, None),
            vec!["123", "124"]
        )
    }
}

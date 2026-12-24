use super::*;
use image::{Rgb, RgbImage, imageops};
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, sync::OnceLock};
static MODEL: StdMutex<Option<Engine>> = StdMutex::new(None);
static ORT: OnceLock<bool> = OnceLock::new();
const BG: Rgb<u8> = Rgb([31, 46, 64]);
struct Engine {
    tag: String,
    session: Session,
    items: Vec<V>,
    features: Vec<f32>,
}
fn dir() -> PathBuf {
    deployment::shop().join("image-search")
}
fn unavailable() -> Fault {
    fail(
        503,
        "이미지 검색을 준비 중입니다. 잠시 후 다시 시도해주세요.",
    )
}
fn manifest() -> Option<(V, String)> {
    let path = dir().join("manifest.json");
    if path.metadata().ok()?.len() > 4 << 20 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let m: V = serde_json::from_slice(&bytes).ok()?;
    if m["schema"] != "shop-image-search-v1"
        || m["dimension"] != 384
        || !(1..=100000).contains(&m["count"].as_u64()?)
    {
        return None;
    }
    for name in ["features.npy", "encoder.onnx", "items.json"] {
        if !dir().join(name).is_file() || m["sha256"][name].as_str()?.len() != 64 {
            return None;
        }
    }
    Some((m, format!("{:x}", Sha256::digest(bytes))))
}
pub fn available() -> bool {
    manifest().is_some()
}
fn load(m: &V, tag: String) -> Option<Engine> {
    let n = m["count"].as_u64()? as usize;
    let file = |name: &str, max: u64| -> Option<Vec<u8>> {
        let p = dir().join(name);
        if p.metadata().ok()?.len() > max {
            return None;
        }
        let bytes = fs::read(p).ok()?;
        if m["sha256"][name] != format!("{:x}", Sha256::digest(&bytes)) {
            return None;
        }
        Some(bytes)
    };
    let index: Vec<V> = serde_json::from_slice(&file("items.json", 64 << 20)?).ok()?;
    let buf = file("features.npy", 160 << 20)?;
    if index.len() != n || !buf.starts_with(b"\x93NUMPY\x01\x00") || buf.len() < 10 {
        return None;
    }
    let start = 10 + u16::from_le_bytes([buf[8], buf[9]]) as usize;
    let hdr = std::str::from_utf8(buf.get(10..start)?).ok()?;
    if !hdr.contains("'<f4'")
        || !hdr.contains("'fortran_order': False")
        || !hdr.contains(&format!("({n}, 384)"))
        || buf.len() != start + n * 384 * 4
    {
        return None;
    }
    let features = buf[start..]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect::<Vec<_>>();
    if features.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let bytes = file("encoder.onnx", 512 << 20)?;
    if !*ORT.get_or_init(|| {
        #[cfg(target_os = "linux")]
        let dll = PathBuf::from("/opt/onnx/libonnxruntime.so");
        #[cfg(not(target_os = "linux"))]
        let dll = PathBuf::from(".lab/venv/Lib/site-packages/onnxruntime/capi/onnxruntime.dll");
        dll.canonicalize()
            .ok()
            .and_then(|path| ort::init_from(path).ok())
            .is_some_and(|e| e.with_telemetry(false).commit())
    }) {
        return None;
    }
    let session = Session::builder()
        .ok()?
        .with_intra_threads(1)
        .ok()?
        .with_inter_threads(1)
        .ok()?
        .with_memory_pattern(false)
        .ok()?
        .commit_from_memory(&bytes)
        .ok()?;
    Some(Engine {
        tag,
        session,
        items: index,
        features,
    })
}
pub fn decoded(bytes: &[u8]) -> Result<(RgbImage, image::DynamicImage)> {
    if bytes.is_empty() || bytes.len() > 8 << 20 {
        return Err(fail(422, "8MB 이하의 이미지를 선택해주세요."));
    }
    let size = || {
        fail(
            422,
            "이미지 크기는 16~4096px, 전체 1600만 화소 이하로 선택해주세요.",
        )
    };
    if image::guess_format(bytes).is_ok_and(|fmt| {
        !matches!(
            fmt,
            image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
        )
    }) {
        return Err(fail(422, "PNG, JPG, WEBP 이미지를 선택해주세요."));
    }
    let (mut image, fmt) = uploads::decode(bytes, 4096).map_err(|e| {
        if e.1["detail"].as_str().is_some_and(|s| s.contains("크기")) {
            size()
        } else {
            fail(
                422,
                "이미지를 읽을 수 없습니다. 다른 이미지를 선택해주세요.",
            )
        }
    })?;
    use image::ImageDecoder;
    if let Ok(mut d) =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt).into_decoder()
    {
        if let Ok(orientation) = d.orientation() {
            image.apply_orientation(orientation)
        }
    }
    let (w, h) = (image.width(), image.height());
    if w * h > 16_000_000 || w.min(h) < 16 {
        return Err(size());
    }
    let rgba = image.to_rgba8();
    Ok((
        RgbImage::from_fn(w, h, |x, y| {
            let p = rgba.get_pixel(x, y);
            let a = p[3] as u32;
            Rgb(std::array::from_fn(|i| {
                ((p[i] as u32 * a + BG[i] as u32 * (255 - a) + 127) / 255) as u8
            }))
        }),
        image,
    ))
}
fn pixels(im: &RgbImage) -> Vec<f32> {
    let (w, h) = im.dimensions();
    let side = w.max(h);
    let edge = (side as f64 * 0.1).round_ties_even() as u32;
    let n = side + 2 * edge;
    let mut canvas = RgbImage::from_pixel(n, n, BG);
    imageops::replace(
        &mut canvas,
        im,
        ((n - w) as f64 / 2.).round_ties_even() as i64,
        ((n - h) as f64 / 2.).round_ties_even() as i64,
    );
    let resized = imageops::resize(&canvas, 256, 256, imageops::FilterType::CatmullRom);
    let mut result = Vec::with_capacity(3 * 224 * 224);
    for ch in 0..3 {
        for y in 16..240 {
            for x in 16..240 {
                result.push(
                    (resized.get_pixel(x, y)[ch] as f32 / 255. - [0.485, 0.456, 0.406][ch])
                        / [0.229, 0.224, 0.225][ch],
                )
            }
        }
    }
    result
}
impl Engine {
    fn vector(&mut self, im: &RgbImage) -> Result<Vec<f32>> {
        let failed = |_| {
            fail(
                503,
                "이미지 검색을 완료하지 못했습니다. 잠시 후 다시 시도해주세요.",
            )
        };
        let input = Tensor::from_array(([1usize, 3, 224, 224], pixels(im))).map_err(failed)?;
        let output = self
            .session
            .run(ort::inputs! {"pixels"=>input})
            .map_err(failed)?;
        let (shape, data) = output[0].try_extract_tensor::<f32>().map_err(failed)?;
        if **shape != [1, 384] || !data.iter().all(|v| v.is_finite()) {
            return Err(unavailable());
        }
        Ok(data.to_vec())
    }
}
fn model<T>(f: impl FnOnce(&mut Engine) -> Result<T>) -> Result<T> {
    let (m, tag) = manifest().ok_or_else(unavailable)?;
    let mut guard = MODEL.lock().map_err(|_| unavailable())?;
    if guard.as_ref().is_none_or(|e| e.tag != tag) {
        *guard = load(&m, tag)
    }
    f(guard.as_mut().ok_or_else(unavailable)?)
}
fn ordered(mut scores: Vec<(String, f32)>, limit: usize) -> Vec<String> {
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scores.into_iter().take(limit).map(|e| e.0).collect()
}
pub fn search(
    im: RgbImage,
    sex: String,
    slot: String,
    allowed: HashMap<String, V>,
) -> Result<Vec<String>> {
    model(|e| {
        let mut candidates = vec![];
        for (i, r) in e.items.iter().enumerate() {
            if (r["sex"] == sex || r["sex"] == "common") && r["slot"] == slot {
                let k = r["id"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| r["id"].to_string());
                if allowed.get(&k) == Some(&r["thumbnail"]) {
                    candidates.push((i, k))
                }
            }
        }
        if candidates.is_empty() {
            return Ok(vec![]);
        }
        let q = e.vector(&im)?;
        let scores = candidates
            .into_iter()
            .map(|(i, k)| {
                let s = e.features[i * 384..(i + 1) * 384]
                    .iter()
                    .zip(&q)
                    .map(|(a, b)| a * b)
                    .sum::<f32>();
                (k, s)
            })
            .collect();
        Ok(ordered(scores, 12))
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable() {
        let scores = (0..121).map(|i| (format!("{}", i / 2), 1.)).collect();
        let sorted = ordered(scores, 120);
        assert_eq!(sorted.len(), 120);
        assert_eq!(sorted[0], "0");
        assert_eq!(sorted[1], "0");
        assert_eq!(sorted[119], "59");
        assert!(ordered(vec![], 120).is_empty())
    }
}

pub fn vector(im: &RgbImage) -> Result<(String, Vec<f32>)> {
    let (m, _) = manifest().ok_or_else(unavailable)?;
    Ok((
        m["sha256"]["encoder.onnx"]
            .as_str()
            .ok_or_else(unavailable)?
            .to_owned(),
        model(|e| e.vector(im))?,
    ))
}

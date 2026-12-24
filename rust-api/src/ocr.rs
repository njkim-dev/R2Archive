use super::*;
use image::{
    GrayImage, ImageFormat, Luma,
    imageops::{FilterType, resize},
};
use std::{io::Cursor, process::Stdio, sync::OnceLock};
use tokio::{io::AsyncWriteExt, process::Command};
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
fn extract(raw: &str) -> Option<f64> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"[0-9]{1,2}[.,][0-9]{3}").unwrap())
        .find_iter(&raw.replace([' ', '\n'], ""))
        .filter_map(|x| x.as_str().replace(',', ".").parse::<f64>().ok())
        .filter(|x| *x <= 99.)
        .max_by(f64::total_cmp)
}
fn consensus(raws: &[String]) -> Option<f64> {
    let mut scores = raws.iter().filter_map(|raw| {
        let score = extract(raw)?;
        let normalized = raw.replace([' ', '\n'], "").replace(',', ".");
        (normalized.split_once('.').is_some_and(|(a, b)| {
            (1..=2).contains(&a.len())
                && b.len() == 3
                && a.bytes().chain(b.bytes()).all(|d| d.is_ascii_digit())
        }))
        .then_some(score)
    });
    let first = scores.next()?;
    (scores.next()? == first && scores.all(|v| v == first)).then_some(first)
}
fn prepare(input: Bytes) -> Result<[Vec<u8>; 2]> {
    let (im, _) = uploads::decode(&input, 4000)?;
    let (w, h) = (im.width(), im.height());
    let (left, top, end) = if w * 2 > h * 3 {
        (w * 77 / 100, h * 72 / 100, h * 85 / 100)
    } else {
        (w * 65 / 100, h * 55 / 100, h * 72 / 100)
    };
    if end <= top || w <= left {
        return Err(fail(422, "empty crop"));
    }
    let crop = im.crop_imm(left, top, w - left, end - top).to_rgb8();
    let gray = GrayImage::from_fn(crop.width(), crop.height(), |x, y| {
        let [r, g, b] = crop.get_pixel(x, y).0;
        Luma([((19595 * r as u32 + 38470 * g as u32 + 7471 * b as u32 + 32768) >> 16) as u8])
    });
    let lo = *gray.as_raw().iter().min().unwrap();
    let hi = *gray.as_raw().iter().max().unwrap();
    let encode = |inv: bool| -> Result<Vec<u8>> {
        let bw = GrayImage::from_fn(gray.width(), gray.height(), |x, y| {
            let v = gray.get_pixel(x, y)[0];
            let p = if hi > lo {
                ((v - lo) as u32 * 255 / (hi - lo) as u32) as u8
            } else {
                v
            };
            Luma([if if inv { p <= 128 } else { p > 160 } {
                255u8
            } else {
                0
            }])
        });
        let scaled = resize(&bw, bw.width() * 3, bw.height() * 3, FilterType::Lanczos3);
        let mut out = Cursor::new(vec![]);
        scaled
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|_| fail(422, "invalid image"))?;
        Ok(out.into_inner())
    };
    Ok([encode(false)?, encode(true)?])
}
async fn read(bytes: &[u8], psm: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    let mut command = Command::new("/usr/bin/tesseract");
    #[cfg(not(target_os = "linux"))]
    let mut command = {
        let mut cmd = Command::new(".lab/ocr/Library/bin/tesseract.exe");
        cmd.env("TESSDATA_PREFIX", ".lab/ocr/share/tessdata");
        cmd
    };
    let mut p = command
        .args([
            "stdin",
            "stdout",
            "--oem",
            "3",
            "--psm",
            psm,
            "-c",
            "tessedit_char_whitelist=0123456789.",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut input = p.stdin.take()?;
    input.write_all(bytes).await.ok()?;
    drop(input);
    let out = p.wait_with_output().await.ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub async fn run(c: &Ctx, body: &Bytes) -> Result<Response> {
    c.uid()?;
    c.limit(20, 3600, false).await?;
    let _slot = SLOTS
        .try_acquire()
        .map_err(|_| fail(429, "잠시 후 다시 시도해주세요"))?;
    let f = uploads::form(c, body).await?;
    let error = |s: &str| ok(json!({"judgment_percent":null,"error":s}));
    if f.bytes.len() > 10 << 20 {
        return Ok(error("파일 용량이 너무 큽니다"));
    }
    if image::guess_format(&f.bytes)
        .is_ok_and(|v| !matches!(v, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP))
    {
        return Ok(error("지원하지 않는 이미지 형식입니다."));
    }
    let r = tokio::time::timeout(Duration::from_secs(15), async {
        let pair = match uploads::heavy(move || prepare(f.bytes)).await {
            Ok(d) => d,
            Err(e) if e.0 == 422 => {
                return Ok(error(
                    if e.1["detail"].as_str().is_some_and(|s| s.contains("크기")) {
                        "이미지 크기가 너무 큽니다"
                    } else {
                        "잘못된 이미지입니다"
                    },
                ));
            }
            Err(e) => return Err(e),
        };
        let mut raws = vec![];
        for buf in pair {
            for psm in ["7", "6"] {
                if let Ok(Some(s)) =
                    tokio::time::timeout(Duration::from_secs(5), read(&buf, psm)).await
                {
                    raws.push(s)
                }
            }
        }
        if raws.is_empty() {
            return Ok(error("이미지 인식 서비스를 사용할 수 없습니다"));
        }
        let best = consensus(&raws);
        let raw = raws.join(" | ").chars().take(200).collect::<String>();
        Ok(ok(json!({"judgment_percent":best,"raw":raw})))
    })
    .await;
    r.unwrap_or_else(|_| Ok(error("이미지 처리 시간이 초과됐습니다")))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consensus_requires_repeated_clean_reads() {
        assert_eq!(
            consensus(&["97.825".into(), "9 7,825".into()]),
            Some(97.825)
        );
        assert_eq!(consensus(&["3.005".into()]), None);
        assert_eq!(
            consensus(&["97.825".into(), "97.825".into(), "87.625".into()]),
            None
        );
        assert_eq!(consensus(&["100.005".into(), "100.005".into()]), None);
    }
    #[test]
    fn bounds() {
        assert_eq!(extract("98,123 99.123"), Some(98.123));
        assert_eq!(extract("9 9.0\n00"), Some(99.));
        assert_eq!(extract("00.0"), None);
    }
}

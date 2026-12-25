use super::R;
use image::{DynamicImage, ImageFormat, ImageReader, Rgb, RgbImage, RgbaImage, imageops};
use ort::{session::Session, value::Tensor};
use r2_asset_core::{clear_magenta, images};
use std::io::Cursor;
use std::path::Path;
const BG: Rgb<u8> = Rgb([31, 46, 64]);
pub fn rgba(input: &[u8], format: &str) -> R<RgbaImage> {
    if input.len() > 64 << 20 {
        return Err("resource size".into());
    }
    let fmt = ImageFormat::from_extension(format).ok_or("format")?;
    if fmt == ImageFormat::Tga && input.get(1) == Some(&1) {
        let (w, h, data) = images::indexed_tga(input)?;
        return RgbaImage::from_raw(w as u32, h as u32, data).ok_or("indexed image".into());
    }
    let mut data = input.to_vec();
    if fmt == ImageFormat::Dds && data.starts_with(b"DDS \x18\0\0\0") {
        data[4] = 124
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), fmt);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut image = reader.decode()?.to_rgba8();
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 || w as u64 * h as u64 > 16777216 {
        return Err("image bounds".into());
    }
    if fmt == ImageFormat::Bmp {
        clear_magenta(image.as_mut(), w as usize, h as usize)?
    }
    Ok(image)
}
pub fn webp(data: &[u8], format: &str, limit: u32) -> R<Vec<u8>> {
    let mut im = DynamicImage::ImageRgba8(rgba(data, format)?);
    if limit == 0 || limit > 8192 {
        return Err("edge limit".into());
    }
    if im.width().max(im.height()) > limit {
        im = im.resize(limit, limit, imageops::FilterType::Lanczos3)
    }
    let mut bytes = Cursor::new(vec![]);
    im.write_to(&mut bytes, ImageFormat::WebP)?;
    Ok(bytes.into_inner())
}
fn hist(im: &RgbaImage, body: bool) -> R<(Vec<f32>, f32)> {
    let (counts, ratio) = images::palette(im, im.width() as usize, im.height() as usize, body)?;
    let bins: Vec<_> = counts
        .chunks_exact(4)
        .map(|x| u32::from_le_bytes(x.try_into().unwrap()) as f32)
        .collect();
    let norm = bins
        .iter()
        .map(|x| (*x as f64).powi(2))
        .sum::<f64>()
        .sqrt()
        .max(1e-9) as f32;
    Ok((bins.iter().map(|x| x / norm).collect(), ratio as f32))
}
pub fn embed(args: &serde_json::Value) -> R<Vec<u8>> {
    let so = if cfg!(target_os = "linux") {
        Path::new("/opt/onnx/libonnxruntime.so")
    } else {
        Path::new(".lab/onnx/onnxruntime.dll")
    };
    ort::init_from(so.canonicalize()?)?
        .with_telemetry(false)
        .commit();
    let mut model = Session::builder()?
        .with_intra_threads(1)?
        .with_inter_threads(1)?
        .commit_from_file(args["model"].as_str().ok_or("model")?)?;
    let mut output = vec![];
    for (index, asset) in args["paths"]
        .as_array()
        .filter(|a| a.len() <= 1024)
        .ok_or("paths")?
        .iter()
        .enumerate()
    {
        let p = Path::new(asset.as_str().ok_or("path")?);
        if !p.symlink_metadata()?.is_file() || p.metadata()?.len() > 64 << 20 {
            return Err("file".into());
        }
        let rgba = rgba(&std::fs::read(p)?, "webp")?;
        let (w, h) = rgba.dimensions();
        if w.max(h) > 2048 {
            return Err("thumbnail".into());
        }
        let mut vector = vec![0f32; 384];
        if args["skip"][index].as_bool() != Some(true) {
            let raw = args["raw"][index].as_bool() == Some(true);
            let rgb = RgbImage::from_fn(w, h, |x, y| {
                let p = rgba.get_pixel(x, y);
                let a = if raw { 255 } else { p[3] as u32 };
                Rgb(std::array::from_fn(|i| {
                    ((p[i] as u32 * a + BG[i] as u32 * (255 - a) + 127) / 255) as u8
                }))
            });
            let input = Tensor::from_array(([1usize, 3, 224, 224], pixels(&rgb)))?;
            let result = model.run(ort::inputs! {"pixels"=>input})?;
            let (shape, data) = result[0].try_extract_tensor::<f32>()?;
            if **shape != [1, 384] || data.iter().any(|v| !v.is_finite()) {
                return Err("embedding".into());
            }
            vector.copy_from_slice(data);
        }
        let (color, aspect) = hist(&rgba, true)?;
        let (hair, _) = hist(&box_palette(&rgba), false)?;
        for v in vector.iter().chain(&color).chain([&aspect]).chain(&hair) {
            output.extend_from_slice(&v.to_le_bytes())
        }
    }
    Ok(output)
}
fn weights(src: u32, dst: u32, len: u32, cubic: bool) -> Vec<Vec<(u32, i64)>> {
    let scale = src as f64 / dst as f64;
    let step = scale.max(1.);
    let support = step * if cubic { 2. } else { 0.5 };
    let first = (dst - len) / 2;
    (first..first + len)
        .map(|n| {
            let mid = (n as f64 + 0.5) * scale;
            let a = (mid - support + 0.5) as u32;
            let b = ((mid + support + 0.5) as u32).min(src);
            let mut entries = vec![];
            for i in a..b {
                let d = (i as f64 + 0.5 - mid) / step;
                let x = d.abs();
                let v = if !cubic {
                    if d > -0.5 && d <= 0.5 { 1. } else { 0. }
                } else if x <= 1. {
                    (1.5 * x - 2.5) * x * x + 1.
                } else if x < 2. {
                    ((-0.5 * x + 2.5) * x - 4.) * x + 2.
                } else {
                    0.
                };
                if v != 0. {
                    entries.push((i, v))
                }
            }
            let total: f64 = entries.iter().map(|(_, v)| v).sum();
            entries
                .into_iter()
                .map(|(i, v)| (i, (v / total * 4194304.).round() as i64))
                .collect()
        })
        .collect()
}
fn reduce<const C: usize>(coeff: &[(u32, i64)], pixel: impl Fn(u32) -> [u8; C]) -> [u8; C] {
    let mut value = [1_i64 << 21; C];
    for &(p, k) in coeff {
        let rgb = pixel(p);
        for ch in 0..C {
            value[ch] += k * rgb[ch] as i64;
        }
    }
    value.map(|n| (n >> 22).clamp(0, 255) as u8)
}
fn box_palette(im: &RgbaImage) -> RgbaImage {
    let (w, h) = im.dimensions();
    if h > w {
        return imageops::flip_horizontal(&imageops::rotate90(&box_palette(
            &imageops::flip_horizontal(&imageops::rotate90(im)),
        )));
    }
    if (w, h) == (128, 128) {
        return im.clone();
    }
    let xs = weights(w, 128, 128, false);
    let ys = weights(h, 128, 128, false);
    let temp = RgbaImage::from_fn(128, h, |x, y| {
        image::Rgba(reduce(&xs[x as usize], |k| {
            let mut p = im.get_pixel(k, y).0;
            for ch in 0..3 {
                p[ch] = ((p[ch] as u32 * p[3] as u32 + 127) / 255) as u8;
            }
            p
        }))
    });
    RgbaImage::from_fn(128, 128, |x, y| {
        let mut p = reduce(&ys[y as usize], |k| temp.get_pixel(x, k).0);
        if p[3] > 0 {
            for ch in 0..3 {
                p[ch] = ((p[ch] as u32 * 255 / p[3] as u32).min(255)) as u8;
            }
        }
        image::Rgba(p)
    })
}
fn pixels(im: &RgbImage) -> Vec<f32> {
    let (w, h) = im.dimensions();
    let xs = weights(w, 256 * w / w.min(h), 224, true);
    let ys = weights(h, 256 * h / w.min(h), 224, true);
    let temp = RgbImage::from_fn(224, h, |x, y| {
        Rgb(reduce(&xs[x as usize], |k| im.get_pixel(k, y).0))
    });
    let resized = RgbImage::from_fn(224, 224, |x, y| {
        Rgb(reduce(&ys[y as usize], |k| temp.get_pixel(x, k).0))
    });
    let mut result = Vec::with_capacity(3 * 224 * 224);
    for ch in 0..3 {
        for y in 0..224 {
            for x in 0..224 {
                result.push(
                    (resized.get_pixel(x, y)[ch] as f32 / 255. - [0.485, 0.456, 0.406][ch])
                        / [0.229, 0.224, 0.225][ch],
                )
            }
        }
    }
    result
}

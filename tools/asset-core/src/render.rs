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
    let norm = bins.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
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
    for asset in args["paths"]
        .as_array()
        .filter(|a| a.len() <= 1024)
        .ok_or("paths")?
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
        let rgb = RgbImage::from_fn(w, h, |x, y| {
            let p = rgba.get_pixel(x, y);
            let a = p[3] as u32;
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
        let (color, aspect) = hist(&rgba, true)?;
        let (hair, _) = hist(
            &imageops::resize(&rgba, 128, 128, imageops::FilterType::Triangle),
            false,
        )?;
        for v in data.iter().chain(&color).chain([&aspect]).chain(&hair) {
            output.extend_from_slice(&v.to_le_bytes())
        }
    }
    Ok(output)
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

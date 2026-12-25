#![forbid(unsafe_code)]
use r2_asset_core::{clear_magenta, images, md9, pose};
use serde_json::{Value as V, json};
use std::io::{Read, Write};
type R<T> = Result<T, Box<dyn std::error::Error>>;
mod render;
fn run() -> R<()> {
    let action = std::env::args().nth(1).ok_or("operation")?;
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("too large".into());
    }
    let (opts, data) = if let Some(at) = bytes.iter().position(|b| *b == b'\n') {
        (serde_json::from_slice::<V>(&bytes[..at])?, &bytes[at + 1..])
    } else {
        return Err("missing options".into());
    };
    let n =
        |field: &str| -> R<usize> { Ok(usize::try_from(opts[field].as_u64().ok_or("integer")?)?) };
    let b = |field: &str| opts[field].as_bool().unwrap_or(false);
    let result = match action.as_str() {
        "blend" => {
            let im = render::rgba(data, opts["format"].as_str().ok_or("format")?)?;
            vec![u8::from(im.pixels().any(|p| (1..=254).contains(&p[3])))]
        }
        "webp" => render::webp(
            data,
            opts["format"].as_str().ok_or("format")?,
            n("limit")?.try_into()?,
        )?,
        "embed" => render::embed(&opts)?,
        "md9" => serde_json::to_vec(&md9::read_md9(data, n("offset")?, n("materials")?)?)?,
        "world" => md9::world_matrices(
            serde_json::from_value(opts["parents"].clone())?,
            data,
            opts["floor"].as_f64().unwrap_or(0.),
        )?,
        "transform" => {
            if data.len() < 128 {
                return Err("missing matrix".into());
            }
            md9::transform(&data[128..], &data[..128])?
        }
        "keys" => serde_json::to_vec(&pose::read_keys(
            data,
            opts["duration"].as_f64().ok_or("duration")?,
            b("rotation"),
        )?)?,
        "pose" => {
            let keys = |k: &str| serde_json::from_value::<Vec<Vec<f64>>>(opts[k].clone());
            serde_json::to_vec(&pose::local_pose(
                &keys("position")?,
                &keys("rotation")?,
                &keys("scale")?,
                serde_json::from_value(opts["bind"].clone())?,
                opts["time"].as_f64().ok_or("time")?,
            )?)?
        }
        "frames" => {
            let keys = |k: &str| serde_json::from_value::<Vec<Vec<f64>>>(opts[k].clone());
            let (p, r, s) = (keys("position")?, keys("rotation")?, keys("scale")?);
            let bind = serde_json::from_value(opts["bind"].clone())?;
            let times: Vec<f64> = serde_json::from_value(opts["times"].clone())?;
            if times.len() > 5400 {
                return Err("duration".into());
            }
            let mut frames = Vec::with_capacity(times.len());
            for time in times {
                frames.push(pose::local_pose(&p, &r, &s, bind, time)?);
            }
            serde_json::to_vec(&frames)?
        }
        "palette" => {
            let (bins, aspect) = images::palette(data, n("width")?, n("height")?, b("garment"))?;
            serde_json::to_vec(&json!({"bins":bins,"aspect":aspect}))?
        }
        "threshold" => images::threshold(data, b("inverted")),
        "tga" => {
            let (w, h, rgba) = images::indexed_tga(data)?;
            let mut output = format!("{w} {h}\n").into_bytes();
            output.extend(rgba);
            output
        }
        "clear" => {
            let mut p = data.to_vec();
            clear_magenta(&mut p, n("width")?, n("height")?)?;
            p
        }
        _ => return Err("invalid command".into()),
    };
    std::io::stdout().write_all(&result)?;
    Ok(())
}
fn main() {
    if run().is_err() {
        eprintln!("asset operation failed");
        std::process::exit(2)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn eye() -> [[f64; 4]; 4] {
        std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1. } else { 0. }))
    }
    #[test]
    fn sample_pose() {
        let p = pose::local_pose(
            &[vec![0., 1., 2., 3.], vec![2., 3., 4., 5.]],
            &[],
            &[],
            eye(),
            1.,
        )
        .unwrap();
        assert_eq!(p[3][..3], [2., 3., 4.]);
        assert!(pose::read_keys(&[255; 16], 1., false).is_err());
        assert!(pose::local_pose(&[vec![]], &[], &[], eye(), 0.).is_err());
    }
    #[test]
    fn mesh() {
        let m: Vec<_> = eye()
            .into_iter()
            .flatten()
            .flat_map(f64::to_le_bytes)
            .collect();
        let vertices: Vec<_> = [1f32, 2., 3., 1., 0., 0., 0.1, 0.2]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let w = md9::world_matrices(vec![-1], &m, 0.).unwrap();
        assert_eq!(md9::transform(&vertices, &w).unwrap().len(), 64);
        assert!(md9::read_md9(&[], 0, 0).is_err());
        assert!(md9::transform(&[0; 3], &m).is_err());
    }
    #[test]
    fn pixel_checks() {
        assert!(images::indexed_tga(&[]).is_err());
        assert!(images::palette(&[], 1, 1, false).is_err());
        assert_eq!(images::threshold(&[255, 0], false).len(), 2);
        let mut a = [255u8, 0, 255, 255];
        clear_magenta(&mut a, 1, 1).unwrap();
        assert_eq!(a[3], 0);
    }
}

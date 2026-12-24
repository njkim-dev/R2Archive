use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

fn dimensions(data: &[u8], width: usize, height: usize) -> PyResult<()> {
    if width == 0
        || height == 0
        || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(data.len())
    {
        return Err(PyValueError::new_err("invalid RGBA dimensions"));
    }
    Ok(())
}

#[derive(Default)]
struct Histogram {
    bins: Vec<u32>,
    count: usize,
    bounds: [usize; 4],
}

impl Histogram {
    fn new(w: usize, h: usize) -> Self {
        Self {
            bins: vec![0; 512],
            count: 0,
            bounds: [w, h, 0, 0],
        }
    }

    fn add(&mut self, bin: usize, x: usize, y: usize) {
        self.bins[bin] += 1;
        self.count += 1;
        self.bounds[0] = self.bounds[0].min(x);
        self.bounds[1] = self.bounds[1].min(y);
        self.bounds[2] = self.bounds[2].max(x);
        self.bounds[3] = self.bounds[3].max(y);
    }
}

#[pyfunction]
pub fn palette<'py>(
    py: Python<'py>,
    rgba: &[u8],
    width: usize,
    height: usize,
    garment: bool,
) -> PyResult<(Bound<'py, PyBytes>, f64)> {
    dimensions(rgba, width, height)?;
    let (counts, aspect) = py.detach(|| {
        let mut all = Histogram::new(width, height);
        let mut clothing = Histogram::new(width, height);
        for (y, row) in rgba.chunks_exact(width * 4).enumerate() {
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                if pixel[3] <= 100 {
                    continue;
                }
                let [r, g, b] = [pixel[0], pixel[1], pixel[2]];
                let bin = ((r as usize >> 5) << 6) | ((g as usize >> 5) << 3) | (b as usize >> 5);
                if !garment {
                    all.bins[bin] += 1;
                    continue;
                }
                if clothing.count < 20 {
                    all.add(bin, x, y);
                }
                if !(r > 145 && r as f32 > g as f32 * 1.06 && g as f32 > b as f32 * 1.12) {
                    clothing.add(bin, x, y);
                }
            }
        }
        let pick = if clothing.count < 20 { all } else { clothing };
        let [x0, y0, x1, y1] = pick.bounds;
        let aspect = if pick.count > 0 {
            (x1 - x0 + 1) as f64 / (y1 - y0 + 1) as f64
        } else {
            1.0
        };
        let bytes: Vec<u8> = pick.bins.into_iter().flat_map(u32::to_le_bytes).collect();
        (bytes, aspect)
    });
    Ok((PyBytes::new(py, &counts), aspect))
}

#[pyfunction]
pub fn threshold<'py>(py: Python<'py>, gray: &[u8], inverted: bool) -> Bound<'py, PyBytes> {
    let output = py.detach(|| {
        let (mut lo, mut hi) = (255, 0);
        for &v in gray {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let scale = if lo < hi {
            255.0 / (hi - lo) as f64
        } else {
            1.0
        };
        let offset = if lo < hi { -(lo as f64) * scale } else { 0.0 };
        let limit = if inverted { 128 } else { 160 };
        let lut: [u8; 256] = std::array::from_fn(|i| {
            let value = (i as f64 * scale + offset) as u8;
            if (value > limit) != inverted {
                255
            } else {
                0
            }
        });
        gray.iter().map(|&v| lut[v as usize]).collect::<Vec<_>>()
    });
    PyBytes::new(py, &output)
}

fn decode_tga(data: &[u8]) -> Result<(usize, usize, Vec<u8>), &'static str> {
    let word = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
    if data.len() < 18
        || data[1] != 1
        || !matches!(data[2], 1 | 9)
        || !matches!(data[16], 8 | 16)
        || !matches!(data[7], 15 | 16 | 24 | 32)
    {
        return Err("unsupported indexed TGA");
    }
    let (w, h) = (word(12), word(14));
    let count = w * h;
    if !(1..=16_000_000).contains(&count) {
        return Err("invalid indexed TGA dimensions");
    }
    let (first, len) = (word(3), word(5));
    let stride = (data[7] as usize).div_ceil(8);
    let step = (data[16] / 8) as usize;
    let mut offset = 18 + data[0] as usize;
    let end = offset + len * stride;
    let raw = data.get(offset..end).ok_or("incomplete TGA palette")?;
    offset = end;
    let mut palette = Vec::with_capacity(len);
    for p in raw.chunks_exact(stride) {
        palette.push(if stride == 2 {
            let v = u16::from_le_bytes([p[0], p[1]]);
            let expand = |shift: u32| (((v >> shift) & 31) * 255 / 31) as u8;
            [
                expand(10),
                expand(5),
                expand(0),
                if data[7] == 16 && v & 32768 == 0 {
                    0
                } else {
                    255
                },
            ]
        } else {
            [p[2], p[1], p[0], p.get(3).copied().unwrap_or(255)]
        });
    }
    let mut pixels = vec![0u8; count * 4];
    let mut pos = 0;
    while pos < count {
        let (n, repeat) = if data[2] == 9 {
            let packet = *data.get(offset).ok_or("incomplete TGA packet")?;
            offset += 1;
            (1 + (packet & 127) as usize, packet & 128 != 0)
        } else {
            (count, false)
        };
        let bytes = if repeat { step } else { n * step };
        if n > count - pos || offset + bytes > data.len() {
            return Err("invalid TGA packet length");
        }
        for i in 0..n {
            let at = offset + if repeat { 0 } else { i * step };
            let index = if step == 1 {
                data[at] as usize
            } else {
                word(at)
            };
            let pixel = index
                .checked_sub(first)
                .and_then(|idx| palette.get(idx))
                .ok_or("TGA palette index out of range")?;
            let (mut x, mut y) = (pos % w, pos / w);
            if data[17] & 32 == 0 {
                y = h - 1 - y;
            }
            if data[17] & 16 != 0 {
                x = w - 1 - x;
            }
            let dst = (y * w + x) * 4;
            pixels[dst..dst + 4].copy_from_slice(pixel);
            pos += 1;
        }
        offset += bytes;
    }
    Ok((w, h, pixels))
}

#[pyfunction]
pub fn indexed_tga<'py>(
    py: Python<'py>,
    data: &[u8],
) -> PyResult<(usize, usize, Bound<'py, PyBytes>)> {
    let (width, height, rgba) = py
        .detach(|| decode_tga(data))
        .map_err(PyValueError::new_err)?;
    Ok((width, height, PyBytes::new(py, &rgba)))
}

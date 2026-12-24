use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

fn norm(values: &[f64]) -> f64 {
    values.iter().map(|v| v * v).sum::<f64>().sqrt()
}

#[pyfunction]
pub fn read_keys<'py>(
    py: Python<'py>,
    data: &[u8],
    duration: f64,
    rotation: bool,
) -> PyResult<Bound<'py, PyList>> {
    let stride = if rotation { 20 } else { 16 };
    if data.len() % stride != 0 || data.len() / stride > 100_000 || !duration.is_finite() {
        return Err(PyValueError::new_err("truncated animation keys"));
    }
    let keys = PyList::empty(py);
    let mut last = -1.0;
    for record in data.chunks_exact(stride) {
        let mut values = [0.0; 5];
        for (dest, bytes) in values.iter_mut().zip(record.chunks_exact(4)) {
            *dest = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64;
        }
        if !values.iter().all(|v| v.is_finite()) || !(0.0..=duration).contains(&values[0]) {
            return Err(PyValueError::new_err("invalid animation key"));
        }
        if values[0] <= last {
            return Err(PyValueError::new_err("unordered animation keys"));
        }
        if rotation && values[1..].iter().map(|v| v * v).sum::<f64>() < 1e-10 {
            return Err(PyValueError::new_err("zero animation quaternion"));
        }
        last = values[0];
        keys.append(PyTuple::new(py, &values[..stride / 4])?)?;
    }
    Ok(keys)
}

fn normalize(values: &mut [f64; 4]) -> PyResult<()> {
    let length = norm(values);
    if !length.is_finite() || length == 0.0 {
        return Err(PyValueError::new_err("invalid quaternion"));
    }
    for v in values {
        *v /= length;
    }
    Ok(())
}

fn sample(keys: &Bound<'_, PyList>, time: f64, rotation: bool) -> PyResult<Option<[f64; 4]>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let (mut low, mut high) = (0, keys.len());
    while low < high {
        let mid = low + (high - low) / 2;
        if keys.get_item(mid)?.get_item(0)?.extract::<f64>()? <= time {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let key = |i| -> PyResult<(f64, [f64; 4])> {
        let row = keys.get_item(i)?;
        let mut values = [0.0; 4];
        for (j, v) in values
            .iter_mut()
            .take(if rotation { 4 } else { 3 })
            .enumerate()
        {
            *v = row.get_item(j + 1)?.extract()?;
        }
        Ok((row.get_item(0)?.extract()?, values))
    };
    let (a, mut left) = key(low.saturating_sub(1))?;
    let (b, mut right) = key(low.min(keys.len() - 1))?;
    let f = if a == b {
        0.0
    } else {
        ((time - a) / (b - a)).clamp(0.0, 1.0)
    };
    let (mut wa, mut wb) = (1.0 - f, f);
    let mut spherical = false;
    if rotation {
        normalize(&mut left)?;
        normalize(&mut right)?;
        let mut dot = left.iter().zip(right).map(|(x, y)| x * y).sum::<f64>();
        if dot < 0.0 {
            dot = -dot;
            right = right.map(|v| -v);
        }
        if dot < 0.9995 {
            let angle = dot.acos();
            wa = ((1.0 - f) * angle).sin() / angle.sin();
            wb = (f * angle).sin() / angle.sin();
            spherical = true;
        }
    }
    let mut values = std::array::from_fn(|i| wa * left[i] + wb * right[i]);
    if rotation && !spherical {
        normalize(&mut values)?;
    }
    Ok(Some(values))
}

#[pyfunction]
pub fn local_pose(
    position: &Bound<'_, PyList>,
    rotation: &Bound<'_, PyList>,
    scale: &Bound<'_, PyList>,
    bind: [[f64; 4]; 4],
    time: f64,
) -> PyResult<Vec<Vec<f64>>> {
    let mut result = bind;
    let scaling = sample(scale, time, false)?;
    if let Some([x, y, z, w]) = sample(rotation, time, true)? {
        let matrix = [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y + z * w),
                2.0 * (x * z - y * w),
            ],
            [
                2.0 * (x * y - z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z + x * w),
            ],
            [
                2.0 * (x * z + y * w),
                2.0 * (y * z - x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ];
        for i in 0..3 {
            let length = scaling.map_or_else(|| norm(&bind[i][..3]), |s| s[i]);
            result[i][..3].copy_from_slice(&matrix[i].map(|v| v * length));
        }
    } else if let Some(s) = scaling {
        for i in 0..3 {
            let len = norm(&bind[i][..3]);
            if len < 1e-10 {
                return Err(PyValueError::new_err("singular bind matrix"));
            }
            for v in &mut result[i][..3] {
                *v = *v * s[i] / len;
            }
        }
    }
    if let Some(p) = sample(position, time, false)? {
        result[3][..3].copy_from_slice(&p[..3]);
    }
    Ok(result.into_iter().map(Vec::from).collect())
}

use super::Check;

fn norm(values: &[f64]) -> f64 {
    values.iter().map(|v| v * v).sum::<f64>().sqrt()
}

pub fn read_keys(data: &[u8], duration: f64, rotation: bool) -> Check<Vec<Vec<f64>>> {
    let stride = if rotation { 20 } else { 16 };
    if data.len() % stride != 0 || data.len() / stride > 100_000 || !duration.is_finite() {
        return Err("truncated animation keys");
    }
    let mut keys = vec![];
    let mut last = -1.0;
    for record in data.chunks_exact(stride) {
        let mut values = [0.0; 5];
        for (dest, bytes) in values.iter_mut().zip(record.chunks_exact(4)) {
            *dest = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64;
        }
        if !values.iter().all(|v| v.is_finite()) || !(0.0..=duration).contains(&values[0]) {
            return Err("invalid animation key");
        }
        if values[0] <= last {
            return Err("unordered animation keys");
        }
        if rotation && values[1..].iter().map(|v| v * v).sum::<f64>() < 1e-10 {
            return Err("zero animation quaternion");
        }
        last = values[0];
        keys.push(values[..stride / 4].to_vec());
    }
    Ok(keys)
}

fn normalize(values: &mut [f64; 4]) -> Check<()> {
    let length = norm(values);
    if !length.is_finite() || length == 0.0 {
        return Err("invalid quaternion");
    }
    for v in values {
        *v /= length;
    }
    Ok(())
}

fn sample(keys: &[Vec<f64>], time: f64, rotation: bool) -> Check<Option<[f64; 4]>> {
    if !time.is_finite()
        || keys
            .iter()
            .any(|k| k.len() != if rotation { 5 } else { 4 } || k.iter().any(|v| !v.is_finite()))
        || keys.windows(2).any(|r| r[0][0] >= r[1][0])
    {
        return Err("invalid animation keys");
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let (mut low, mut high) = (0, keys.len());
    while low < high {
        let mid = low + (high - low) / 2;
        if keys[mid][0] <= time {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let key = |i: usize| -> Check<(f64, [f64; 4])> {
        let row = &keys[i];
        let mut values = [0.0; 4];
        for (j, v) in values
            .iter_mut()
            .take(if rotation { 4 } else { 3 })
            .enumerate()
        {
            *v = row[j + 1];
        }
        Ok((row[0], values))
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

pub fn local_pose(
    position: &[Vec<f64>],
    rotation: &[Vec<f64>],
    scale: &[Vec<f64>],
    bind: [[f64; 4]; 4],
    time: f64,
) -> Check<Vec<Vec<f64>>> {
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
                return Err("singular bind matrix");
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

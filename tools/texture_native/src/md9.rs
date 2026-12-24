use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyByteArray;

fn integer(slice: &[u8]) -> i32 {
    i32::from_le_bytes(slice[..4].try_into().unwrap())
}

fn floats(slice: &[u8]) -> impl Iterator<Item = f32> + '_ {
    slice
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
}

type Bone = (usize, usize, usize, i32);

#[pyfunction]
pub fn read_md9(data: &[u8], offset: usize, materials: usize) -> PyResult<Vec<Bone>> {
    let body = data
        .get(offset..)
        .filter(|s| s.len() >= 4)
        .ok_or_else(|| PyValueError::new_err("truncated bone table"))?;
    let count = integer(body);
    if !(1..400).contains(&count) || body.len() < 12 + count as usize * 136 {
        return Err(PyValueError::new_err("unsupported bone table"));
    }
    let mut total = 0;
    let mut faces = 0;
    let mut bones = Vec::with_capacity(count as usize);
    for (i, b) in body[4..4 + 136 * count as usize]
        .chunks_exact(136)
        .enumerate()
    {
        let nv = integer(&b[96..]);
        let nf = integer(&b[100..]);
        let mat = integer(&b[104..]);
        let parent = integer(&b[108..]);
        if !(0..=65536).contains(&nv)
            || !(0..=200000).contains(&nf)
            || mat < 0
            || mat as usize >= materials
            || !(-1..count).contains(&parent)
            || parent == i as i32
            || floats(&b[32..96]).any(|v| !v.is_finite())
        {
            return Err(PyValueError::new_err("invalid bone geometry or parent"));
        }
        total += nv as usize;
        faces += nf as usize;
        bones.push((nv as usize, nf as usize, mat as usize, parent));
    }
    let geometry = &body[12 + count as usize * 136..];
    if total > 250000 || geometry.len() < total * 32 + faces * 6 {
        return Err(PyValueError::new_err("truncated geometry"));
    }
    if floats(&geometry[..total * 32]).any(|v| !v.is_finite() || v.abs() > 1e7) {
        return Err(PyValueError::new_err("invalid vertex values"));
    }
    let mut p = total * 32;
    for &(nv, nf, _, _) in &bones {
        let end = p + nf * 6;
        if geometry[p..end]
            .chunks_exact(2)
            .any(|b| u16::from_le_bytes([b[0], b[1]]) as usize >= nv)
        {
            return Err(PyValueError::new_err("face index out of bounds"));
        }
        p = end;
    }
    Ok(bones)
}

fn double(bytes: &[u8]) -> f64 {
    f64::from_le_bytes(bytes[..8].try_into().unwrap())
}

fn matrix(bytes: &[u8]) -> [f64; 16] {
    std::array::from_fn(|i| double(&bytes[i * 8..]))
}

fn put(target: &mut [u8], value: f64) {
    target.copy_from_slice(&value.to_le_bytes());
}

#[pyfunction]
pub fn world_matrices<'py>(
    py: Python<'py>,
    parents: Vec<i32>,
    data: &[u8],
    floor: f64,
) -> PyResult<Bound<'py, PyByteArray>> {
    let n = parents.len();
    if n > 800 || data.len() != n * 128 || parents.iter().any(|&p| p < -1 || p >= n as i32) {
        return Err(PyValueError::new_err("invalid bone hierarchy"));
    }
    let mut state = vec![0u8; n];
    let mut worlds: Vec<_> = data.chunks_exact(128).map(matrix).collect();
    let mut stack = Vec::new();
    for index in 0..n {
        let mut next = index as i32;
        while next >= 0 {
            let i = next as usize;
            if state[i] == 2 {
                break;
            }
            if state[i] == 1 {
                return Err(PyValueError::new_err("cyclic bone hierarchy"));
            }
            stack.push(i);
            state[i] = 1;
            next = parents[i];
        }
        while let Some(i) = stack.pop() {
            let p = parents[i];
            if p >= 0 {
                let a = &worlds[i];
                let b = &worlds[p as usize];
                worlds[i] = std::array::from_fn(|k| {
                    let r = k / 4 * 4;
                    let c = k % 4;
                    a[r] * b[c] + a[r + 1] * b[c + 4] + a[r + 2] * b[c + 8] + a[r + 3] * b[c + 12]
                });
            }
            state[i] = 2;
        }
    }
    PyByteArray::new_with(py, data.len(), |buf| {
        for (out, m) in buf.chunks_exact_mut(128).zip(worlds.iter_mut()) {
            m[13] += floor;
            for (part, &v) in out.chunks_exact_mut(8).zip(m.iter()) {
                put(part, v);
            }
        }
        Ok(())
    })
}

#[pyfunction]
pub fn transform<'py>(
    py: Python<'py>,
    vertices: &[u8],
    world: &[u8],
) -> PyResult<Bound<'py, PyByteArray>> {
    if world.len() != 128 || vertices.len() % 32 != 0 || vertices.len() > 250000 * 32 {
        return Err(PyValueError::new_err("invalid transform dimensions"));
    }
    let m = matrix(world);
    PyByteArray::new_with(py, vertices.len() * 2, |out| {
        for (src, dst) in vertices.chunks_exact(32).zip(out.chunks_exact_mut(64)) {
            let v: [f64; 8] = std::array::from_fn(|i| {
                f32::from_le_bytes(src[4 * i..4 * i + 4].try_into().unwrap()) as f64
            });
            for (j, part) in dst.chunks_exact_mut(8).enumerate() {
                let value = if j >= 6 {
                    v[j]
                } else {
                    let c = j % 3;
                    let p = j - c;
                    let value = v[p] * m[c] + v[p + 1] * m[c + 4] + v[p + 2] * m[c + 8];
                    if j < 3 {
                        value + m[12 + c]
                    } else {
                        value
                    }
                };
                if !value.is_finite() {
                    return Err(PyValueError::new_err("invalid transformed vertices"));
                }
                put(part, value);
            }
        }
        Ok(())
    })
}

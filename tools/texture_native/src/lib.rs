use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

fn clear_edges(pixels: &mut [u8], width: usize, height: usize) {
    let mut pending = Vec::new();
    let mut visited = vec![false; width * height];
    let mut visit = |index: usize, stack: &mut Vec<usize>| {
        let start = index * 4;
        if !visited[index] && pixels[start..start + 3] == [255, 0, 255] {
            visited[index] = true;
            pixels[start + 3] = 0;
            stack.push(index);
        }
    };
    for x in 0..width {
        visit(x, &mut pending);
        visit((height - 1) * width + x, &mut pending);
    }
    for y in 0..height {
        visit(y * width, &mut pending);
        visit(y * width + width - 1, &mut pending);
    }
    while let Some(i) = pending.pop() {
        if i % width != 0 {
            visit(i - 1, &mut pending);
        }
        if i % width != width - 1 {
            visit(i + 1, &mut pending);
        }
        if i >= width {
            visit(i - width, &mut pending);
        }
        if i < (height - 1) * width {
            visit(i + width, &mut pending);
        }
    }
}

#[pyfunction]
fn clear_magenta<'py>(
    py: Python<'py>,
    rgba: &[u8],
    width: usize,
    height: usize,
) -> PyResult<Bound<'py, PyBytes>> {
    if width == 0 || height == 0
        || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(rgba.len())
    {
        return Err(PyValueError::new_err("invalid RGBA buffer dimensions"));
    }
    let mut output = rgba.to_vec();
    py.detach(|| clear_edges(&mut output, width, height));
    Ok(PyBytes::new(py, &output))
}

#[pymodule]
fn r2_texture_native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(clear_magenta, module)?)
}

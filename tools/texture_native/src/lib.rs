mod catalog;
mod images;
mod md9;
mod outfit;
mod pmang;
mod pose;
mod scoring;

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
    if width == 0
        || height == 0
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
    module.add_function(wrap_pyfunction!(clear_magenta, module)?)?;
    module.add_class::<outfit::OutfitScores>()?;
    module.add_function(wrap_pyfunction!(md9::read_md9, module)?)?;
    module.add_function(wrap_pyfunction!(md9::transform, module)?)?;
    module.add_function(wrap_pyfunction!(md9::world_matrices, module)?)?;
    module.add_class::<catalog::Catalog>()?;
    module.add_function(wrap_pyfunction!(catalog::catalog_rows, module)?)?;
    module.add_function(wrap_pyfunction!(pmang::pmang_json, module)?)?;
    module.add_function(wrap_pyfunction!(images::palette, module)?)?;
    module.add_function(wrap_pyfunction!(images::threshold, module)?)?;
    module.add_function(wrap_pyfunction!(images::indexed_tga, module)?)?;
    module.add_function(wrap_pyfunction!(scoring::rankings, module)?)?;
    module.add_function(wrap_pyfunction!(scoring::bpm_events, module)?)?;
    module.add_function(wrap_pyfunction!(scoring::hair_order, module)?)?;
    module.add_function(wrap_pyfunction!(scoring::outfit_indices, module)?)?;
    module.add_function(wrap_pyfunction!(pose::read_keys, module)?)?;
    module.add_function(wrap_pyfunction!(pose::local_pose, module)?)?;
    module.add_class::<scoring::CandidateIndex>()
}

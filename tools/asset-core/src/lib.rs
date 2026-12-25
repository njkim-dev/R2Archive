#![forbid(unsafe_code)]
pub mod images;
pub mod md9;
pub mod pose;
pub type Check<T> = Result<T, &'static str>;
pub fn clear_magenta(data: &mut [u8], w: usize, h: usize) -> Check<()> {
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|v| v.checked_mul(4)) != Some(data.len()) {
        return Err("invalid size");
    }
    clear_edges(data, w, h);
    Ok(())
}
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

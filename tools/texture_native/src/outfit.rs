use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use std::collections::{HashMap, HashSet};

#[pyclass(frozen)]
pub struct OutfitScores {
    learned: HashMap<usize, f64>,
    unique: Vec<usize>,
}

fn order(a: f64, b: f64) -> std::cmp::Ordering {
    b.partial_cmp(&a)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
}

#[pymethods]
impl OutfitScores {
    #[new]
    fn new(ids: Vec<usize>, scores: Vec<f64>) -> PyResult<Self> {
        if ids.len() != scores.len() {
            return Err(PyValueError::new_err("example score count"));
        }
        let mut learned = HashMap::with_capacity(ids.len());
        let mut unique = Vec::new();
        for (id, score) in ids.into_iter().zip(scores) {
            let best = learned.entry(id).or_insert_with(|| {
                unique.push(id);
                -1.0
            });
            if score > *best {
                *best = score;
            }
        }
        Ok(Self { learned, unique })
    }

    fn augment(&self, mut indices: Vec<usize>) -> Vec<usize> {
        let mut extra = self.unique.clone();
        extra.sort_by(|a, b| order(self.learned[a], self.learned[b]));
        let mut seen: HashSet<usize> = indices.iter().copied().collect();
        indices.extend(extra.into_iter().take(120).filter(|i| seen.insert(*i)));
        indices
    }

    fn rank(
        &self,
        indices: &[u8],
        data: &[u8],
        single: bool,
        full: bool,
    ) -> PyResult<(Vec<usize>, Vec<f64>)> {
        let count = indices.len() / 8;
        let size = if single { 4 } else { 8 };
        if count * 8 != indices.len() || count * size != data.len() {
            return Err(PyValueError::new_err("candidate score count"));
        }
        let mut scores = Vec::with_capacity(count);
        for (key, raw) in indices.chunks_exact(8).zip(data.chunks_exact(size)) {
            let id = i64::from_le_bytes(key.try_into().unwrap()) as usize;
            let mut value = if single {
                f32::from_le_bytes(raw.try_into().unwrap()) as f64
            } else {
                f64::from_le_bytes(raw.try_into().unwrap())
            };
            if let Some(&other) = self.learned.get(&id) {
                if other > value {
                    value = if single { other as f32 as f64 } else { other };
                }
            }
            scores.push(value);
        }
        let mut positions: Vec<_> = (0..count).collect();
        let compare = |a: &usize, b: &usize| order(scores[*a], scores[*b]).then_with(|| a.cmp(b));
        if !full && count > 120 {
            positions.select_nth_unstable_by(120, compare);
            positions.truncate(120);
        }
        positions.sort_unstable_by(compare);
        Ok((positions, scores))
    }
}

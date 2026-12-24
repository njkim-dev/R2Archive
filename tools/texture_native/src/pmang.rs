use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyList, PyTuple};
use serde::Serialize;
use std::collections::HashMap;

fn norm(value: &str) -> String {
    let mut value = value.to_lowercase();
    value.retain(|c| !c.is_whitespace() && !('\u{1c}'..='\u{1f}').contains(&c));
    value
}
struct Match {
    id: i64,
    url: Option<String>,
    aliases: Vec<String>,
}

#[derive(Serialize)]
struct Item<'a> {
    id: i64,
    name: String,
    artist: String,
    level: i64,
    bpm: f64,
    bpm_max: Option<f64>,
    bpm_display: Option<String>,
    combo: i64,
    image: Option<String>,
    game_index: i64,
    youtube_url: Option<String>,
    matched_song_id: Option<i64>,
    favorite_count: i64,
    aliases: &'a [String],
}

#[pyfunction]
pub fn pmang_json<'py>(
    py: Python<'py>,
    rows: &Bound<'py, PyList>,
    songs: &Bound<'py, PyList>,
) -> PyResult<Bound<'py, PyBytes>> {
    let mut matches = Vec::with_capacity(songs.len());
    let mut direct = HashMap::with_capacity(songs.len());
    let mut alternate = HashMap::new();
    for raw in songs.iter() {
        let (id, name, artist, url, aliases): (
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<Vec<String>>,
        ) = raw.extract()?;
        let artist = norm(artist.as_deref().unwrap_or_default());
        if artist.is_empty() {
            continue;
        }
        let key = norm(name.as_deref().unwrap_or_default());
        let i = matches.len();
        if !key.is_empty() {
            direct.entry((key, artist.clone())).or_insert(i);
        }
        let aliases = aliases.unwrap_or_default();
        for alias in &aliases {
            let key = norm(alias);
            if !key.is_empty() {
                alternate.entry((key, artist.clone())).or_insert(i);
            }
        }
        matches.push(Match {
            id,
            url: url.filter(|v| !v.is_empty()),
            aliases,
        });
    }
    let mut output = Vec::with_capacity(rows.len());
    for raw in rows.iter() {
        let r = raw.cast::<PyTuple>()?;
        if r.len() != 12 {
            return Err(PyValueError::new_err("invalid pmang projection"));
        }
        let name = r
            .get_item(1)?
            .extract::<Option<String>>()?
            .unwrap_or_default();
        let artist = r
            .get_item(2)?
            .extract::<Option<String>>()?
            .unwrap_or_default();
        let key = (norm(&name), norm(&artist));
        let found = direct
            .get(&key)
            .or_else(|| alternate.get(&key))
            .map(|&i| &matches[i]);
        let url = r
            .get_item(10)?
            .extract::<Option<String>>()?
            .unwrap_or_default();
        let url =
            url.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c));
        output.push(Item {
            id: r.get_item(0)?.extract()?,
            name,
            artist,
            level: r.get_item(3)?.extract()?,
            bpm: r.get_item(4)?.extract::<Option<f64>>()?.unwrap_or_default(),
            bpm_max: r.get_item(5)?.extract()?,
            bpm_display: r
                .get_item(6)?
                .extract::<Option<String>>()?
                .filter(|v| !v.is_empty()),
            combo: r.get_item(7)?.extract::<Option<i64>>()?.unwrap_or_default(),
            image: r.get_item(8)?.extract()?,
            game_index: r.get_item(9)?.extract()?,
            youtube_url: if url.is_empty() {
                found.and_then(|m| m.url.clone())
            } else {
                Some(url.to_owned())
            },
            matched_song_id: found.map(|m| m.id),
            favorite_count: r
                .get_item(11)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
            aliases: found.map(|m| m.aliases.as_slice()).unwrap_or_default(),
        });
    }
    let bytes = py
        .detach(|| serde_json::to_vec(&output))
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(PyBytes::new(py, &bytes))
}

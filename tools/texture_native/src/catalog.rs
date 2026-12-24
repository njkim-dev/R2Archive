use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};
use std::collections::{HashMap, HashSet};

const FIELDS: [&str; 27] = [
    "id",
    "name",
    "korea_name",
    "xyx_name",
    "artist",
    "is_ai",
    "level",
    "bpm",
    "real_bpm",
    "combo",
    "combo_warning",
    "time",
    "youtube_url",
    "is_new",
    "file_order",
    "play_count",
    "youtube_view_count",
    "youtube_view_count_only",
    "favorite_count",
    "is_change",
    "image",
    "user_level_avg",
    "user_level_votes",
    "aliases",
    "artist_aliases",
    "same_music_group_id",
    "is_removed",
];

fn stripped(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn aliases<'py>(
    py: Python<'py>,
    values: Bound<'py, PyAny>,
    first: &str,
    exclude: &str,
) -> PyResult<Bound<'py, PyList>> {
    let out = PyList::empty(py);
    let mut seen = HashSet::new();
    seen.insert(stripped(exclude).to_owned());
    seen.insert(String::new());
    let name = stripped(first);
    if seen.insert(name.to_owned()) {
        out.append(name)?;
    }
    if !values.is_none() {
        for item in values.try_iter()? {
            let item = item?;
            if item.is_none() {
                continue;
            }
            let name = stripped(item.extract::<&str>()?);
            if seen.insert(name.to_owned()) {
                out.append(name)?;
            }
        }
    }
    Ok(out)
}

fn fast_id(raw: &str) -> Option<&str> {
    let address = stripped(raw);
    let url = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))?;
    let id = url
        .strip_prefix("www.youtube.com/watch?v=")
        .or_else(|| url.strip_prefix("youtube.com/watch?v="))
        .or_else(|| url.strip_prefix("youtu.be/"))?;
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(id)
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn catalog_columns<'py>(
    py: Python<'py>,
    rows: &Bound<'py, PyList>,
    plays: HashMap<i64, i64>,
    videos: &Bound<'py, PyList>,
    channels: HashSet<String>,
    artists: &Bound<'py, PyAny>,
    xyx: bool,
    ai_lookup: &Bound<'py, PyAny>,
    video_id: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let mut views = HashMap::with_capacity(videos.len());
    for video in videos.iter() {
        let (id, count, channel): (Option<String>, Option<i64>, Option<String>) =
            video.extract()?;
        if let Some(id) = id {
            views.insert(
                id,
                (
                    count.unwrap_or_default(),
                    channel.is_some_and(|c| channels.contains(&c)),
                ),
            );
        }
    }
    let mut totals = HashMap::new();
    let mut keys = Vec::with_capacity(rows.len());
    for raw in rows.iter() {
        let row = raw.cast::<PyTuple>()?;
        if row.len() != 22 {
            return Err(PyValueError::new_err("invalid catalog projection"));
        }
        let id = row.get_item(0)?.extract::<i64>()?;
        let name = row.get_item(1)?.extract::<Option<String>>()?;
        let artist = row.get_item(2)?.extract::<Option<String>>()?;
        let key = (name, artist);
        if !row.get_item(18)?.is_truthy()? {
            if let Some(count) = plays.get(&id) {
                let total = totals.entry(key.clone()).or_insert(0i64);
                *total = total
                    .checked_add(*count)
                    .ok_or_else(|| PyValueError::new_err("play total overflow"))?;
            }
        }
        keys.push(key);
    }
    let mut ai = HashMap::new();
    let mut urls = HashMap::new();
    let round = py.import("builtins")?.getattr("round")?;
    let columns = PyDict::new(py);
    let mut c = Vec::with_capacity(FIELDS.len());
    for name in FIELDS {
        let column = PyList::empty(py);
        columns.set_item(name, &column)?;
        c.push(column);
    }
    for (raw, key) in rows.iter().zip(keys) {
        let r = raw.cast::<PyTuple>()?;
        let name = key.0.as_deref().unwrap_or_default();
        let artist = key.1.as_deref().unwrap_or_default();
        let counterpart = r
            .get_item(14)?
            .extract::<Option<String>>()?
            .unwrap_or_default();
        let is_ai = if let Some(&enabled) = ai.get(artist) {
            enabled
        } else {
            let enabled = ai_lookup.call1((artist, artists))?.is_truthy()?;
            ai.insert(artist.to_owned(), enabled);
            enabled
        };
        let url = r.get_item(10)?;
        let url = url.extract::<Option<&str>>()?.unwrap_or_default();
        let (count, only) = if let Some(&pair) = urls.get(url) {
            pair
        } else {
            let pair = if url.is_empty() {
                None
            } else if let Some(id) = fast_id(url) {
                views.get(id)
            } else {
                video_id
                    .call1((url,))?
                    .extract::<Option<String>>()?
                    .and_then(|id| views.get(&id))
            };
            let pair = pair.copied().unwrap_or((0, false));
            urls.insert(url.to_owned(), pair);
            pair
        };
        let image = r.get_item(13)?.extract::<Option<String>>()?;
        let image = if xyx {
            image.map(|s| {
                let value = stripped(&s).replace('\\', "/");
                if value.starts_with("rnr_image/") {
                    format!("xyx/{value}")
                } else {
                    value
                }
            })
        } else {
            image
        };
        c[0].append(r.get_item(0)?)?;
        c[1].append(name)?;
        c[2].append(if xyx { counterpart.as_str() } else { "" })?;
        c[3].append(if xyx { "" } else { counterpart.as_str() })?;
        c[4].append(artist)?;
        c[5].append(is_ai)?;
        c[6].append(r.get_item(3)?.extract::<Option<f64>>()?.unwrap_or_default())?;
        c[7].append(r.get_item(4)?.extract::<Option<f64>>()?.unwrap_or_default())?;
        c[8].append(r.get_item(5)?.extract::<Option<f64>>()?)?;
        c[9].append(r.get_item(6)?.extract::<Option<i64>>()?.unwrap_or_default())?;
        c[10].append(r.get_item(7)?.is_truthy()?)?;
        let duration = r.get_item(8)?;
        c[11].append(duration.extract::<Option<&str>>()?.unwrap_or_default())?;
        c[12].append(url)?;
        c[13].append(r.get_item(11)?.is_truthy()?)?;
        c[14].append(
            r.get_item(12)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
        )?;
        c[15].append(totals.get(&key).copied().unwrap_or_default())?;
        c[16].append(count)?;
        c[17].append(only)?;
        c[18].append(
            r.get_item(21)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
        )?;
        c[19].append(r.get_item(9)?.is_truthy()?)?;
        c[20].append(image.filter(|s| !s.is_empty()))?;
        let avg = r.get_item(19)?;
        if avg.is_none() {
            c[21].append(py.None())?;
        } else {
            c[21].append(round.call1((avg, 2))?)?;
        }
        c[22].append(
            r.get_item(20)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
        )?;
        if xyx {
            c[23].append(aliases(py, r.get_item(15)?, &counterpart, "")?)?;
            c[24].append(aliases(py, r.get_item(16)?, "", artist)?)?;
        } else {
            for idx in [15, 16] {
                let value = r.get_item(idx)?;
                if value.is_none() {
                    c[idx + 8].append(PyList::empty(py))?;
                } else {
                    c[idx + 8].append(value)?;
                }
            }
        }
        c[25].append(r.get_item(17)?)?;
        c[26].append(r.get_item(18)?.is_truthy()?)?;
    }
    Ok(columns)
}

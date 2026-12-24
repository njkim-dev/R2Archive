use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyList, PyTuple};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

macro_rules! catalog_fields {
    ($($field:ident: $ty:ty),+ $(,)?) => {
        #[derive(Serialize)]
        struct Song { $($field: $ty),+ }

        #[derive(Serialize)]
        struct Columns<'a> { $($field: Vec<&'a $ty>),+ }

        impl Catalog {
            fn columns(&self) -> Columns<'_> {
                Columns { $($field: self.rows.iter().map(|s| &s.$field).collect()),+ }
            }
        }
    };
}

catalog_fields! {
 id:i64, name:String, korea_name:String, xyx_name:String, artist:String, is_ai:bool,
 level:f64, bpm:f64, real_bpm:Option<f64>, combo:i64, combo_warning:bool, time:String,
 youtube_url:String, is_new:bool, file_order:i64, play_count:i64, youtube_view_count:i64,
 youtube_view_count_only:bool, favorite_count:i64, is_change:bool, image:Option<String>,
 user_level_avg:Option<f64>, user_level_votes:i64, aliases:Vec<String>,artist_aliases:Vec<String>,
 same_music_group_id:Option<i64>,is_removed:bool,
}

#[derive(Serialize)]
struct Compact<'a> {
    columns: Columns<'a>,
}

#[pyclass(frozen)]
pub struct Catalog {
    rows: Vec<Song>,
}

#[pymethods]
impl Catalog {
    fn render<'py>(&self, py: Python<'py>, compact: bool) -> PyResult<Bound<'py, PyBytes>> {
        let data = py
            .detach(|| {
                if compact {
                    serde_json::to_vec(&Compact {
                        columns: self.columns(),
                    })
                } else {
                    serde_json::to_vec(&self.rows)
                }
            })
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(PyBytes::new(py, &data))
    }
}

fn stripped(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn alias_list(
    values: Bound<'_, PyAny>,
    xyx: bool,
    first: &str,
    exclude: &str,
) -> PyResult<Vec<String>> {
    let mut out = Vec::new();
    if xyx && !stripped(first).is_empty() {
        out.push(stripped(first).to_owned());
    }
    if !values.is_none() {
        for item in values.try_iter()? {
            let item = item?;
            if xyx && item.is_none() {
                continue;
            }
            let value = item.extract::<&str>()?;
            let name = if xyx { stripped(value) } else { value };
            if !xyx
                || (!name.is_empty() && name != stripped(exclude) && !out.iter().any(|s| s == name))
            {
                out.push(name.to_owned());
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
pub fn catalog_rows<'py>(
    py: Python<'py>,
    rows: &Bound<'py, PyList>,
    plays: HashMap<i64, i64>,
    videos: &Bound<'py, PyList>,
    channels: HashSet<String>,
    artists: &Bound<'py, PyAny>,
    xyx: bool,
    ai_lookup: &Bound<'py, PyAny>,
    video_id: &Bound<'py, PyAny>,
    removed: bool,
    image_lookup: &Bound<'py, PyAny>,
) -> PyResult<Catalog> {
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
        if row.get_item(18)?.is_truthy()? == removed {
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
    let mut result = Vec::with_capacity(rows.len());
    let mut images = HashMap::new();
    for (raw, key) in rows.iter().zip(keys) {
        let r = raw.cast::<PyTuple>()?;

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
        let image = if xyx && removed {
            if let Some(cached) = images.get(&image) {
                Option::<String>::clone(cached)
            } else {
                let value = image_lookup
                    .call1((image.as_deref(),))?
                    .extract::<Option<String>>()?;
                images.insert(image, value.clone());
                value
            }
        } else if xyx {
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
        let avg = r.get_item(19)?;
        let user_level_avg = if avg.is_none() {
            None
        } else {
            Some(round.call1((avg, 2))?.extract::<f64>()?)
        };
        let aliases = alias_list(r.get_item(15)?, xyx, &counterpart, "")?;
        let artist_aliases = alias_list(r.get_item(16)?, xyx, "", artist)?;
        let play_count = totals.get(&key).copied().unwrap_or_default();
        let (korea_name, xyx_name) = if xyx {
            (counterpart, String::new())
        } else {
            (String::new(), counterpart)
        };
        result.push(Song {
            id: r.get_item(0)?.extract()?,
            name: key.0.unwrap_or_default(),
            korea_name,
            xyx_name,
            artist: key.1.unwrap_or_default(),
            is_ai,
            level: r.get_item(3)?.extract::<Option<f64>>()?.unwrap_or_default(),
            bpm: r.get_item(4)?.extract::<Option<f64>>()?.unwrap_or_default(),
            real_bpm: r.get_item(5)?.extract()?,
            combo: r.get_item(6)?.extract::<Option<i64>>()?.unwrap_or_default(),
            combo_warning: r.get_item(7)?.is_truthy()?,
            time: r
                .get_item(8)?
                .extract::<Option<String>>()?
                .unwrap_or_default(),
            youtube_url: url.to_owned(),
            is_new: r.get_item(11)?.is_truthy()?,
            file_order: r
                .get_item(12)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
            play_count,
            youtube_view_count: count,
            youtube_view_count_only: only,
            favorite_count: r
                .get_item(21)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
            is_change: r.get_item(9)?.is_truthy()?,
            image: image.filter(|s| !s.is_empty()),
            user_level_avg,
            user_level_votes: r
                .get_item(20)?
                .extract::<Option<i64>>()?
                .unwrap_or_default(),
            aliases,
            artist_aliases,
            same_music_group_id: r.get_item(17)?.extract()?,
            is_removed: r.get_item(18)?.is_truthy()?,
        });
    }
    Ok(Catalog { rows: result })
}

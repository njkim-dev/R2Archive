use super::{catalog, deployment};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::Command,
};
type E = Box<dyn std::error::Error + Send + Sync>;
type R<T> = Result<T, E>;

fn redacted(bytes: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<V>(bytes) else {
        return "proxy process diagnostic".into();
    };
    if !v.is_object() {
        return "proxy process diagnostic".into();
    }
    let mut out = json!({});
    for key in ["ts", "status", "duration"] {
        if v[key].is_number() {
            out[key] = v[key].clone()
        }
    }
    if let Some(level @ ("debug" | "info" | "warn" | "error" | "fatal" | "panic")) =
        v["level"].as_str()
    {
        out["level"] = json!(level);
    }
    if let Some(
        logger @ ("http.log.error" | "http.log.access" | "http" | "admin" | "tls"
        | "http.auto_https" | "admin.api"),
    ) = v["logger"].as_str()
    {
        out["logger"] = json!(logger)
    }
    if v["request"].is_object() {
        let method = match v["request"]["method"].as_str() {
            Some(m @ ("GET" | "POST" | "HEAD" | "PUT" | "PATCH" | "DELETE" | "OPTIONS")) => m,
            _ => "OTHER",
        };
        out["request"] = json!({"method":method});
    }
    let msg = v["msg"].as_str().unwrap_or("").to_ascii_lowercase();
    out["msg"] = json!(if msg.contains("dial tcp") {
        "dial tcp [IP] failed"
    } else if msg.contains("timeout") {
        "proxy timeout"
    } else if msg.contains("connection reset") {
        "connection reset"
    } else if msg.contains("broken pipe") {
        "broken pipe"
    } else if msg.contains("configuration is valid") {
        "configuration is valid"
    } else if msg.contains("shutting down") {
        "proxy shutting down"
    } else if msg.contains("server running") {
        "proxy running"
    } else if v.get("request").is_some() {
        "proxy request diagnostic"
    } else {
        "proxy process diagnostic"
    });
    out.to_string()
}

async fn scrub(r: impl AsyncRead + Unpin) -> io::Result<()> {
    let mut stream = BufReader::new(r);
    let mut line = Vec::new();
    let mut skip = false;
    loop {
        let chunk = stream.fill_buf().await?;
        let stop = chunk.is_empty();
        let split = chunk.iter().position(|b| *b == b'\n');
        let length = split.unwrap_or(chunk.len());
        if line.len() + length > 65536 {
            skip = true
        }
        if !skip {
            line.extend_from_slice(&chunk[..length])
        }
        if (split.is_some() || stop) && (!line.is_empty() || skip) {
            let safe = if skip {
                "proxy process diagnostic".to_owned()
            } else {
                redacted(&line)
            };
            writeln!(io::stdout().lock(), "{safe}")?;
            line.clear();
            skip = false;
        }
        if stop {
            return Ok(());
        }
        stream.consume(length + usize::from(split.is_some()));
    }
}
async fn caddy(validate: bool) -> R<()> {
    use std::process::Stdio;
    #[cfg(unix)]
    let (mut term, mut hup, mut int) = {
        use tokio::signal::unix::{SignalKind as K, signal};
        (
            signal(K::terminate())?,
            signal(K::hangup())?,
            signal(K::interrupt())?,
        )
    };
    let mut child = Command::new("caddy")
        .args([
            if validate { "validate" } else { "run" },
            "--config",
            &env::var("R2_CADDYFILE").unwrap_or_else(|_| "/etc/caddy/Caddyfile".into()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let out = tokio::spawn(scrub(child.stdout.take().ok_or("stdout")?));
    let err = tokio::spawn(scrub(child.stderr.take().ok_or("stderr")?));
    #[cfg(unix)]
    let status = loop {
        let sig = tokio::select! {
            done=child.wait()=>break done?,
            _=term.recv()=>"-TERM",
            _=int.recv()=>"-INT",
            _=hup.recv()=>"-HUP",
        };
        if let Some(id) = child.id() {
            let _ = Command::new("/bin/kill")
                .arg(sig)
                .arg(id.to_string())
                .stderr(Stdio::null())
                .status()
                .await?;
        }
        if sig != "-HUP" {
            break match tokio::time::timeout(Duration::from_secs(100), child.wait()).await {
                Ok(done) => done?,
                Err(_) => {
                    child.kill().await?;
                    child.wait().await?
                }
            };
        }
    };
    #[cfg(not(unix))]
    let status = child.wait().await?;
    out.await??;
    err.await??;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1))
    }
    Ok(())
}
fn regular(path: &Path) -> R<fs::File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err("unexpected entry".into());
    }
    Ok(fs::File::open(path)?)
}
fn publish(src: &Path, dst: &Path) -> R<()> {
    for p in [src, dst] {
        if !fs::symlink_metadata(p)?.is_dir() {
            return Err("not a directory".into());
        }
    }
    let mut files = fs::read_dir(src)?.collect::<io::Result<Vec<_>>>()?;
    files.sort_by_key(|e| e.file_name());
    if files.is_empty() {
        return Err("no assets".into());
    }
    for entry in &files {
        let mut source = regular(&entry.path())?;
        let dest = dst.join(entry.file_name());
        if !dest.try_exists()? {
            let temp = dst.join(format!(".r2part-{:032x}", rand::random::<u128>()));
            let mut part = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            let copied = (|| -> io::Result<()> {
                io::copy(&mut source, &mut part)?;
                part.sync_all()?;
                drop(part);
                match fs::hard_link(&temp, &dest) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                    status => status,
                }
            })();
            fs::remove_file(&temp)?;
            copied?;
        }
        let mut left = regular(&entry.path())?;
        let mut right = regular(&dest)?;
        if left.metadata()?.len() != right.metadata()?.len() {
            return Err("asset collision".into());
        }
        let (mut a, mut b) = ([0u8; 32768], [0u8; 32768]);
        loop {
            let n = left.read(&mut a)?;
            if n == 0 {
                break;
            }
            right.read_exact(&mut b[..n])?;
            if a[..n] != b[..n] {
                return Err("asset collision".into());
            }
        }
    }
    println!("Published or verified {} frontend assets", files.len());
    Ok(())
}

fn directory(key: &str, default: &str) -> PathBuf {
    env::var_os(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}
fn migration_source(path: &Path) -> R<PathBuf> {
    let root = path.canonicalize()?;
    let generation = root.join("..data");
    if generation.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        return Ok(root);
    }
    let target = generation.canonicalize()?;
    if !target.starts_with(&root) || target == root || !target.is_dir() {
        return Err("invalid migration mount".into());
    }
    Ok(target)
}
async fn migrate(baseline: bool) -> R<()> {
    let path = migration_source(&directory("R2_MIGRATIONS", "/migrations"))?;
    let mut files = Vec::new();
    for item in fs::read_dir(&path)? {
        let file = item?.path();
        if file.extension().is_none_or(|x| x != "sql") {
            continue;
        }
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("name")?
            .to_owned();
        let mut raw = String::new();
        regular(&file)?.read_to_string(&mut raw)?;
        let source = raw.replace("\r\n", "\n").replace('\r', "\n");
        let digest = |text: &str| format!("{:x}", Sha256::digest(text.as_bytes()));
        let ids = [
            digest(&source),
            digest(&raw),
            digest(&source.replace('\n', "\r\n")),
        ];
        files.push((name, source, ids));
    }
    if files.is_empty() {
        return Err("no migrations".into());
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let pool = deployment::task_database(false).await?;
    let mut db = pool.get().await?;
    let tx = db.transaction().await?;
    tx.batch_execute("SET LOCAL lock_timeout='30s'; SET LOCAL statement_timeout='15min'; SELECT pg_advisory_xact_lock(824244512);").await?;
    let exists=tx.query_one("SELECT to_regclass('public.schema_migrations') IS NOT NULL,to_regclass('public.songs') IS NOT NULL",&[]).await?;
    let initial = baseline && !exists.get::<_, bool>(0) && exists.get::<_, bool>(1);
    tx.batch_execute("CREATE TABLE IF NOT EXISTS public.schema_migrations(filename TEXT PRIMARY KEY,checksum CHAR(64) NOT NULL,applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW())").await?;
    let mut added = 0;
    for (file, sql, ids) in files {
        if let Some(row) = tx
            .query_opt(
                "SELECT checksum::text FROM public.schema_migrations WHERE filename=$1",
                &[&file],
            )
            .await?
        {
            let old: String = row.try_get(0)?;
            if !ids.iter().any(|s| s == old.trim()) {
                return Err("migration mismatch".into());
            }
            if old.trim() != ids[0] {
                tx.execute(
                    "UPDATE public.schema_migrations SET checksum=$2 WHERE filename=$1",
                    &[&file, &ids[0]],
                )
                .await?;
            }
            continue;
        }
        if !initial {
            tx.batch_execute(&sql).await?
        }
        tx.execute(
            "INSERT INTO public.schema_migrations(filename,checksum) VALUES ($1,$2)",
            &[&file, &ids[0]],
        )
        .await?;
        added += 1;
    }
    tx.commit().await?;
    println!("baseline={initial} tracked={added}");
    Ok(())
}

fn videos(batch: &V, allowed: &[String]) -> R<Vec<V>> {
    let mut out = vec![];
    for row in batch
        .get("items")
        .and_then(V::as_array)
        .ok_or("invalid metadata")?
    {
        let s = &row["snippet"];
        let Some(id) = row["id"]
            .as_str()
            .filter(|id| allowed.iter().any(|x| x == id))
        else {
            continue;
        };
        let Some(channel) = s["channelId"].as_str().filter(|a| !a.is_empty()) else {
            continue;
        };
        let Some(count) = row["statistics"].get("viewCount") else {
            continue;
        };
        let n = count
            .as_i64()
            .or_else(|| count.as_str()?.parse().ok())
            .filter(|x| *x >= 0)
            .ok_or("invalid count")?;
        let image = ["high", "medium", "default"]
            .iter()
            .find_map(|k| s["thumbnails"][*k]["url"].as_str());
        out.push(json!({"channel_id":channel,"channel_title":s["channelTitle"].as_str().unwrap_or_default(),"video_id":id,"video_title":s["title"].as_str().unwrap_or_default(),"video_description":s["description"].as_str().unwrap_or_default(),"published_at":s["publishedAt"].as_str(),"thumbnail_url":image,"youtube_view_count":n}));
    }
    Ok(out)
}
async fn upsert(pool: &deadpool_postgres::Pool, data: &[V]) -> R<u64> {
    let mut db = pool.get().await?;
    let tx = db.transaction().await?;
    let mut saved = 0;
    for row in data {
        saved+=tx.execute("INSERT INTO youtube_channel_videos(channel_id,channel_title,video_id,video_title,video_description,published_at,thumbnail_url,youtube_view_count,view_count_updated_at)
        SELECT v.channel_id,v.channel_title,v.video_id,v.video_title,v.video_description,v.published_at,v.thumbnail_url,v.youtube_view_count,now() FROM jsonb_populate_record(NULL::youtube_channel_videos,$1) v
        ON CONFLICT(channel_id,video_id) DO UPDATE SET channel_title=excluded.channel_title,video_title=excluded.video_title,video_description=excluded.video_description,published_at=excluded.published_at,thumbnail_url=excluded.thumbnail_url,youtube_view_count=excluded.youtube_view_count,view_count_updated_at=now(),updated_at=now()",&[row]).await?;
    }
    tx.commit().await?;
    Ok(saved)
}
async fn refresh(dry: bool) -> R<()> {
    let key = env::var("YOUTUBE_API_KEY")?;
    if key.trim().is_empty() {
        return Err("missing credentials".into());
    }
    let pool = deployment::task_database(false).await?;
    let rows=pool.get().await?.query("SELECT youtube_url FROM songs UNION SELECT youtube_url FROM xyx_songs UNION SELECT youtube_url FROM pmang_songs",&[]).await?;
    let ids: Vec<_> = rows
        .into_iter()
        .filter_map(|r| catalog::video_id(r.get::<_, Option<&str>>(0)?))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()?;
    let mut data = vec![];
    for batch in ids.chunks(50) {
        let mut res = client
            .get("https://www.googleapis.com/youtube/v3/videos")
            .query(&[
                ("part", "snippet,statistics"),
                ("id", batch.join(",").as_str()),
                ("maxResults", "50"),
            ])
            .header("X-Goog-Api-Key", &key)
            .send()
            .await?
            .error_for_status()?;
        if !res.status().is_success() {
            return Err("invalid response".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await? {
            if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err("response too large".into());
            }
            bytes.extend_from_slice(&chunk)
        }
        data.extend(videos(&serde_json::from_slice(&bytes)?, batch)?);
    }
    let saved = if dry { 0 } else { upsert(&pool, &data).await? };
    let n = data
        .iter()
        .filter_map(|row| row["video_id"].as_str())
        .collect::<BTreeSet<_>>()
        .len();
    println!(
        "linked_video_ids={} refreshed={n} unavailable={} saved={saved} dry_run={dry}",
        ids.len(),
        ids.len().saturating_sub(n)
    );
    Ok(())
}
pub(super) async fn dispatch() -> bool {
    let args: Vec<_> = env::args().skip(1).collect();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["web"] => caddy(false).await,
        ["validate-web"] => caddy(true).await,
        ["redact"] => scrub(tokio::io::stdin()).await.map_err(E::from),
        ["publish-assets"] => publish(
            &directory("R2_BUNDLE", "/srv/assets"),
            &directory("R2_RELEASE", "/release-data"),
        ),
        ["migrate"] | ["migrate", "--baseline-existing"] if deployment::DEPLOY => {
            migrate(args.len() == 2).await
        }
        ["youtube-views"] | ["youtube-views", "--dry-run"] if deployment::DEPLOY => {
            refresh(args.len() == 2).await
        }
        _ => return false,
    };
    if result.is_err() {
        eprintln!("operation failed: {}", words[0]);
        std::process::exit(1)
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allow_list_only() {
        let msg=redacted(br#"{"request":{"method":"GET","uri":"CANARY","remote_ip":"2001:db8::1"},"level":"error","err_id":"CANARY","msg":"dial tcp 192.0.2.1","logger":"CANARY","duration":1.0}"#);
        assert!(
            !msg.contains("CANARY")
                && !msg.contains("2001:")
                && !msg.contains("192.0.")
                && msg.contains("GET")
                && msg.contains("[IP]")
        );
        assert!(!redacted(b"bad CANARY").contains("CANARY"));
    }
    #[test]
    fn partial_metadata() {
        let b = json!({"items":[{"id":"abcdefghijk","snippet":{"channelId":"fixture","thumbnails":{"high":{"url":"h"},"default":{"url":"d"}}},"statistics":{"viewCount":"9999999999"}},{"id":"other","statistics":{"viewCount":"0"}},{"id":"abcdefghijk"}]});
        let v = videos(&b, &["abcdefghijk".into()]).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["thumbnail_url"], "h");
        assert_eq!(v[0]["youtube_view_count"], 9999999999_i64);
        assert!(videos(&json!({"items":false}), &[]).is_err());
    }
}

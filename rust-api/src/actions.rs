use super::*;
fn valid(v: Option<&str>, min: usize, max: usize) -> bool {
    v.is_some_and(|s| (min..=max).contains(&s.chars().count()))
}
fn changed(add: bool) -> Response {
    (
        if add {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(json!({"ok":true})),
    )
        .into_response()
}
pub async fn exists(c: &Ctx, sid: i32, pm: bool) -> Result<()> {
    let query = if pm {
        "select 1 from pmang_songs where id=$1"
    } else if c.cn() {
        "select 1 from xyx_songs where id=$1"
    } else {
        "select 1 from songs where id=$1 and is_removed is not true"
    };
    if c.db.query_opt(query, &[&sid]).await?.is_none() {
        return Err(fail(
            404,
            if pm {
                "곡을 찾을 수 없습니다"
            } else {
                "Song not found"
            },
        ));
    }
    Ok(())
}
pub async fn run(c: &mut Ctx) -> Result<Response> {
    let route = c.route.as_str();
    let cn = c.cn();
    let pm = route.contains("pmang-");
    let p = c.prefix();
    let add = c.method == Method::POST;
    let table = if pm {
        "pmang_favorites"
    } else if cn {
        "xyx_user_favorites"
    } else {
        "user_favorites"
    };
    if route.ends_with("flags") || route.ends_with("pmang-favorites") {
        let Some(uid) = c.uid else {
            return Ok(ok(if pm {
                json!({"favorites":[]})
            } else if cn {
                json!({"favorites":[],"played":[],"played_all":[]})
            } else {
                json!({"favorites":[],"played":[]})
            }));
        };
        let ids = |v: Vec<Row>| v.iter().map(|r| r.get::<_, i32>(0)).collect::<Vec<_>>();
        let favorites = ids(c
            .db
            .query(
                &format!("SELECT song_id FROM {table} WHERE user_id=$1"),
                &[&uid],
            )
            .await?);
        if pm {
            return Ok(ok(json!({"favorites":favorites})));
        }
        let played = ids(c
            .db
            .query(
                &format!("SELECT song_id FROM {p}user_plays WHERE user_id=$1"),
                &[&uid],
            )
            .await?);
        let played_all=ids(c.db.query(&format!("SELECT DISTINCT s2.id FROM {p}user_plays up JOIN {p}songs s1 ON s1.id=up.song_id JOIN {p}songs s2 ON s2.name=s1.name AND s2.artist=s1.artist WHERE up.user_id=$1"),&[&uid]).await?);
        return Ok(ok(
            json!({"favorites":favorites,"played":played,"played_all":played_all}),
        ));
    }
    if route.ends_with("/perceived/mine") {
        let uid = c.uid()?;
        let mut v = json!({});
        for row in
            c.db.query(
                "SELECT song_id,level::float FROM perceived_difficulty WHERE user_id=$1",
                &[&uid],
            )
            .await?
        {
            v[row.get::<_, i32>(0).to_string()] = json!(row.get::<_, f64>(1))
        }
        let mut r = ok(v);
        r.headers_mut().insert(
            "cache-control",
            HeaderValue::from_static("private, no-store"),
        );
        r.headers_mut()
            .insert("vary", HeaderValue::from_static("Cookie"));
        return Ok(r);
    }
    let sid = c.id("song_id")?;
    if route.contains("favorites/") {
        let uid = c.uid()?;
        let sql = if add {
            exists(c, sid, pm).await?;
            format!("INSERT INTO {table}(user_id,song_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        } else {
            format!("DELETE FROM {table} WHERE user_id=$1 AND song_id=$2")
        };
        c.db.execute(&sql, &[&uid, &sid]).await?;
        c.invalidate();
        return Ok(changed(add));
    }
    if route.ends_with("/play") {
        c.limit(60, 60, false).await?;
        let session = c.b["session_id"]
            .as_str()
            .filter(|v| (8..=64).contains(&v.chars().count()))
            .ok_or_else(|| fail(422, "Invalid session_id"))?;
        exists(c, sid, false).await?;
        let tx = c.db.transaction().await?;
        tx.execute(&format!("INSERT INTO {p}play_logs(song_id,played_at,session_id) VALUES($1,NOW(),$2) ON CONFLICT (song_id,session_id) DO NOTHING"),&[&sid,&session]).await?;
        if let Some(uid) = c.uid {
            tx.execute(&format!("INSERT INTO {p}user_plays(user_id,song_id,play_count,last_played_at) VALUES($1,$2,1,NOW()) ON CONFLICT(user_id,song_id) DO UPDATE SET play_count={p}user_plays.play_count+1,last_played_at=NOW()"),&[&uid,&sid]).await?;
        }
        tx.commit().await?;
        c.invalidate();
        return Ok((
            StatusCode::NO_CONTENT,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
        )
            .into_response());
    }
    if !pm || add {
        exists(c, sid, pm).await?
    }
    if route.ends_with("/comments") {
        let t = if pm {
            "pmang_comments".to_string()
        } else {
            format!("{p}comments")
        };
        if !add {
            let sql = if pm {
                "SELECT c.id,coalesce(u.nickname,c.nickname,'') AS nickname,c.content,c.created_at FROM pmang_comments c LEFT JOIN users u ON u.id=c.user_id WHERE c.song_id=$1 ORDER BY c.created_at DESC".to_owned()
            } else {
                format!(
                    "SELECT id,nickname,content,created_at,null AS perceived_level FROM {t} WHERE song_id=$1 ORDER BY created_at DESC"
                )
            };
            return Ok(ok(V::Array(c.values(&sql, &[&sid]).await?)));
        }
        c.limit(5, 60, true).await?;
        c.limit(20, 3600, true).await?;
        let content = c.b["content"].as_str();
        let nick = c.b["nickname"].as_str().unwrap_or("");
        if !valid(content, 1, 1000) || nick.chars().count() > 30 {
            return Err(fail(422, "Invalid comment"));
        }
        let nickname = if let Some(uid) = c.uid {
            c.db.query_opt("select nickname from users where id=$1", &[&uid])
                .await?
                .and_then(|r| r.get::<_, Option<String>>(0))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| fail(422, "닉네임을 먼저 설정해주세요"))?
        } else if nick.trim().is_empty() {
            format!(
                "댓글작성자{}",
                c.db.query_one("select nextval('anon_comment_seq')", &[])
                    .await?
                    .get::<_, i64>(0)
            )
        } else {
            nick.trim().to_owned()
        };
        let row=c.db.query_one(&format!("insert into {t}(song_id,nickname,content,user_id) values($1,$2,$3,$4) returning json_build_object('id',id,'nickname',nickname,'content',content,'created_at',created_at)"),&[&sid,&nickname,&content,&c.uid]).await?;
        let mut v: V = row.get(0);
        if !pm {
            v["perceived_level"] = V::Null
        }
        return Ok((StatusCode::CREATED, Json(v)).into_response());
    }
    if route.ends_with("/stats") {
        let anon =
            c.h.get("x-vote-key")
                .and_then(|v| v.to_str().ok())
                .or_else(|| c.q.get("anon_id").map(String::as_str))
                .filter(|s| !s.is_empty());
        let votes=c.db.query(&format!("SELECT level::float,CASE WHEN (($2::int IS NOT NULL AND user_id=$2) OR ($2 IS NULL AND user_id IS NULL AND anon_id=$3)) THEN json_build_object('level',level::float,'opinion',opinion) END FROM {p}perceived_difficulty WHERE song_id=$1"),&[&sid,&c.uid,&anon]).await?;
        let mut sum = 0.;
        let mut bins = [0; 24];
        let mut mine = V::Null;
        for r in &votes {
            let v: f64 = r.get(0);
            sum += v;
            bins[((v - 0.5) * 2.).round_ties_even().clamp(0., 23.) as usize] += 1;
            if let Some(mut m) = r.get::<_, Option<V>>(1) {
                m["level"] = json!(v);
                mine = m;
            }
        }
        return Ok(ok(
            json!({"avg":(!votes.is_empty()).then(||catalog::round(sum/votes.len() as f64)),"total_votes":votes.len(),"bins":bins,"my_vote":mine}),
        ));
    }
    if !route.ends_with("/perceived") {
        return Err(fail(404, "Not Found"));
    }
    c.limit(10, 3600, true).await?;
    let del = c.method == Method::DELETE;
    let uid = c.uid;
    let anon = c.b["anon_id"].as_str();
    let opinion = c.b["opinion"].as_str();
    let level = c.b["level"].as_f64();
    if anon.is_some() && !valid(anon, 8, 64)
        || !del
            && (!level.is_some_and(|x| (0.5..=12.).contains(&x))
                || opinion.is_some_and(|s| s.chars().count() > 500))
    {
        return Err(fail(422, "Invalid vote"));
    }
    if anon.is_none() && uid.is_none() {
        return Err(fail(422, "식별자가 없습니다"));
    }
    let tx = c.db.transaction().await?;
    let (src, dest, other) = if cn {
        ("xyx", "kr", "")
    } else {
        ("kr", "xyx", "xyx_")
    };
    let mut targets = vec![(p, sid)];
    for row in tx.query(&format!("SELECT DISTINCT {dest}_song_id FROM song_server_links WHERE {src}_song_id=$1 AND confidence=100"),&[&sid]).await?{targets.push((other,row.get::<_,i32>(0)))}
    let mut locks = targets.clone();
    locks.sort();
    for (prefix, id) in locks {
        tx.query_one(
            "SELECT pg_advisory_xact_lock($1,$2)",
            &[
                &(if prefix.is_empty() {
                    62100i32
                } else {
                    62101i32
                }),
                &id,
            ],
        )
        .await?;
    }
    for (i, (prefix, id)) in targets.iter().enumerate() {
        let t = format!("{prefix}perceived_difficulty");
        let key = "song_id=$1 and ((user_id=$2::int) or (user_id is null and anon_id=$3::text))";
        if del {
            let count = tx
                .execute(&format!("delete from {t} where {key}"), &[&id, &uid, &anon])
                .await?;
            if i == 0 && count == 0 {
                return Err(fail(404, "투표 내역이 없습니다"));
            }
            continue;
        }
        let row=tx.query_opt(&format!("select id,user_id is not null from {t} where {key} order by user_id nulls last limit 1 for update"),&[&id,&uid,&anon]).await?;
        if let Some(r) = row {
            if i == 0 && add && (uid.is_none() || r.get::<_, bool>(1)) {
                return Err(fail(409, "이미 투표했습니다. 수정은 PUT을 사용해주세요"));
            }
            tx.execute(&format!("UPDATE {t} SET user_id=$1,anon_id=CASE WHEN $1::int is null THEN anon_id ELSE null END,level=$2::float,opinion=$3,updated_at=now() WHERE id=$4"),&[&uid,&level,&opinion,&r.get::<_,i32>(0)]).await?;
        } else {
            if i == 0 && !add {
                return Err(fail(
                    404,
                    "투표 내역이 없습니다. 등록은 POST를 사용해주세요",
                ));
            }
            tx.execute(&format!("INSERT INTO {t}(song_id,user_id,anon_id,level,opinion) VALUES($1,$2,$3,$4::float,$5)"),&[&id,&uid,&anon.filter(|_|uid.is_none()),&level,&opinion]).await?;
        }
    }
    tx.commit().await?;
    c.invalidate();
    Ok(changed(add))
}

from fastapi import APIRouter, HTTPException, Request
from auth import get_current_user_id, require_admin
from database import get_conn
from bpm_timeline import parse_bpm_timeline as _parse_bpm_timeline
from catalog_queries import catalog_meta, catalog_rows, rating_joins
from catalog_cache import kr_lists, kr_meta
from models import SongListItem, SongDetail, MetaResponse, BpmPoint, PlayLogCreate, SongServerCounterpart
from rate_limit import limiter
from youtube_views import load_youtube_view_data, youtube_view_fields_for_url

router = APIRouter(prefix="/api", tags=["songs"])

ACTIVE_SONG_SQL = "COALESCE(is_removed, FALSE) IS FALSE"
ACTIVE_SONG_ALIAS_SQL = "COALESCE(s.is_removed, FALSE) IS FALSE"
REMOVED_SONG_ALIAS_SQL = "COALESCE(s.is_removed, FALSE) IS TRUE"


def ensure_active_song(cur, song_id: int) -> None:
    cur.execute(
        f"SELECT 1 FROM songs WHERE id = %s AND {ACTIVE_SONG_SQL}",
        (song_id,),
    )
    if not cur.fetchone():
        raise HTTPException(status_code=404, detail="Song not found")


def get_active_song_combo(cur, song_id: int) -> int | None:
    cur.execute(
        f"SELECT COALESCE(real_combo, combo) FROM songs WHERE id = %s AND {ACTIVE_SONG_SQL}",
        (song_id,),
    )
    row = cur.fetchone()
    if not row:
        raise HTTPException(status_code=404, detail="Song not found")
    return row[0]


def _is_admin(cur, request: Request) -> bool:
    uid = get_current_user_id(request)
    if uid is None:
        return False
    cur.execute("SELECT is_admin FROM users WHERE id = %s", (uid,))
    row = cur.fetchone()
    return bool(row and row[0])


@router.get("/meta", response_model=MetaResponse)
def get_meta():
    return kr_meta.response(_load_meta)


def _load_meta():
    with get_conn() as conn, conn.cursor() as cur:
        return catalog_meta(cur, xyx=False)


@router.get("/songs/recent")
def get_recent_songs():
    with get_conn() as conn, conn.cursor() as cur:
        cur.execute(
            "SELECT id, name, artist, image FROM ("
            " SELECT DISTINCT ON (name, artist) id, name, artist, image, game_release_date"
            f" FROM songs WHERE {ACTIVE_SONG_SQL} AND game_release_date <= CURRENT_DATE"
            " ORDER BY name, artist, game_release_date DESC, level DESC NULLS LAST, id"
            ") AS recent ORDER BY game_release_date DESC, name, artist, id LIMIT 3"
        )
        return [dict(id=r[0], name=r[1], artist=r[2], image=r[3]) for r in cur.fetchall()]


@router.get("/songs", response_model=list[SongListItem])
def get_songs(request: Request, include_removed: bool = False):
    """전체 곡 목록 — 클라이언트 사이드 필터링용."""
    return kr_lists[int(include_removed)].response(
        request, get_conn, lambda cur, artists, timing: _load_songs(cur, artists, timing, include_removed),
    )


def _load_songs(cur, artists, timing, include_removed=False, *, removed=False):
    where = ("s.is_removed IS TRUE" if removed else
             "(s.is_removed IS NOT TRUE OR (%s AND s.game_release_date IS NOT NULL))")
    visible = "" if removed else "AND x.is_removed IS NOT TRUE "
    scope = "AND song_id IN (SELECT id FROM songs WHERE is_removed IS TRUE) " if removed else ""
    cur.execute(
        "SELECT s.id, s.name, s.artist, s.level::float, s.bpm::float, s.real_bpm::float, "
        "COALESCE(s.real_combo, s.combo) AS combo, "
        "(s.real_combo IS NOT NULL AND s.real_combo > s.combo) AS combo_warning, "
        "COALESCE(s.real_time, s.time) AS time, "
        "(s.change_bpm <> ''), s.youtube_url, s.stat, s.file_order, s.image, "
        "COALESCE(xyx_match.xyx_name, '') AS xyx_name, "
        "COALESCE(song_aliases.aliases, ARRAY[]::text[]) AS aliases, "
        "COALESCE(artist_aliases.aliases, ARRAY[]::text[]) AS artist_aliases, "
        "smgm.group_id AS same_music_group_id, "
        "COALESCE(s.is_removed, FALSE) AS is_removed, "
        "rating.average, rating.votes, fav.favorites "
        "FROM songs s "
        "LEFT JOIN ("
        "  SELECT song_id, array_agg(DISTINCT alias) AS aliases "
        f"  FROM song_aliases WHERE NULLIF(TRIM(alias), '') IS NOT NULL {scope}GROUP BY song_id"
        ") song_aliases ON song_aliases.song_id = s.id "
        "LEFT JOIN ("
        "  SELECT artist, array_agg(DISTINCT alias) AS aliases "
        "  FROM artist_aliases WHERE server = 'kr' AND NULLIF(TRIM(alias), '') IS NOT NULL "
        "  GROUP BY artist"
        ") artist_aliases ON artist_aliases.artist = s.artist "
        "LEFT JOIN ("
        "  SELECT l.kr_song_id, MIN(x.name) AS xyx_name "
        "  FROM song_server_links l JOIN xyx_songs x ON x.id = l.xyx_song_id "
        f"  WHERE l.confidence = 100 {visible}GROUP BY l.kr_song_id"
        ") xyx_match ON xyx_match.kr_song_id = s.id "
        "LEFT JOIN same_music_group_members smgm "
        "  ON smgm.server = 'kr' AND smgm.song_id = s.id "
        f"{rating_joins(removed=removed)}"
        f"WHERE {where} "
        "ORDER BY s.stat DESC NULLS LAST, s.file_order DESC NULLS LAST",
        None if removed else (include_removed,),
    )
    return catalog_rows(cur, artists, timing, removed=removed)


@router.get("/songs/removed", response_model=list[SongListItem])
def get_removed_songs(request: Request):
    """관리자 전용 미출시곡 목록 — is_removed=true 곡만 반환."""
    require_admin(request)
    return kr_lists[0].response(
        request, get_conn, lambda *args: _load_songs(*args, removed=True), private=True,
    )


@router.get("/songs/{song_id}", response_model=SongDetail)
def get_song(request: Request, song_id: int):
    counterpart = None
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "SELECT id, name, artist, level, bpm, real_bpm, "
                "COALESCE(real_combo, combo) AS combo, "
                "(real_combo IS NOT NULL AND real_combo > combo) AS combo_warning, "
                "COALESCE(real_time, time) AS time, "
                "change_bpm, youtube_url, stat, image, COALESCE(is_removed, FALSE), game_index, "
                "game_release_date, game_delete_date "
                "FROM songs WHERE id = %s",
                (song_id,)
            )
            row = cur.fetchone()
            if not row:
                raise HTTPException(status_code=404, detail="곡을 찾을 수 없습니다")
            if row[13] and row[15] is None and row[16] is None:
                require_admin(request)
            viewer_is_admin = _is_admin(cur, request)

            # name+artist 기준으로 동일 곡 전체 집계
            cur.execute(
                "SELECT COUNT(*) FROM play_logs pl "
                "JOIN songs s ON s.id = pl.song_id "
                f"WHERE s.name = %s AND s.artist = %s AND {ACTIVE_SONG_ALIAS_SQL}",
                (row[1], row[2])
            )
            play_count = cur.fetchone()[0]

            cur.execute(
                "SELECT COUNT(*) FROM play_logs pl "
                "JOIN songs s ON s.id = pl.song_id "
                "WHERE s.name = %s AND s.artist = %s "
                f"AND {ACTIVE_SONG_ALIAS_SQL} "
                "AND pl.played_at >= NOW() - INTERVAL '7 days'",
                (row[1], row[2])
            )
            play_count_week = cur.fetchone()[0]

            cur.execute(
                """
                SELECT x.id, x.name, COALESCE(x.artist, ''), COALESCE(x.is_removed, FALSE)
                FROM song_server_links l
                JOIN xyx_songs x ON x.id = l.xyx_song_id
                WHERE l.kr_song_id = %s
                  AND l.confidence = 100
                  AND (COALESCE(x.is_removed, FALSE) IS FALSE OR %s)
                ORDER BY
                  COALESCE(x.is_removed, FALSE) ASC,
                  CASE WHEN ABS(COALESCE(x.level, 0)::float - COALESCE(%s, 0)::float) < 0.0001 THEN 0 ELSE 1 END,
                  CASE WHEN x.game_index = %s THEN 0 ELSE 1 END,
                  CASE WHEN l.match_source = 'user_confirmed' THEN 0 ELSE 1 END,
                  l.updated_at DESC,
                  x.id
                LIMIT 1
                """,
                (song_id, viewer_is_admin, row[3], row[14]),
            )
            counterpart_row = cur.fetchone()
            if counterpart_row:
                counterpart = SongServerCounterpart(
                    server="xyx",
                    id=int(counterpart_row[0]),
                    name=counterpart_row[1] or "",
                    artist=counterpart_row[2] or "",
                    is_removed=bool(counterpart_row[3]),
                )
            youtube_view_fields = youtube_view_fields_for_url(row[10], load_youtube_view_data(cur))

    sid, name, artist, level, bpm, real_bpm, combo, combo_warning, time_, change_bpm, yt_url, stat, image, _is_removed, _game_index, game_release_date, game_delete_date = row
    xyx_name = counterpart.name if counterpart and counterpart.server == "xyx" else ""
    base_bpm = float(bpm or 0)
    timeline = _parse_bpm_timeline(change_bpm or "")
    if timeline:
        # change_bpm은 변속 구간만 담고 있어 첫 포인트가 time>0일 수 있음.
        # 그래프 시작점 보정을 위해 곡의 기본 BPM을 time=0에 prepend.
        if timeline[0].time > 0:
            timeline = [BpmPoint(time=0.0, bpm=base_bpm)] + timeline
    else:
        timeline = [BpmPoint(time=0.0, bpm=base_bpm)]

    return SongDetail(
        id=sid,
        name=name or "",
        xyx_name=xyx_name or "",
        artist=artist or "",
        level=float(level or 0),
        bpm=float(bpm or 0),
        real_bpm=float(real_bpm) if real_bpm is not None else None,
        combo=int(combo or 0),
        combo_warning=bool(combo_warning),
        time=time_ or "",
        youtube_url=yt_url or "",
        is_new=bool(stat),
        play_count=int(play_count),
        **youtube_view_fields,
        play_count_week=int(play_count_week),
        is_change=bool(change_bpm),
        image=image or None,
        bpm_timeline=timeline,
        counterpart=counterpart,
        game_release_date=game_release_date,
        game_delete_date=game_delete_date,
    )


@router.post("/songs/{song_id}/play", status_code=204)
@limiter.limit("60/minute")
def log_play(request: Request, song_id: int, body: PlayLogCreate):
    uid = get_current_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                "INSERT INTO play_logs (song_id, played_at, session_id) "
                "VALUES (%s, NOW(), %s) "
                "ON CONFLICT (song_id, session_id) DO NOTHING",
                (song_id, body.session_id)
            )
            if uid is not None:
                cur.execute(
                    "INSERT INTO user_plays (user_id, song_id, play_count, last_played_at) "
                    "VALUES (%s, %s, 1, NOW()) "
                    "ON CONFLICT (user_id, song_id) "
                    "DO UPDATE SET play_count = user_plays.play_count + 1, "
                    "              last_played_at = NOW()",
                    (uid, song_id),
                )
        conn.commit()

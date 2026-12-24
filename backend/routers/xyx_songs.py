from fastapi import APIRouter, HTTPException, Request
from pathlib import Path

from auth import get_current_user_id, require_admin, require_user_id
from database import get_conn
from bpm_timeline import parse_bpm_timeline as _parse_bpm_timeline
from catalog_queries import catalog_meta, catalog_rows, rating_joins
from catalog_cache import xyx_list, xyx_meta
from models import BpmPoint, MetaResponse, PlayLogCreate, SongDetail, SongListItem, SongServerCounterpart
from rate_limit import limiter
from youtube_views import load_youtube_view_data, youtube_view_fields_for_url

router = APIRouter(prefix="/api", tags=["xyx-songs"])
PROJECT_ROOT = Path(__file__).resolve().parents[2]

ACTIVE_SQL = "COALESCE(is_removed, FALSE) IS FALSE"
ACTIVE_ALIAS_SQL = "COALESCE(s.is_removed, FALSE) IS FALSE"
REMOVED_ALIAS_SQL = "COALESCE(s.is_removed, FALSE) IS TRUE"


def _song_aliases(korea_name: str | None, aliases: list[str] | tuple[str, ...] | None) -> list[str]:
    result = []
    seen = set()
    for value in (korea_name, *(aliases or [])):
        alias = (value or "").strip()
        if not alias or alias in seen:
            continue
        seen.add(alias)
        result.append(alias)
    return result


def _artist_aliases(artist: str | None, aliases: list[str] | tuple[str, ...] | None) -> list[str]:
    result = []
    seen = {(artist or "").strip()}
    for value in aliases or []:
        alias = (value or "").strip()
        if not alias or alias in seen:
            continue
        seen.add(alias)
        result.append(alias)
    return result


def _static_asset_exists(prefix: str, image: str) -> bool:
    return (PROJECT_ROOT / prefix / Path(*image.split("/"))).exists()


def _xyx_image_path(image: str | None, *, fallback_to_korea: bool = False) -> str | None:
    image = (image or "").strip().replace("\\", "/")
    if not image:
        return None
    if image.startswith("xyx/"):
        return image
    if image.startswith("rnr_image/"):
        if fallback_to_korea and not _static_asset_exists("xyx", image) and _static_asset_exists("", image):
            return image
        return f"xyx/{image}"
    return image


def _is_admin(cur, request: Request) -> bool:
    uid = get_current_user_id(request)
    if uid is None:
        return False
    cur.execute("SELECT is_admin FROM users WHERE id = %s", (uid,))
    row = cur.fetchone()
    return bool(row and row[0])


def _xyx_fields(image, removed, korea_name, aliases, artist, artist_aliases):
    return (
        _xyx_image_path(image, fallback_to_korea=removed),
        _song_aliases(korea_name, aliases),
        _artist_aliases(artist, artist_aliases),
    )


def _fetch_song_items(cur, artists, timing, *, removed=False, admin=False):
    where_sql = "s.is_removed IS TRUE" if removed else "s.is_removed IS NOT TRUE"
    include_removed_korea_names = removed or admin
    scope = "JOIN xyx_songs target ON target.id = l.xyx_song_id AND target.is_removed IS TRUE" if removed else ""
    cur.execute(
        f"""
        WITH visible_korea_songs AS (
            SELECT l.xyx_song_id, ks.id AS kr_song_id, ks.name, ks.artist
            FROM song_server_links l
            JOIN songs ks ON ks.id = l.kr_song_id
            {scope}
            WHERE l.confidence = 100
              AND (ks.is_removed IS NOT TRUE OR %s)
        ),
        visible_korea_names AS (
            SELECT xyx_song_id, CASE WHEN MIN(name) = MAX(name) THEN MIN(name) END AS korea_name
            FROM visible_korea_songs
            GROUP BY xyx_song_id
        ),
        combined_aliases AS (
            SELECT song_id AS xyx_song_id, alias
            FROM xyx_song_aliases
            {"WHERE song_id IN (SELECT id FROM xyx_songs WHERE is_removed IS TRUE)" if removed else ""}
            UNION ALL
            SELECT vks.xyx_song_id, sa.alias
            FROM visible_korea_songs vks
            JOIN song_aliases sa ON sa.song_id = vks.kr_song_id
        ),
        combined_artist_aliases AS (
            SELECT s.id AS xyx_song_id, aa.alias
            FROM xyx_songs s
            JOIN artist_aliases aa
              ON aa.server = 'xyx'
             AND aa.artist = s.artist
            WHERE {where_sql}
            UNION ALL
            SELECT vks.xyx_song_id, vks.artist AS alias
            FROM visible_korea_songs vks
            JOIN xyx_songs original ON original.id = vks.xyx_song_id
            WHERE vks.artist IS DISTINCT FROM original.artist
              AND NULLIF(TRIM(vks.artist), '') IS NOT NULL
            UNION ALL
            SELECT vks.xyx_song_id, aa.alias
            FROM visible_korea_songs vks
            JOIN artist_aliases aa
              ON aa.server = 'kr'
             AND aa.artist = vks.artist
        )
        SELECT s.id, s.name, s.artist, s.level::float, s.bpm::float, s.real_bpm::float, s.combo,
               FALSE AS combo_warning, COALESCE(s.real_time, s.time) AS time,
               (s.change_bpm <> ''), s.youtube_url, s.stat, s.file_order, s.image,
               vkn.korea_name, ca.aliases, caa.aliases, smgm.group_id,
               COALESCE(s.is_removed, FALSE) AS is_removed, rating.average, rating.votes, fav.favorites
        FROM xyx_songs s
        LEFT JOIN visible_korea_names vkn ON vkn.xyx_song_id = s.id
        LEFT JOIN (
            SELECT xyx_song_id, array_agg(DISTINCT alias ORDER BY alias) AS aliases
            FROM combined_aliases WHERE NULLIF(TRIM(alias), '') IS NOT NULL GROUP BY xyx_song_id
        ) ca ON ca.xyx_song_id = s.id
        LEFT JOIN (
            SELECT xyx_song_id, array_agg(DISTINCT alias ORDER BY alias) AS aliases
            FROM combined_artist_aliases WHERE NULLIF(TRIM(alias), '') IS NOT NULL GROUP BY xyx_song_id
        ) caa ON caa.xyx_song_id = s.id
        LEFT JOIN same_music_group_members smgm
          ON smgm.server = 'xyx' AND smgm.song_id = s.id
        """
        f"{rating_joins(xyx=True, removed=removed)}"
        f"WHERE {where_sql} "
        "ORDER BY s.stat DESC NULLS LAST, s.file_order DESC NULLS LAST",
        (include_removed_korea_names,),
    )
    return catalog_rows(cur, artists, timing, xyx_fields=_xyx_fields, removed=removed,
                        removed_image=lambda image: _xyx_image_path(image, fallback_to_korea=True))


@router.get("/xyx/meta", response_model=MetaResponse)
def get_xyx_meta():
    return xyx_meta.response(_load_meta)


def _load_meta():
    with get_conn() as conn, conn.cursor() as cur:
        return catalog_meta(cur, xyx=True)


@router.get("/xyx/songs", response_model=list[SongListItem])
def get_xyx_songs(request: Request):
    if get_current_user_id(request) is not None:
        with get_conn() as conn, conn.cursor() as cur:
            admin = _is_admin(cur, request)
        if admin:
            return xyx_list.response(
                request, get_conn, lambda *args: _fetch_song_items(*args, admin=True), private=True,
            )
    return xyx_list.response(request, get_conn, _fetch_song_items)


@router.get("/xyx/songs/removed", response_model=list[SongListItem])
def get_removed_xyx_songs(request: Request):
    require_admin(request)
    return xyx_list.response(
        request, get_conn, lambda *args: _fetch_song_items(*args, removed=True), private=True,
    )


@router.get("/xyx/songs/{song_id}", response_model=SongDetail)
def get_xyx_song(request: Request, song_id: int):
    counterpart = None
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "SELECT id, name, artist, level, bpm, real_bpm, combo, "
                "COALESCE(real_time, time) AS time, "
                "change_bpm, youtube_url, stat, image, COALESCE(is_removed, FALSE), game_index, "
                "COALESCE(korea_name, '') AS korea_name "
                "FROM xyx_songs WHERE id = %s",
                (song_id,),
            )
            row = cur.fetchone()
            if not row:
                raise HTTPException(status_code=404, detail="Song not found")
            if row[12]:
                require_admin(request)
            viewer_is_admin = _is_admin(cur, request)

            cur.execute(
                "SELECT COUNT(*) FROM xyx_play_logs pl "
                "JOIN xyx_songs s ON s.id = pl.song_id "
                f"WHERE s.name = %s AND s.artist = %s AND {ACTIVE_ALIAS_SQL}",
                (row[1], row[2]),
            )
            play_count = cur.fetchone()[0]

            cur.execute(
                "SELECT COUNT(*) FROM xyx_play_logs pl "
                "JOIN xyx_songs s ON s.id = pl.song_id "
                "WHERE s.name = %s AND s.artist = %s "
                f"AND {ACTIVE_ALIAS_SQL} "
                "AND pl.played_at >= NOW() - INTERVAL '7 days'",
                (row[1], row[2]),
            )
            play_count_week = cur.fetchone()[0]

            cur.execute(
                """
                SELECT s.id, s.name, COALESCE(s.artist, ''), COALESCE(s.is_removed, FALSE)
                FROM song_server_links l
                JOIN songs s ON s.id = l.kr_song_id
                WHERE l.xyx_song_id = %s
                  AND l.confidence = 100
                  AND (COALESCE(s.is_removed, FALSE) IS FALSE OR %s)
                ORDER BY
                  COALESCE(s.is_removed, FALSE) ASC,
                  CASE WHEN ABS(COALESCE(s.level, 0)::float - COALESCE(%s, 0)::float) < 0.0001 THEN 0 ELSE 1 END,
                  CASE WHEN s.game_index = %s THEN 0 ELSE 1 END,
                  CASE WHEN l.match_source = 'user_confirmed' THEN 0 ELSE 1 END,
                  l.updated_at DESC,
                  s.id
                LIMIT 1
                """,
                (song_id, viewer_is_admin, row[3], row[13]),
            )
            counterpart_row = cur.fetchone()
            if counterpart_row:
                counterpart = SongServerCounterpart(
                    server="kr",
                    id=int(counterpart_row[0]),
                    name=counterpart_row[1] or "",
                    artist=counterpart_row[2] or "",
                    is_removed=bool(counterpart_row[3]),
                )
            youtube_view_fields = youtube_view_fields_for_url(row[9], load_youtube_view_data(cur))

    sid, name, artist, level, bpm, real_bpm, combo, time_, change_bpm, yt_url, stat, image, is_removed, game_index, korea_name = row
    base_bpm = float(bpm or 0)
    timeline = _parse_bpm_timeline(change_bpm or "")
    if timeline:
        if timeline[0].time > 0:
            timeline = [BpmPoint(time=0.0, bpm=base_bpm)] + timeline
    else:
        timeline = [BpmPoint(time=0.0, bpm=base_bpm)]

    return SongDetail(
        id=sid,
        name=name or "",
        korea_name=korea_name or "",
        artist=artist or "",
        level=float(level or 0),
        bpm=float(bpm or 0),
        real_bpm=float(real_bpm) if real_bpm is not None else None,
        combo=int(combo or 0),
        time=time_ or "",
        youtube_url=yt_url or "",
        is_new=bool(stat),
        play_count=int(play_count),
        **youtube_view_fields,
        play_count_week=int(play_count_week),
        is_change=bool(change_bpm),
        image=_xyx_image_path(image, fallback_to_korea=is_removed),
        bpm_timeline=timeline,
        counterpart=counterpart,
    )


@router.post("/xyx/songs/{song_id}/play", status_code=204)
@limiter.limit("60/minute")
def log_xyx_play(request: Request, song_id: int, body: PlayLogCreate):
    uid = get_current_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute("SELECT 1 FROM xyx_songs WHERE id = %s", (song_id,))
            if not cur.fetchone():
                raise HTTPException(status_code=404, detail="Song not found")

            cur.execute(
                "INSERT INTO xyx_play_logs (song_id, played_at, session_id) "
                "VALUES (%s, NOW(), %s) "
                "ON CONFLICT (song_id, session_id) DO NOTHING",
                (song_id, body.session_id),
            )
            if uid is not None:
                cur.execute(
                    "INSERT INTO xyx_user_plays (user_id, song_id, play_count, last_played_at) "
                    "VALUES (%s, %s, 1, NOW()) "
                    "ON CONFLICT (user_id, song_id) "
                    "DO UPDATE SET play_count = xyx_user_plays.play_count + 1, "
                    "              last_played_at = NOW()",
                    (uid, song_id),
                )
        conn.commit()


@router.get("/users/me/xyx-flags")
def get_my_xyx_flags(request: Request):
    try:
        uid = require_user_id(request)
    except HTTPException:
        return {"favorites": [], "played": [], "played_all": []}

    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute("SELECT song_id FROM xyx_user_favorites WHERE user_id = %s", (uid,))
            favorites = [r[0] for r in cur.fetchall()]

            cur.execute("SELECT song_id FROM xyx_user_plays WHERE user_id = %s", (uid,))
            played = [r[0] for r in cur.fetchall()]

            cur.execute(
                """
                SELECT DISTINCT s2.id
                FROM xyx_user_plays up
                JOIN xyx_songs s1 ON s1.id = up.song_id
                JOIN xyx_songs s2 ON s2.name = s1.name AND s2.artist = s1.artist
                WHERE up.user_id = %s
                """,
                (uid,),
            )
            played_all = [r[0] for r in cur.fetchall()]
    return {"favorites": favorites, "played": played, "played_all": played_all}


@router.post("/users/me/xyx-favorites/{song_id}", status_code=201)
def add_xyx_favorite(request: Request, song_id: int):
    uid = require_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute("SELECT 1 FROM xyx_songs WHERE id = %s", (song_id,))
            if not cur.fetchone():
                raise HTTPException(status_code=404, detail="Song not found")
            cur.execute(
                "INSERT INTO xyx_user_favorites (user_id, song_id) VALUES (%s, %s) "
                "ON CONFLICT DO NOTHING",
                (uid, song_id),
            )
        conn.commit()
    return {"ok": True}


@router.delete("/users/me/xyx-favorites/{song_id}")
def remove_xyx_favorite(request: Request, song_id: int):
    uid = require_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "DELETE FROM xyx_user_favorites WHERE user_id = %s AND song_id = %s",
                (uid, song_id),
            )
        conn.commit()
    return {"ok": True}

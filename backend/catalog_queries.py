from collections import namedtuple

from ai_artists import is_ai_artist
from models import MetaResponse, SongListItem
from native_core import core
from youtube_views import (_YOUTUBE_VIEW_ONLY_CHANNEL_IDS, extract_youtube_video_id, load_youtube_view_data,
                           video_rows, youtube_view_data_for_url)

CatalogRow = namedtuple("CatalogRow", SongListItem.model_fields)


def catalog_meta(cur, *, xyx=False):
    songs, plays = ("xyx_songs", "xyx_play_logs") if xyx else ("songs", "play_logs")
    cur.execute(f"""
        SELECT COUNT(*), COUNT(*) FILTER (WHERE stat IS TRUE),
               COUNT(*) FILTER (WHERE change_bpm <> ''),
               COALESCE(FLOOR(MIN(bpm))::int, 0), COALESCE(CEIL(MAX(bpm))::int, 300),
               COALESCE(MIN(level)::float, 0.5), COALESCE(MAX(level)::float, 12.0)
        FROM {songs} WHERE is_removed IS NOT TRUE
    """)
    total, new, changed, bpm_min, bpm_max, level_min, level_max = cur.fetchone()
    cur.execute(f"""
        SELECT COUNT(*) FROM (
            SELECT DISTINCT s.name, s.artist FROM {songs} s
            WHERE s.is_removed IS NOT TRUE
              AND EXISTS (SELECT 1 FROM {plays} pl WHERE pl.song_id = s.id)
        ) played
    """)
    played = cur.fetchone()[0]
    cur.execute(f"""
        SELECT artist FROM {songs}
        WHERE artist <> '' AND is_removed IS NOT TRUE
        GROUP BY artist ORDER BY COUNT(*) DESC LIMIT 20
    """)
    return MetaResponse(
        total_count=total, new_count=new, change_count=changed, played_count=played,
        bpm_min=bpm_min, bpm_max=bpm_max, level_min=level_min, level_max=level_max,
        top_artists=[row[0] for row in cur.fetchall()],
    )


def rating_joins(*, xyx=False, removed=False):
    prefix = "xyx_" if xyx else ""
    scope = f"WHERE song_id IN (SELECT id FROM {prefix}songs WHERE is_removed IS TRUE)" if removed else ""
    return f"""
        LEFT JOIN (
            SELECT song_id, AVG(level)::float AS average, COUNT(*) AS votes
            FROM {prefix}perceived_difficulty {scope} GROUP BY song_id
        ) rating ON rating.song_id = s.id
        LEFT JOIN (
            SELECT song_id, COUNT(*) AS favorites
            FROM {prefix}user_favorites {scope} GROUP BY song_id
        ) fav ON fav.song_id = s.id
    """


def catalog_rows(cur, artists, timing, *, xyx_fields=None, removed=False, removed_image=None):
    timing.mark("list")
    rows = cur.fetchall()
    timing.mark("fetch")
    plays = "xyx_play_logs" if xyx_fields else "play_logs"
    if removed:
        cur.execute(f"SELECT song_id, COUNT(*) FROM {plays} WHERE song_id = ANY(%s) GROUP BY song_id",
                    ([r[0] for r in rows],))
    else:
        cur.execute(f"SELECT song_id, COUNT(*) FROM {plays} GROUP BY song_id")
    by_id = dict(cur.fetchall())
    timing.mark("plays")
    if core is not None:
        videos = video_rows(cur)
        timing.mark("videos")
        catalog = core.catalog_rows(rows, by_id, videos, set(_YOUTUBE_VIEW_ONLY_CHANNEL_IDS),
                                    artists, xyx_fields is not None, is_ai_artist, extract_youtube_video_id,
                                    removed, removed_image)
        timing.mark("rust")
        return catalog
    videos = load_youtube_view_data(cur)
    timing.mark("videos")

    totals = {}
    for row in rows:
        sid, name, artist = row[:3]
        if sid in by_id and bool(row[18]) == removed:
            key = (name, artist)
            totals[key] = totals.get(key, 0) + by_id[sid]

    items = []
    url_views = {}
    ai_flags = {}
    for (sid, name, artist, level, bpm, real_bpm, combo, warning, duration, change, url, stat, order,
         image, counterpart, aliases, artist_aliases, group, is_removed, avg, votes, favorites) in rows:
        if url not in url_views:
            url_views[url] = youtube_view_data_for_url(url, videos)
        views = url_views[url]
        if artist not in ai_flags:
            ai_flags[artist] = is_ai_artist(artist, artists)
        if xyx_fields:
            image, aliases, artist_aliases = xyx_fields(image, removed, counterpart, aliases, artist, artist_aliases)
        items.append(CatalogRow(
            id=sid, name=name or "", korea_name=(counterpart or "") if xyx_fields else "",
            xyx_name="" if xyx_fields else (counterpart or ""), artist=artist or "",
            is_ai=ai_flags[artist], level=float(level or 0), bpm=float(bpm or 0),
            real_bpm=float(real_bpm) if real_bpm is not None else None, combo=int(combo or 0),
            combo_warning=bool(warning), time=duration or "", youtube_url=url or "",
            is_new=bool(stat), file_order=int(order or 0), play_count=totals.get((name, artist), 0),
            youtube_view_count=views.count, youtube_view_count_only=views.youtube_only,
            favorite_count=favorites or 0, is_change=bool(change), image=image or None,
            user_level_avg=round(avg, 2) if avg is not None else None, user_level_votes=votes or 0,
            aliases=aliases or [], artist_aliases=artist_aliases or [],
            same_music_group_id=int(group) if group is not None else None, is_removed=bool(is_removed),
        ))
    timing.mark("rows")
    return items

from models import MetaResponse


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


def play_counts(cur, *, xyx=False, removed=False):
    songs, plays = ("xyx_songs", "xyx_play_logs") if xyx else ("songs", "play_logs")
    cur.execute(f"""
        SELECT s.name, s.artist, SUM(p.plays)::bigint
        FROM (SELECT song_id, COUNT(*) AS plays FROM {plays} GROUP BY song_id) p
        JOIN {songs} s ON s.id = p.song_id
        WHERE s.is_removed IS {"TRUE" if removed else "NOT TRUE"}
        GROUP BY s.name, s.artist
    """)
    return {(name, artist): count for name, artist, count in cur.fetchall()}

WITH category_song_ids AS (
SELECT song_id, added_at
FROM xyx_category_songs
WHERE category_id = $1
        ),
        category_song_keys AS (
SELECT DISTINCT s.name, s.artist
FROM category_song_ids c
JOIN xyx_songs s ON s.id = c.song_id
        ),
        play_counts AS (
SELECT s.name, s.artist, COUNT(*)::int AS play_count
FROM xyx_play_logs pl
JOIN xyx_songs s ON s.id = pl.song_id
JOIN category_song_keys k ON k.name = s.name AND k.artist = s.artist
GROUP BY s.name, s.artist
        ),
        perceived AS (
SELECT xpd.song_id, AVG(xpd.level)::float AS avg_level, COUNT(*)::int AS vote_count
FROM xyx_perceived_difficulty xpd
JOIN category_song_ids c ON c.song_id = xpd.song_id
GROUP BY xpd.song_id
        ),
        visible_korea_songs AS (
SELECT l.xyx_song_id, ks.id AS kr_song_id, ks.name
FROM song_server_links l
JOIN songs ks ON ks.id = l.kr_song_id
WHERE l.confidence = 100 AND EXISTS (SELECT 1 FROM category_song_ids cs WHERE cs.song_id=l.xyx_song_id)
  AND (COALESCE(ks.is_removed, FALSE) IS FALSE OR $2)
        ),
        visible_korea_names AS (
SELECT xyx_song_id, MIN(name) AS korea_name
FROM visible_korea_songs
GROUP BY xyx_song_id
HAVING COUNT(DISTINCT name) = 1
        ),
        combined_aliases AS (
SELECT song_id AS xyx_song_id, alias
FROM xyx_song_aliases WHERE song_id IN (SELECT song_id FROM category_song_ids)
UNION ALL
SELECT vks.xyx_song_id, sa.alias
FROM visible_korea_songs vks
JOIN song_aliases sa ON sa.song_id = vks.kr_song_id
        )
        SELECT s.id, s.name, vkn.korea_name, s.artist, s.level, s.bpm, s.combo,
   COALESCE(s.real_time, s.time) AS time,
   s.change_bpm, s.youtube_url, s.stat, s.file_order, s.image,
   COALESCE(pc.play_count, 0) AS play_count,
   p.avg_level, COALESCE(p.vote_count, 0) AS vote_count,
   COALESCE(array_agg(DISTINCT ca.alias) FILTER (WHERE ca.alias IS NOT NULL), ARRAY[]::text[]) AS aliases,
   c.added_at
        FROM category_song_ids c
        JOIN xyx_songs s ON s.id = c.song_id
        LEFT JOIN visible_korea_names vkn ON vkn.xyx_song_id = s.id
        LEFT JOIN play_counts pc ON pc.name = s.name AND pc.artist = s.artist
        LEFT JOIN perceived p ON p.song_id = s.id
        LEFT JOIN combined_aliases ca ON ca.xyx_song_id = s.id
        GROUP BY s.id, s.name, vkn.korea_name, s.artist, s.level, s.bpm, s.combo,
     s.time, s.real_time, s.change_bpm, s.youtube_url, s.stat,
     s.file_order, s.image, pc.play_count, p.avg_level, p.vote_count, c.added_at
        ORDER BY c.added_at DESC, s.file_order DESC NULLS LAST

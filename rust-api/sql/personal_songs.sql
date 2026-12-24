WITH category_song_ids AS (
SELECT song_id, added_at
FROM personal_category_songs
WHERE category_id = $1
        ),
        category_song_keys AS (
SELECT DISTINCT s.name, s.artist
FROM category_song_ids c
JOIN songs s ON s.id = c.song_id
        ),
        play_counts AS (
SELECT s.name, s.artist, COUNT(*)::int AS play_count
FROM play_logs pl
JOIN songs s ON s.id = pl.song_id
JOIN category_song_keys k ON k.name = s.name AND k.artist = s.artist
GROUP BY s.name, s.artist
        ),
        perceived AS (
SELECT song_id, AVG(level)::float AS avg_level, COUNT(*)::int AS votes
FROM perceived_difficulty
WHERE song_id IN (SELECT song_id FROM category_song_ids)
GROUP BY song_id
        )
        SELECT s.id, s.name, s.artist, s.level, s.bpm,
   COALESCE(s.real_combo, s.combo) AS combo,
   (s.real_combo IS NOT NULL AND s.real_combo > s.combo) AS combo_warning,
   COALESCE(s.real_time, s.time) AS time,
   s.change_bpm, s.youtube_url, s.stat, s.file_order, s.image,
   COALESCE(pc.play_count, 0) AS play_count,
   p.avg_level, COALESCE(p.votes, 0) AS votes,
   COALESCE(array_agg(DISTINCT sa.alias) FILTER (
       WHERE NULLIF(TRIM(sa.alias), '') IS NOT NULL
   ), ARRAY[]::text[]) AS aliases,
   COALESCE(array_agg(DISTINCT aa.alias) FILTER (
       WHERE NULLIF(TRIM(aa.alias), '') IS NOT NULL
   ), ARRAY[]::text[]) AS artist_aliases,
   c.added_at
        FROM category_song_ids c
        JOIN songs s ON s.id = c.song_id
        LEFT JOIN play_counts pc ON pc.name = s.name AND pc.artist = s.artist
        LEFT JOIN perceived p ON p.song_id = s.id
        LEFT JOIN song_aliases sa ON sa.song_id = s.id
        LEFT JOIN artist_aliases aa ON aa.server = 'kr' AND aa.artist = s.artist
        WHERE COALESCE(s.is_removed, FALSE) IS FALSE
        GROUP BY s.id, s.name, s.artist, s.level, s.bpm, s.combo, s.real_combo, s.time, s.real_time,
     s.change_bpm, s.youtube_url, s.stat, s.file_order, s.image,
     pc.play_count, p.avg_level, p.votes, c.added_at
        ORDER BY c.added_at DESC, s.file_order DESC NULLS LAST

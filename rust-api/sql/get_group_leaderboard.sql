WITH user_best AS (
        SELECT DISTINCT ON (r.user_id, r.song_id)
               r.user_id, r.song_id, r.judgment_percent, r.created_at
        FROM records r
        JOIN group_members gm ON gm.user_id = r.user_id AND gm.group_id = $1
        WHERE r.judgment_percent IS NOT NULL
          AND r.user_id IS NOT NULL AND NOT r.is_manual AND r.screenshot_path IS NOT NULL
          AND r.visibility IN ('public', 'group')
        ORDER BY r.user_id, r.song_id,
                 r.judgment_percent DESC NULLS LAST, r.created_at ASC
    ),
    agg AS (
        SELECT user_id,
               COUNT(*)::int AS num_songs,
               AVG(judgment_percent)::float AS avg_jp,
               SUM(CASE WHEN judgment_percent >= 99   THEN 1 ELSE 0 END)::int AS top99,
               SUM(CASE WHEN judgment_percent >= 98.9 THEN 1 ELSE 0 END)::int AS top989,
               SUM(CASE WHEN judgment_percent >= 98.8 THEN 1 ELSE 0 END)::int AS top988,
               SUM(CASE WHEN judgment_percent >= 98.7 THEN 1 ELSE 0 END)::int AS top987,
               SUM(CASE WHEN judgment_percent >= 98.5 THEN 1 ELSE 0 END)::int AS top985,
               SUM(CASE WHEN judgment_percent >= 98   THEN 1 ELSE 0 END)::int AS top98,
               MAX(created_at) AS last_at
        FROM user_best
        GROUP BY user_id
    )
    SELECT gm.user_id, COALESCE(u.nickname, '') AS nickname,
           gm.bio, gm.role, gm.joined_at,
           COALESCE(a.num_songs, 0) AS num_songs,
           a.avg_jp,
           COALESCE(a.top99, 0) AS top99,
           COALESCE(a.top989, 0) AS top989,
           COALESCE(a.top988, 0) AS top988,
           COALESCE(a.top987, 0) AS top987,
           COALESCE(a.top985, 0) AS top985,
           COALESCE(a.top98, 0) AS top98,
           a.last_at
    FROM group_members gm
    LEFT JOIN users u ON u.id = gm.user_id
    LEFT JOIN agg a ON a.user_id = gm.user_id
    WHERE gm.group_id = $1
    ORDER BY gm.joined_at ASC, gm.id ASC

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
    ranked AS (
        SELECT user_id, song_id, judgment_percent,
               ROW_NUMBER() OVER (
                   PARTITION BY song_id
                   ORDER BY judgment_percent DESC NULLS LAST, created_at ASC
               ) AS rn
        FROM user_best
    )
    SELECT r.user_id, COALESCE(u.nickname, '') AS nickname,
           COUNT(*)::int AS num_firsts,
           SUM(CASE WHEN r.judgment_percent >= 99 THEN 1 ELSE 0 END)::int AS num_firsts_99
    FROM ranked r
    LEFT JOIN users u ON u.id = r.user_id
    WHERE r.rn = 1
    GROUP BY r.user_id, u.nickname
    ORDER BY num_firsts DESC, u.nickname ASC

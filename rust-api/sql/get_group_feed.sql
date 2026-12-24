(
        SELECT 'join' AS kind,
               gm.joined_at AS at,
               gm.user_id,
               COALESCE(u.nickname, '') AS nickname,
               gm.role,
               NULL::int AS song_id,
               NULL::text AS song_name,
               NULL::float AS judgment_percent,
               NULL::int AS record_id,
               NULL::text AS screenshot_path,
               NULL::text AS youtube_url,
               NULL::boolean AS owner_show,
               NULL::text AS visibility,
               NULL::boolean AS shares_group
        FROM group_members gm
        JOIN groups g ON g.id = gm.group_id
        LEFT JOIN users u ON u.id = gm.user_id
        WHERE gm.group_id = $1
          AND gm.joined_at <> g.created_at
    )
    UNION ALL
    (
        SELECT 'score' AS kind,
               r.created_at AS at,
               r.user_id,
               COALESCE(u.nickname, r.nickname) AS nickname,
               NULL::text AS role,
               r.song_id,
               s.name AS song_name,
               r.judgment_percent,
               r.id AS record_id,
               r.screenshot_path,
               r.youtube_url,
               COALESCE(u.show_screenshot, FALSE) AS owner_show,
               r.visibility,
               EXISTS (
                   SELECT 1 FROM group_members me
                   JOIN group_members them ON them.group_id = me.group_id
                   WHERE me.user_id = $2 AND them.user_id = r.user_id
               ) AS shares_group
        FROM records r
        JOIN group_members gm ON gm.user_id = r.user_id AND gm.group_id = $1
        LEFT JOIN users u ON u.id = r.user_id
        LEFT JOIN songs s ON s.id = r.song_id
        WHERE r.judgment_percent IS NOT NULL
          AND r.user_id IS NOT NULL AND NOT r.is_manual AND r.screenshot_path IS NOT NULL
          AND (
            r.visibility IN ('public', 'group')
          )
    )
    ORDER BY at DESC NULLS LAST
    LIMIT $3

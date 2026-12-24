SELECT id, nickname, score, judgment_percent, combo, youtube_url,
           youtube_title, memo, visibility, created_at, user_id,
           screenshot_path, owner_show_screenshot, memo_public, is_manual, speed, is_play_video
    FROM (
        SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
               r.score, r.judgment_percent, r.combo, r.youtube_url,
               r.youtube_title, r.memo, r.visibility, r.created_at,
               r.user_id, r.anon_id,
               r.screenshot_path,
               COALESCE(u.show_screenshot, FALSE) AS owner_show_screenshot,
               r.memo_public,
               r.is_manual,
               r.speed,
               r.is_play_video,
               ROW_NUMBER() OVER (
                   PARTITION BY COALESCE(r.user_id::text, 'anon:' || r.anon_id)
                   ORDER BY r.judgment_percent DESC NULLS LAST, r.created_at ASC
               ) AS rn
        FROM records r
        LEFT JOIN users u ON u.id = r.user_id
        WHERE r.song_id = $1
          AND r.judgment_percent IS NOT NULL
          AND r.visibility = 'public'
          AND NOT r.is_manual AND r.user_id IS NOT NULL AND r.screenshot_path IS NOT NULL
    ) t
    WHERE rn = 1
    ORDER BY judgment_percent DESC NULLS LAST, created_at ASC
    LIMIT $2

SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
           r.score, r.judgment_percent, r.combo, r.youtube_url,
           r.youtube_title, r.memo, r.visibility, r.created_at, r.user_id,
           r.screenshot_path, COALESCE(u.show_screenshot, FALSE) AS owner_show_screenshot, r.memo_public,
           r.is_manual, r.speed
    FROM records r
    LEFT JOIN users u ON u.id = r.user_id
    WHERE r.song_id = $1 AND r.user_id = $2
    ORDER BY r.created_at DESC

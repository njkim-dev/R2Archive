SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
           r.score, r.judgment_percent, r.combo, r.youtube_url,
           r.youtube_title, r.memo,
           CASE WHEN r.is_play_video THEN 'public' ELSE r.visibility END AS visibility,
           r.created_at, r.user_id,
           r.screenshot_path, COALESCE(u.show_screenshot, FALSE) AS owner_show_screenshot,
           (r.memo_public OR r.is_play_video) AS memo_public,
           r.is_manual, r.speed, r.is_play_video
    FROM records r
    LEFT JOIN users u ON u.id = r.user_id
    WHERE r.song_id = $1
      AND (
        r.is_play_video = TRUE
        OR (
          r.judgment_percent IS NULL
          AND (
            r.visibility = 'public'
            OR r.user_id = $2
            OR (
              r.visibility = 'group'
              AND $2 IS NOT NULL
              AND r.user_id IS NOT NULL
              AND EXISTS (
                SELECT 1 FROM group_members me
                JOIN group_members them ON them.group_id = me.group_id
                WHERE me.user_id = $2 AND them.user_id = r.user_id
              )
            )
          )
        )
      )
    ORDER BY r.score DESC NULLS LAST, r.created_at ASC

SELECT source, id, nickname, youtube_url, youtube_title, description, created_at
    FROM (
        SELECT
            'achievement'::text AS source,
            id,
            nickname,
            youtube_url,
            NULL::text AS youtube_title,
            description,
            created_at
        FROM achievements
        WHERE song_id = $1

        UNION ALL

        SELECT
            'record'::text AS source,
            r.id,
            COALESCE(u.nickname, r.nickname) AS nickname,
            r.youtube_url,
            r.youtube_title,
            r.memo AS description,
            r.created_at
        FROM records r
        LEFT JOIN users u ON u.id::text = r.user_id::text
        WHERE r.song_id = $1
          AND r.is_play_video IS TRUE
          AND r.youtube_url IS NOT NULL
    ) v
    ORDER BY created_at DESC NULLS LAST, id DESC

SELECT gm.id, gm.user_id, COALESCE(u.nickname, '') AS nickname,
           gm.bio, gm.role, gm.joined_at,
           COALESCE(u.searchable, 'public') AS searchable
    FROM group_members gm
    LEFT JOIN users u ON u.id = gm.user_id
    WHERE gm.group_id = $1
    ORDER BY CASE gm.role
                WHEN 'owner' THEN 0
                WHEN 'manager' THEN 1
                ELSE 2 END,
             gm.joined_at ASC, gm.id ASC

SELECT ga.id, ga.user_id, COALESCE(u.nickname, '') AS nickname,
               ga.bio, ga.created_at
        FROM group_applications ga
        LEFT JOIN users u ON u.id = ga.user_id
        WHERE ga.group_id = $1 AND ga.status = 'pending'
        ORDER BY ga.created_at ASC

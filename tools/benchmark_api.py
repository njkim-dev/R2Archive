"""Compare two revisions against the same isolated, temporary PostgreSQL dataset on CI."""
from contextlib import nullcontext
import hashlib
import json
import os
from pathlib import Path
from statistics import median
import sys
from time import perf_counter, process_time
from unittest.mock import patch

import psycopg2
from fastapi import FastAPI
from fastapi.testclient import TestClient

sys.path.insert(0, str(Path(sys.argv[1]).resolve() / 'backend'))
from routers import rankings, songs, xyx_songs


def populate(cur):
    cur.execute("""
        CREATE TEMP TABLE ai_artists AS SELECT 'Artist 4'::text artist_name;
        CREATE TEMP TABLE songs AS
        SELECT i id, 'Song ' || (i / 3) AS name, 'Artist ' || (i / 3 % 91) artist,
               3 + i % 9 AS level, 131.5 AS bpm, NULL::numeric real_bpm,
               123 AS combo, NULL::int real_combo, '2:00'::text AS time, NULL::text real_time,
               CASE WHEN i % 5 = 0 THEN '90:150' ELSE '' END change_bpm,
               ''::text youtube_url, i % 40 = 0 stat, i file_order, NULL::text image,
               CASE WHEN i % 23 = 0 THEN true WHEN i % 3 = 0 THEN NULL ELSE false END is_removed,
               CASE WHEN i % 46 <> 0 THEN CURRENT_DATE END game_release_date
        FROM generate_series(1,2400) i;
        CREATE UNIQUE INDEX ON songs(id);
        CREATE TEMP TABLE xyx_songs AS SELECT * FROM songs;
        UPDATE xyx_songs SET is_removed = false WHERE id = 23;
        CREATE UNIQUE INDEX ON xyx_songs(id);
        CREATE TEMP TABLE play_logs AS SELECT 1 + i % 2400 song_id FROM generate_series(1,96000) i;
        CREATE INDEX ON play_logs(song_id);
        CREATE TEMP TABLE xyx_play_logs AS SELECT * FROM play_logs;
        CREATE TEMP TABLE song_aliases AS SELECT id song_id, 'alias' || id AS alias FROM songs;
        CREATE INDEX ON song_aliases(song_id);
        CREATE TEMP TABLE xyx_song_aliases AS SELECT * FROM song_aliases;
        CREATE TEMP TABLE artist_aliases AS SELECT DISTINCT 'kr'::text server, artist, 'aka' || artist AS alias FROM songs;
        CREATE INDEX ON artist_aliases(server, artist);
        CREATE TEMP TABLE song_server_links AS SELECT id kr_song_id, id xyx_song_id, 100 confidence FROM songs;
        CREATE INDEX ON song_server_links(kr_song_id);
        CREATE TEMP TABLE same_music_group_members AS SELECT 'kr'::text server, 1 song_id, 99 group_id;
        CREATE TEMP TABLE user_favorites AS SELECT id song_id FROM songs;
        CREATE TEMP TABLE xyx_user_favorites AS SELECT * FROM user_favorites;
        CREATE TEMP TABLE perceived_difficulty AS SELECT id song_id, level FROM songs;
        CREATE TEMP TABLE xyx_perceived_difficulty AS SELECT * FROM perceived_difficulty;
        CREATE TEMP TABLE youtube_channel_videos (video_id text, youtube_view_count bigint, channel_id text, view_count_updated_at timestamp);
        CREATE TEMP TABLE users AS SELECT i AS id, 'User' || i nickname, i = 1 is_admin FROM generate_series(1,300) i;
        CREATE UNIQUE INDEX ON users(id);
        CREATE TEMP TABLE group_members AS SELECT 7 group_id, id user_id FROM users WHERE id <= 75;
        INSERT INTO group_members SELECT 8, id FROM users WHERE id % 3 = 1;
        CREATE TEMP TABLE records AS
        SELECT i AS id, 1 + (i-1) % 800 AS song_id, (i / 800 % 60) + 1 AS user_id,
               NULL::text anon_id, 'Tester'::text nickname, i AS score, 900 AS combo,
               80 + (i % 1800) / 100.0 judgment_percent,
               (ARRAY['normal','fast','ultra'])[1+i%3] AS speed,
               CASE WHEN i%17 = 0 THEN 'private' WHEN i%7 = 0 THEN 'group' ELSE 'public' END visibility,
               i%11 = 0 is_manual, CASE WHEN i%13 <> 0 THEN 'shot' END screenshot_path,
               timestamp '2025-01-01' + i * interval '1 second' created_at
        FROM generate_series(1,96000) i;
        UPDATE records SET user_id = NULL WHERE id % 71 = 0;
        UPDATE records SET judgment_percent = NULL WHERE id % 97 = 0;
        ANALYZE songs;
        ANALYZE xyx_songs;
        ANALYZE records;
        ANALYZE play_logs;
        ANALYZE xyx_play_logs;
        ANALYZE users;
        ANALYZE group_members;
    """)


def rss():
    return int(Path('/proc/self/statm').read_text().split()[1]) * os.sysconf('SC_PAGE_SIZE') / 2**20


def profile(client, path, viewer, iterations=20):
    times, cpu, memory = [], [], []
    with patch.object(rankings, 'get_current_user_id', return_value=viewer), \
            patch.object(xyx_songs, 'get_current_user_id', return_value=viewer):
        for _ in range(iterations + 1):
            start, proc = perf_counter(), process_time()
            response = client.get('/api/' + path)
            cpu.append((process_time() - proc) * 1000)
            times.append((perf_counter() - start) * 1000)
            memory.append(rss())
            response.raise_for_status()
            if len(times) == 1:
                data = response.json()
                assert data
        assert response.json() == data
    key = path + (' viewer=' + str(viewer) if viewer else '')
    if path.startswith('rankings/'):
        if viewer is None or 'group_id=999' in path:
            assert all(row['group_top'] is None for row in data)
        else:
            assert any(row['group_top'] is not None for row in data)
        assert all(row['top']['visibility'] == 'public' for row in data)
    if path == 'xyx/songs':
        assert bool(next(s for s in data if s['id'] == 23)['korea_name']) == (viewer == 1)
    if path == 'songs':
        assert not any(s['is_removed'] for s in data)
    if path.startswith('songs?'):
        assert any(s['is_removed'] for s in data) and not any(s['id'] == 46 for s in data)
    print(f'{key:<48} first={times[0]:7.2f} p50={median(times[1:]):7.2f} '
          f'p95={sorted(times[1:])[int(.95*iterations)-1]:7.2f} CPU={median(cpu[1:]):6.2f} ms '
          f'RSS={max(memory):.1f} MiB', flush=True)
    return key, hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def main():
    if os.environ.get('GITHUB_ACTIONS') != 'true':
        raise RuntimeError('Requires the isolated GitHub Actions PostgreSQL service')
    app = FastAPI()
    with psycopg2.connect(host='127.0.0.1', dbname='perf', user='postgres', password='ci-only') as conn:
        with conn.cursor() as cur:
            populate(cur)
        for module in (songs, rankings, xyx_songs):
            module.get_conn = lambda: nullcontext(conn)
            app.include_router(module.router)
        results = {}
        with TestClient(app, headers={'X-R2Archive-Test': '1'}) as client:
            for path in ('songs', 'meta', 'xyx/songs', 'xyx/meta', 'rankings/songs'):
                results.update([profile(client, path, None)])
            for path, viewer in [('songs?include_removed=true', None), ('xyx/songs', 1), ('xyx/songs', 2),
                                 ('rankings/songs?speed=normal', 1), ('rankings/songs?speed=fast&group_id=7', 1),
                                 ('rankings/songs?speed=ultra&group_id=999', 1)]:
                results.update([profile(client, path, viewer, 5)])
        Path(sys.argv[2]).write_text(json.dumps(results, indent=2) + '\n')


if __name__ == '__main__':
    main()

"""Measure requests after explicitly expiring every catalog entry on a CI-only database."""
from collections import Counter
from contextlib import nullcontext
import hashlib
import json
import os
from pathlib import Path
from statistics import median
import sys
from time import perf_counter, process_time
from unittest.mock import patch
from zlib import compress

import psycopg2
from fastapi import FastAPI
from fastapi.testclient import TestClient
from pydantic import TypeAdapter

from benchmark_api import populate, songs, xyx_songs
from catalog_cache import kr_lists, xyx_list
from models import SongListItem

elapsed = Counter()
plans = set()
compact = 'application/json; format=columns'


def print_plan(node, depth=0):
    print('PLAN', '  '*depth + node['Node Type'], node.get('Relation Name', ''),
          'rows', node['Plan Rows'], 'actual', node['Actual Rows'],
          'loops', node['Actual Loops'], 'ms', node['Actual Total Time'])
    for child in node.get('Plans', []):
        print_plan(child, depth + 1)


class TimedCursor(psycopg2.extensions.cursor):
    def execute(self, query, vars=None):
        key = next((label for label in ('SELECT s.id, s.name', 'FROM pmang_songs p', 'play_logs', 'perceived_difficulty', 'user_favorites',
                                       'youtube_channel_videos', 'ai_artists')
                    if label in query), 'other')
        self.stage = 'list' if key.startswith('SELECT') or key == 'FROM pmang_songs p' else key.split('_')[0]
        if self.stage == 'list' and (query, vars) not in plans:
            plans.add((query, vars))
            super().execute('EXPLAIN (ANALYZE, FORMAT JSON) ' + query, vars)
            report = self.fetchone()[0][0]
            print('PLAN', sys.argv[1], 'xyx' if 'visible_korea_songs' in query else 'kr',
                  vars, report['Execution Time'], report.get('JIT', {}).get('Timing', {}))
            print_plan(report['Plan'])
        start = perf_counter()
        super().execute(query, vars)
        elapsed[self.stage] += (perf_counter() - start) * 1000

    def fetchall(self):
        start = perf_counter()
        rows = super().fetchall()
        elapsed[self.stage + '_decode'] += (perf_counter() - start) * 1000
        return rows


def populate_videos(cur):
    for table in ('songs', 'xyx_songs'):
        cur.execute(f"""
            UPDATE {table} SET youtube_url = CASE
              WHEN id % 13 = 0 THEN NULL
              WHEN id % 9 = 0 THEN 'https://youtu.be/' || lpad((id/3)::text, 11, '0') || '?t=30'
              ELSE 'https://www.youtube.com/watch?v=' || lpad((id/3)::text, 11, '0') END,
              image = 'rnr_image/album/' || (id/3)::text || '.jpg',
              real_combo = CASE WHEN id % 7 = 0 THEN 200 END,
              real_bpm = CASE WHEN id % 8 = 0 THEN 153.25 END;
            ANALYZE {table}
        """)
    cur.execute("""
        INSERT INTO youtube_channel_videos
        SELECT lpad(i::text, 11, '0'), i*100, 'test', now() FROM generate_series(0,1200) i;
        INSERT INTO song_aliases SELECT id, ' alias extra ' || id FROM songs WHERE id % 2 = 1;
        INSERT INTO artist_aliases SELECT 'xyx', artist, alias || ' 2' FROM artist_aliases;
        INSERT INTO song_server_links VALUES (12, 1, 100), (14, 3, 99);
        INSERT INTO xyx_song_aliases VALUES (1, '  '), (2, 'alias2');
        ANALYZE artist_aliases;
        ANALYZE song_server_links;
        ANALYZE song_aliases;
        ANALYZE xyx_song_aliases;
    """)


def profile(client, path, viewer, accept, samples):
    stats = []
    with patch.object(xyx_songs, 'get_current_user_id', return_value=viewer):
        for _ in range(samples + 1):
            for cache in (*kr_lists, xyx_list):
                cache.invalidate()
            elapsed.clear()
            start, proc = perf_counter(), process_time()
            response = client.get('/api/' + path, headers={'Accept': accept})
            total = (perf_counter() - start) * 1000
            cpu = (process_time() - proc) * 1000
            response.raise_for_status()
            assert elapsed['list'] > 0
            db = sum(elapsed.values())
            stats.append(dict(total=total, cpu=cpu, db=db, app=total-db, **elapsed))
    data = response.json()
    if accept == compact:
        assert response.headers['content-type'].startswith(compact)
        columns = data['columns']
        data = [dict(zip(columns, row, strict=True)) for row in zip(*columns.values(), strict=True)]
    assert isinstance(data, list) and data
    schema = SongListItem
    if path == 'pmang-songs':
        from routers.pmang_songs import PmangSongListItem
        schema = PmangSongListItem
    assert all(set(item) == set(schema.model_fields) for item in data)
    TypeAdapter(list[schema]).validate_python(data, strict=True)
    summary = {k: median(row[k] for row in stats[1:]) for k in stats[0]}
    summary['p95'] = sorted(row['total'] for row in stats[1:])[(95 * samples - 1) // 100]
    label = 'compact' if accept == compact else 'json'
    print(f'COLD {sys.argv[1]} {path} {viewer} {label} n={samples} rows={len(data)} '
          f'bytes={len(response.content)} compressed={len(compress(response.content, 5))}',
          ' '.join(f'{k}={v:.2f}' for k, v in summary.items() if v >= .1),
          response.headers.get('server-timing', ''), flush=True)
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def populate_pmang(cur):
    cur.execute("""
        CREATE TEMP TABLE pmang_songs AS
        SELECT id, CASE WHEN id / 3 IN (SELECT id / 3 FROM songs WHERE is_removed AND game_release_date IS NULL)
                            THEN 'unmatched'
                        WHEN id % 3 = 0 THEN ' ALIAS ' || id
                        WHEN id % 13 = 0 THEN 'unknown' ELSE name END AS name,
               artist, level, bpm, real_bpm AS bpm_max, NULL::text AS bpm_display, combo,
               image, file_order AS game_index,
               CASE WHEN id % 4 = 0 THEN ' direct ' ELSE '' END AS youtube_url
        FROM songs;
        CREATE TEMP TABLE pmang_favorites AS SELECT * FROM user_favorites;
        ANALYZE pmang_songs;
        ANALYZE pmang_favorites;
    """)


def main():
    if os.environ.get('GITHUB_ACTIONS') != 'true':
        raise RuntimeError('Requires the isolated GitHub Actions PostgreSQL service')
    app = FastAPI()
    with psycopg2.connect(host='127.0.0.1', dbname='perf', user='postgres', password='ci-only',
                          cursor_factory=TimedCursor) as conn:
        with conn.cursor() as cur:
            populate(cur)
            populate_videos(cur)
        for module in (songs, xyx_songs):
            module.get_conn = lambda: nullcontext(conn)
            app.include_router(module.router)
        results = {}
        with TestClient(app, headers={'X-R2Archive-Test': '1'}) as client:
            for path, viewer in [('songs', None), ('xyx/songs', None), ('songs?include_removed=true', None),
                                 ('xyx/songs', 1), ('xyx/songs', 2)]:
                key = f'{path} {viewer}'
                samples = 20 if viewer in (None, 1) and '?' not in path else 3
                results[key] = profile(client, path, viewer, 'application/json', samples)
                if hasattr(xyx_list, 'compact'):
                    assert results[key] == profile(client, path, viewer, compact, samples)
            if '--extra' in sys.argv:
                from routers import pmang_songs
                with conn.cursor() as cur:
                    populate_pmang(cur)
                pmang_songs.get_conn = lambda: nullcontext(conn)
                app.include_router(pmang_songs.router)
                results['pmang'] = profile(client, 'pmang-songs', None, 'application/json', 20)
                if '--private-columns' in sys.argv:
                    with conn.cursor() as cur:
                        cur.execute("UPDATE pmang_songs SET name = 'ALIAS46' WHERE id = 46")
                    private = next(s for s in client.get('/api/pmang-songs').json() if s['id'] == 46)
                    assert private['matched_song_id'] is None and private['aliases'] == []
                    assert private['youtube_url'] is None
                for module, route in [(songs, 'songs/removed'), (xyx_songs, 'xyx/songs/removed')]:
                    assert client.get('/api/' + route).status_code in (401, 403)
                    with patch.object(module, 'require_admin', return_value=1):
                        results[route] = profile(client, route, 1, 'application/json', 20)
                        if '--private-columns' in sys.argv:
                            assert profile(client, route, 1, compact, 5) == results[route]
                    assert client.get('/api/' + route).status_code in (401, 403)
        Path(sys.argv[2]).write_text(json.dumps(results, indent=2) + '\n')


if __name__ == '__main__':
    main()

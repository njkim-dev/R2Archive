from concurrent.futures import ThreadPoolExecutor
import json
from threading import Event
import unittest
from unittest.mock import MagicMock, Mock, patch

from fastapi import FastAPI
from fastapi.testclient import TestClient

from api_performance import ApiPerformance
from catalog_cache import CatalogCache, SongCatalog, kr_lists, kr_meta, xyx_list
from catalog_queries import CatalogRow
from models import SongListItem


class CacheTests(unittest.TestCase):
    def test_single_refresh_and_expiry(self):
        cache = CatalogCache(list[int], ttl=3)
        build = Mock(return_value=[1, 2])
        with patch("catalog_cache.monotonic", return_value=2) as now:
            with ThreadPoolExecutor(max_workers=8) as pool:
                responses = list(pool.map(lambda _: cache.response(build), range(16)))
            self.assertTrue(all(response.body == b"[1,2]" for response in responses))
            build.assert_called_once()
            now.return_value = 5
            cache.response(build)
            self.assertEqual(build.call_count, 2)
            cache.invalidate()
            cache.response(build)
            self.assertEqual(build.call_count, 3)

    def test_failed_refresh_and_inflight_invalidation(self):
        cache = CatalogCache(int)
        begin, finish = Event(), Event()

        def slow():
            begin.set()
            finish.wait(3)
            return 1

        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(cache.response, slow)
            self.assertTrue(begin.wait(3))
            cache.invalidate()
            finish.set()
            pending.result()
        with self.assertRaises(ValueError):
            cache.response(lambda: "invalid")
        self.assertEqual(cache.response(lambda: 3).body, b"3")

    def test_catalog_shares_refresh_but_isolates_private_data_and_formats(self):
        cache = SongCatalog()
        connection = MagicMock()
        plain = Mock(headers={})
        columns = Mock(headers={"accept": cache.compact})

        def make_rows(name):
            item = SongListItem(id=1, name=name, artist="A", level=5, bpm=140.5, combo=20, time="2:00",
                                youtube_url="", is_new=False, file_order=3, play_count=7, is_change=False)
            return [CatalogRow(**item.model_dump())]

        build = Mock(side_effect=lambda *_: make_rows("public"))
        for first, second in [(columns, plain), (plain, columns)]:
            cache.invalidate()
            build.reset_mock()
            original = cache.response(first, connection, build)
            self.assertIn("cache;desc=miss", original.headers["server-timing"])
            self.assertEqual(original.headers["vary"], "Accept")
            private = cache.response(second, connection, lambda *_: make_rows("admin"), private=True)
            self.assertIn(b"admin", private.body)
            other = cache.response(second, connection, build)
            self.assertIn("cache;desc=hit", other.headers["server-timing"])
            self.assertNotIn(b"admin", other.body)
            self.assertEqual(cache.response(first, connection, build).body, original.body)
            classic = json.loads(cache.response(plain, connection, build).body)
            table = json.loads(cache.response(columns, connection, build).body)["columns"]
            self.assertEqual(classic, [{key: values[0] for key, values in table.items()}])
            build.assert_called_once()
        with patch("catalog_cache.load_ai_artists", return_value={"changed"}):
            self.assertIn("cache;desc=miss", cache.response(plain, connection, build).headers["server-timing"])

    @patch("catalog_cache.load_ai_artists", return_value=set())
    def test_new_database_snapshot_invalidates_both_cached_encodings(self, _artists):
        cache = SongCatalog()
        connection = MagicMock()
        cur = connection.return_value.__enter__.return_value.cursor.return_value.__enter__.return_value
        cur.fetchone.side_effect = [("7:7:",), ("7:7:",), ("8:8:",), ("8:8:",)]
        build = Mock(return_value=[])
        for accept, status in [("", "miss"), (cache.compact, "hit"), (cache.compact, "miss"), ("", "hit")]:
            response = cache.response(Mock(headers={"accept": accept}), connection, build)
            self.assertIn(f"cache;desc={status}", response.headers["server-timing"])
        self.assertEqual(build.call_count, 2)

    def test_mirrored_vote_refreshes_both_catalogs_only_on_success(self):
        app = FastAPI()
        app.add_middleware(ApiPerformance)

        def vote(song_id: int):
            return {}

        for prefix in ("", "/xyx"):
            app.add_api_route("/api" + prefix + "/songs/{song_id}/perceived", vote,
                              methods=["POST", "PUT", "DELETE"])
        with TestClient(app) as client:
            for prefix in ("", "/xyx"):
                for method in ("POST", "PUT", "DELETE"):
                    with self.subTest(prefix=prefix, method=method):
                        caches = (*kr_lists, xyx_list)
                        generations = [cache._generation for cache in caches]
                        path = "/api" + prefix + "/songs/{}/perceived"
                        self.assertEqual(client.request(method, path.format("bad")).status_code, 422)
                        self.assertEqual([c._generation for c in caches], generations)
                        self.assertEqual(client.request(method, path.format(42)).status_code, 200)
                        self.assertEqual([c._generation for c in caches], [n + 1 for n in generations])

    def test_route_template_only_and_invalidation_after_success(self):
        app = FastAPI()
        app.add_middleware(ApiPerformance)

        @app.post("/api/songs/{song_id}/play")
        def write(song_id: int):
            return {}

        with TestClient(app) as client, patch.object(kr_lists[0], "invalidate") as first, \
                patch.object(kr_lists[1], "invalidate") as second, patch.object(kr_meta, "invalidate") as meta, \
                patch.object(xyx_list, "invalidate") as other, self.assertLogs("api.performance", "INFO") as logs:
            self.assertEqual(client.post("/api/songs/wrong/play").status_code, 422)
            first.assert_not_called()
            self.assertEqual(client.post("/api/songs/17777777/play?q=secret", headers={
                "X-Forwarded-For": "203.0.113.1", "Authorization": "secret",
            }).status_code, 200)
            first.assert_called_once()
            second.assert_called_once()
            meta.assert_called_once()
            other.assert_not_called()
        output = "\n".join(logs.output)
        for expected in ("/api/songs/{song_id}/play", "process_cpu_ms=", "rss_kib=", "wall_ms=", "overlap=0"):
            self.assertIn(expected, output)
        for forbidden in ("17777777", "wrong", "203.0.113.1", "secret"):
            self.assertNotIn(forbidden, output)


class CatalogResponseTests(unittest.TestCase):
    def test_pmang_priority_aliases_and_decimal_bpm(self):
        from decimal import Decimal
        from routers import pmang_songs

        app = FastAPI()
        app.include_router(pmang_songs.router)
        sources = [
            (1, 'First', 'Artist', 'first-url', ['Exact', '별 칭', '共 同']),
            (2, 'exact', 'Artist', 'exact-url', ['공통']),
            (3, 'second', 'Artist', 'second-url', ['별칭']),
            (4, 'Exact', 'Artist', 'later-url', None),
        ]
        rows = [(i, name, ' Ar\tTIST', 4, Decimal('153.875'), None, '', 0, None, 50+i, url, 3)
                for i, (name, url) in enumerate([(' exa\u3000ct', ''), ('별칭', '  '), ('共 同', ' direct '),
                                                  ('unmatched', None)], 1)]
        with patch.object(pmang_songs, 'get_conn') as db:
            cursor = db.return_value.__enter__.return_value.cursor.return_value.__enter__.return_value
            cursor.fetchall.side_effect = [rows, sources, [], []]
            with TestClient(app) as client:
                result = client.get('/api/pmang-songs').json()
                self.assertEqual(client.get('/api/pmang-songs').json(), [])
        self.assertEqual([s['matched_song_id'] for s in result], [2, 1, 1, None])
        self.assertEqual([s['youtube_url'] for s in result], ['exact-url', 'first-url', 'direct', None])
        self.assertEqual(result[0]['aliases'], ['공통'])
        self.assertEqual(result[-1]['aliases'], [])
        self.assertEqual(result[1]['bpm'], 153.875)
        self.assertIsNone(result[1]['bpm_max'])
        self.assertTrue(all(set(s) == set(pmang_songs.PmangSongListItem.model_fields) for s in result))

    def test_private_image_and_alias_policy_across_formats(self):
        from routers import xyx_songs

        app = FastAPI()
        app.include_router(xyx_songs.router)
        source = (7, '테스트', 'A', 6.5, 130.25, None, 20, False, '2:00', True, '',
                  False, 7, ' rnr_image\\a.png ', ' 한국 ', ['한국', '  ', ' alias ', 'alias'],
                  ['A', '다른 이름', ' 다른 이름 '], None, True, 2.675, 1, 2)
        with patch.object(xyx_songs, 'get_conn') as db, patch.object(xyx_songs, 'require_admin'), \
                patch.object(xyx_songs, '_static_asset_exists', side_effect=lambda prefix, _: prefix == ''):
            cur = db.return_value.__enter__.return_value.cursor.return_value.__enter__.return_value
            cur.fetchall.side_effect = [[('Ａ',)], [source], [(7, 17)], []] * 2
            with TestClient(app) as client:
                url = '/api/xyx/songs/removed'
                plain = client.get(url)
                compact = client.get(url, headers={'accept': SongCatalog.compact})
        self.assertIn('cache;desc=private', plain.headers['server-timing'])
        row, = plain.json()
        self.assertEqual({k: v[0] for k, v in compact.json()['columns'].items()}, row)
        self.assertEqual(row['image'], 'rnr_image/a.png')
        self.assertEqual(row['aliases'], ['한국', 'alias'])
        self.assertEqual(row['artist_aliases'], ['다른 이름'])
        self.assertTrue(row['is_ai'] and row['is_removed'])
        self.assertEqual(row['play_count'], 17)
        self.assertEqual(row['user_level_avg'], 2.67)

from concurrent.futures import ThreadPoolExecutor
from threading import Event
import unittest
from unittest.mock import Mock, patch

from fastapi import FastAPI
from fastapi.testclient import TestClient

from api_performance import ApiPerformance
from catalog_cache import CatalogCache, kr_lists, kr_meta, xyx_list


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

import os
import unittest
from unittest.mock import patch
os.environ.setdefault('SESSION_SECRET','synthetic-regression-test-secret-0001')

from fastapi import FastAPI
from fastapi.testclient import TestClient
from routers import analytics, songs, xyx_songs
from rate_limit import limiter


class AnalyticsExclusionTests(unittest.TestCase):
    def test_legacy_clients_cannot_record_visitor_activity(self):
        app = FastAPI()
        app.state.limiter = limiter
        for module in (analytics, songs, xyx_songs):
            app.include_router(module.router)
        with patch.object(limiter, "enabled", False), TestClient(app) as client, \
             patch.object(songs,'get_conn') as kr, patch.object(xyx_songs,'get_conn') as cn:
            for identity in ("", "r2b_session=synthetic; r2a_vid=test"):
                for user_agent in ("Chrome", "Playwright"):
                    for route in ("analytics/pageview","analytics/catalog-view"):
                        res = client.post("/api/"+route, headers={"Cookie":identity,"User-Agent":user_agent},
                                          json={"session_id":"session-canary","path":"/private","song_id":75})
                        self.assertEqual(res.status_code, 200)
                        self.assertNotIn("set-cookie",res.headers)
                        self.assertNotIn("canary",res.text)
            self.assertFalse(hasattr(analytics,'get_conn'))
            kr.assert_not_called()
            cn.assert_not_called()

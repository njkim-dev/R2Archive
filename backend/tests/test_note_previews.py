import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from fastapi import FastAPI
from fastapi.testclient import TestClient
from routers import note_previews


class TestNotePreview(unittest.TestCase):
    def test_admin_access_and_audio_ranges(self):
        app = FastAPI()
        app.include_router(note_previews.router)
        client = TestClient(app)
        prefix = "/api/admin/note-previews/8072"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "8072"
            source.mkdir()
            (source / "audio.mp3").write_bytes(b"0123456789")
            (source / "timeline.json").write_text('{"notes":[[200,2]]}')
            with patch.object(note_previews, "PREVIEW_DIR", root):
                for path in ("audio", "timeline"):
                    for song_id in (8072, 8734, 38906):
                        self.assertEqual(client.get(f"/api/admin/note-previews/{song_id}/{path}").status_code, 401)
                with patch("auth.get_current_user_id", return_value=1), patch("auth.fetch_user") as user:
                    user.return_value = {"is_admin": False}
                    for path in ("audio", "timeline"):
                        for song_id in (8072, 8734, 38906):
                            self.assertEqual(client.get(f"/api/admin/note-previews/{song_id}/{path}").status_code, 403)
                    user.return_value = {"is_admin": True}
                    self.assertEqual(client.get(prefix + "/timeline").json()["notes"], [[200, 2]])
                    response = client.get(prefix + "/audio", headers={"Range": "bytes=3-6"})
                    self.assertEqual((response.status_code, response.content), (206, b"3456"))
                    self.assertEqual(response.headers["content-range"], "bytes 3-6/10")
                    self.assertIn("no-store", response.headers["cache-control"])
                    self.assertEqual(client.head(prefix + "/audio").headers["content-length"], "10")
                    (source / "audio.mp3").unlink()
                    self.assertEqual(client.get(prefix + "/audio").status_code, 404)
                    feast = root / "38906"
                    feast.mkdir()
                    (feast / "audio.mp3").write_bytes(b"feast")
                    (feast / "timeline.json").write_text('{"notes":[[500,1,1500]]}')
                    feast_url = "/api/admin/note-previews/38906"
                    self.assertEqual(client.get(feast_url + "/timeline").json()["notes"], [[500, 1, 1500]])
                    self.assertEqual(client.get(feast_url + "/audio", headers={"Range": "bytes=1-3"}).content, b"eas")
                    save_me = root / "8734"
                    save_me.mkdir()
                    (save_me / "audio.mp3").write_bytes(b"save me")
                    (save_me / "timeline.json").write_text('{"songId":8734,"notes":[[500,2,900]]}')
                    save_url = "/api/admin/note-previews/8734"
                    self.assertEqual(client.get(save_url + "/timeline").json()["songId"], 8734)
                    self.assertEqual(client.get(save_url + "/audio", headers={"Range": "bytes=0-3"}).content, b"save")
                    for other_difficulty in (5752, 8732):
                        self.assertEqual(client.get(f"/api/admin/note-previews/{other_difficulty}/timeline").status_code, 404)
                    self.assertEqual(client.get("/api/admin/note-previews/1/timeline").status_code, 404)

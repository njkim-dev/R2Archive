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
                    self.assertEqual(client.get(f"{prefix}/{path}").status_code, 401)
                with patch("auth.get_current_user_id", return_value=1), patch("auth.fetch_user") as user:
                    user.return_value = {"is_admin": False}
                    for path in ("audio", "timeline"):
                        self.assertEqual(client.get(f"{prefix}/{path}").status_code, 403)
                    user.return_value = {"is_admin": True}
                    self.assertEqual(client.get(prefix + "/timeline").json()["notes"], [[200, 2]])
                    response = client.get(prefix + "/audio", headers={"Range": "bytes=3-6"})
                    self.assertEqual((response.status_code, response.content), (206, b"3456"))
                    self.assertEqual(response.headers["content-range"], "bytes 3-6/10")
                    self.assertIn("no-store", response.headers["cache-control"])
                    self.assertEqual(client.head(prefix + "/audio").headers["content-length"], "10")
                    (source / "audio.mp3").unlink()
                    self.assertEqual(client.get(prefix + "/audio").status_code, 404)

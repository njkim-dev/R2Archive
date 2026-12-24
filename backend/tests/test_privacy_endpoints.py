import asyncio
import os
import unittest
from unittest.mock import AsyncMock, MagicMock, patch

os.environ.setdefault('SESSION_SECRET', 'synthetic-only-privacy-test-secret')
from routers import records, users, shop_image_search as search
from routers import shop_image_history as actions


class PrivacyEndpoints(unittest.TestCase):
    def test_video_validation_only_sends_video_id(self):
        url = 'https://youtu.be/abcdefgh123?private=marker#fragment'
        result = MagicMock(status_code=200)
        result.json.return_value={'title':'ok'}
        client = MagicMock()
        client.get = AsyncMock(return_value=result)
        with patch.object(records.httpx, 'AsyncClient') as context:
            context.return_value.__aenter__.return_value=client
            self.assertEqual(asyncio.run(records._fetch_youtube_title(url)), 'ok')
            self.assertEqual(asyncio.run(users._verify_youtube_url(url,client)), (True, 'ok'))
            self.assertEqual(client.get.call_count,2)
            for call in client.get.call_args_list:
                self.assertEqual(call.kwargs['params']['url'],'https://www.youtube.com/watch?v=abcdefgh123')
                self.assertNotIn('marker',str(call))

    def test_image_history_keeps_pixels_without_filename_or_metadata(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from io import BytesIO
        from PIL import Image, PngImagePlugin
        from contextlib import contextmanager
        import shop_image_history as history
        import shop_outfit_search as outfit
        import base64
        metadata = PngImagePlugin.PngInfo()
        metadata.add_text("Comment","PRIVATE_METADATA")
        stream=BytesIO()
        Image.new("RGB",(32,64),(28,42,57)).save(stream, format="PNG",pnginfo=metadata)
        cur=MagicMock()
        @contextmanager
        def store(write=False):
            yield cur
        with TemporaryDirectory() as folder, patch.object(history,'DIRECTORY',Path(folder)), patch.object(history,'transaction',store):
            history.create(stream.getvalue(),2,'male','top','r','PRIVATE_NAME.png','cpu')
            self.assertNotIn("PRIVATE_NAME",str(cur.execute.call_args))
            saved=next(Path(folder).iterdir()).read_bytes()
            self.assertNotIn(b"PRIVATE_METADATA",saved)
            with Image.open(BytesIO(saved)) as clean:
                self.assertEqual(clean.getpixel((0,0)),(28,42,57))
            with Image.open(BytesIO(stream.getvalue())) as photo:
                sent=outfit.image_content(photo)['image_url'].split(',')[1]
            self.assertNotIn(b"PRIVATE_METADATA",base64.b64decode(sent))

    def test_no_history_action_recording(self):
        import inspect
        with patch.object(actions.history,'action') as store:
            reply=inspect.unwrap(actions.action)(None,None,actions.Action(action='select',item_ids=['1']),1)
            store.assert_not_called()
            self.assertEqual(reply.status_code,200)


    def test_search_photo_storage_stays_within_database_limit(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from io import BytesIO
        from PIL import Image
        from contextlib import contextmanager
        import shop_image_history as history
        import numpy as np

        rng = np.random.default_rng(32)
        pixels = rng.integers(0, 256, (1650, 1800, 3), dtype=np.uint8)
        exif = Image.Exif()
        exif[274] = 6
        exif[270] = 'PRIVATE_METADATA'
        raw = BytesIO()
        Image.fromarray(pixels).save(raw, 'JPEG', quality=88, exif=exif)
        self.assertLess(len(raw.getvalue()), 8 * 1024**2)

        @contextmanager
        def store(write=False):
            yield MagicMock()
        with TemporaryDirectory() as folder, patch.object(history, 'DIRECTORY', Path(folder)), patch.object(history, 'transaction', store):
            history.create(raw.getvalue(), 2, 'male', 'top', 'r', 'PRIVATE_NAME.jpg', 'cpu')
            photo = next(Path(folder).iterdir())
            self.assertLessEqual(photo.stat().st_size, 8 * 1024**2)
            self.assertNotIn(b'PRIVATE_METADATA', photo.read_bytes())
            with Image.open(photo) as cleaned:
                self.assertEqual(cleaned.size, (1650, 1800))

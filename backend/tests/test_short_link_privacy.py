import inspect
import unittest
from unittest.mock import MagicMock, patch

from routers import shop_sharing


class ShortLinkPrivacy(unittest.TestCase):
    def test_following_an_existing_link_is_read_only(self):
        conn = MagicMock()
        cur = conn.cursor.return_value.__enter__.return_value
        cur.fetchone.return_value = ('/shop?sex=male',)
        with patch.object(shop_sharing, 'get_conn') as pool:
            pool.return_value.__enter__.return_value = conn
            response = inspect.unwrap(shop_sharing.resolve_short)(None, 'a1b2')
        self.assertEqual(response.status_code, 200)
        cur.execute.assert_called_once_with('SELECT target FROM shop_short_links WHERE code = %s', ('a1b2',))
        conn.commit.assert_not_called()

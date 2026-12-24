import unittest
from unittest.mock import MagicMock

from routers.perceived_sync import lock_vote_targets


class LockOrder(unittest.TestCase):
    def test_both_directions_lock_the_same_keys_in_order(self):
        for source, song_id, other in (("kr", 30, 4), ("xyx", 4, 30)):
            cur = MagicMock()
            cur.fetchall.return_value = [(other,)]
            lock_vote_targets(cur, source, song_id)
            calls = cur.execute.call_args_list
            self.assertIn("confidence = 100", calls[0].args[0])
            self.assertEqual([call.args[1] for call in calls[1:]], [(62100, 30), (62101, 4)])

    def test_multiple_links_are_ordered(self):
        cur = MagicMock()
        cur.fetchall.return_value = [(87,), (2,)]
        lock_vote_targets(cur, "xyx", 14)
        self.assertEqual([call.args[1] for call in cur.execute.call_args_list[1:]],
                         [(62100, 2), (62100, 87), (62101, 14)])

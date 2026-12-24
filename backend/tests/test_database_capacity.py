import asyncio
from threading import BoundedSemaphore
from unittest import TestCase
from unittest.mock import Mock, patch

import database


class ConnectionCapacityTests(TestCase):
    def test_return_slot_after_checkout_or_release_failure(self):
        for method in ("getconn", "putconn"):
            pool = Mock()
            getattr(pool, method).side_effect = database.pg_pool.PoolError("synthetic")
            slots = BoundedSemaphore(1)
            with patch.object(database, "_slots", slots), patch.object(database, "_pool", pool):
                with self.assertRaises(database.pg_pool.PoolError):
                    with database.get_conn():
                        pass
                self.assertTrue(slots.acquire(blocking=False))
                slots.release()

    def test_return_connection_and_slot_after_request_error(self):
        pool = Mock()
        slots = BoundedSemaphore(1)
        with patch.object(database, "_slots", slots), patch.object(database, "_pool", pool):
            with self.assertRaises(ValueError):
                with database.get_conn():
                    raise ValueError("synthetic")
            pool.putconn.assert_called_once_with(pool.getconn.return_value)
            self.assertTrue(slots.acquire(blocking=False))
            slots.release()

    def test_event_loop_does_not_wait_on_thread_semaphore(self):
        async def request():
            with database.get_conn():
                self.fail("unexpected connection")

        slots = Mock()
        slots.acquire.return_value = False
        with patch.object(database, "_slots", slots), patch.object(database, "_pool", Mock()):
            with self.assertRaises(database.pg_pool.PoolError):
                asyncio.run(request())
        slots.acquire.assert_called_once_with(blocking=False)

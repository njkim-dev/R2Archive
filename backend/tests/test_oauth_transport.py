from unittest import IsolatedAsyncioTestCase
from unittest.mock import AsyncMock

import httpx

from routers.auth_oauth import _provider_json


class ControlledProvider(IsolatedAsyncioTestCase):
    async def test_provider_failures_are_not_raw_exception_responses(self):
        for error in (httpx.ReadTimeout("trial-marker"), httpx.ConnectError("trial-marker")):
            self.assertIsNone(await _provider_json(AsyncMock(side_effect=error)()))
        for body in (b"bad", b"null", b"[]"):
            self.assertIsNone(await _provider_json(AsyncMock(return_value=httpx.Response(200, content=body))()))
        example = {"id": "trial"}
        self.assertEqual(await _provider_json(AsyncMock(return_value=httpx.Response(200, json=example))()), example)

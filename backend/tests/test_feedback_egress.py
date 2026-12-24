import io
import logging
import os
import socket
import unittest
from contextlib import ExitStack
from datetime import datetime, timezone
from unittest.mock import patch

import httpx
from fastapi import FastAPI
from fastapi.testclient import TestClient
from starlette.background import BackgroundTasks

from routers import feedback, feedback_items
from rate_limit import limiter


class LocalStore:
    def __init__(self):
        self.commits = 0
        self.writes = []
        self.fail = False

    def __enter__(self):
        return self

    def __exit__(self, *_args):
        pass

    def cursor(self):
        return self

    def execute(self, sql, args=()):
        self.sql = sql
        if 'INSERT' in sql:
            if self.fail:
                raise RuntimeError("synthetic DB failure")
            self.writes.append(tuple(args))

    def fetchone(self):
        if 'SELECT name' in self.sql:
            return ('Example', 'Artist', 8.0)
        if 'feedback_items' in self.sql:
            return (101, datetime.now(timezone.utc))
        return (202,)

    def commit(self):
        self.commits += 1


class FeedbackPrivacy(unittest.TestCase):
    def test_both_endpoints_keep_content_inside_the_service(self):
        app = FastAPI()
        app.state.limiter = limiter
        app.include_router(feedback.router)
        app.include_router(feedback_items.router)
        store = LocalStore()
        markers = ['NICK_PRIVATE_42', 'TITLE_PRIVATE_42', 'BODY_PRIVATE_42',
                   'SONG_PRIVATE_42', 'ANON_PRIVATE_42', 'REF_PRIVATE_42']
        calls, jobs, attempted = [], [], []
        original = BackgroundTasks.add_task

        def observe(tasks, func, *args, **kwargs):
            jobs.append(func.__name__)
            return original(tasks, func, *args, **kwargs)

        async def intercept(_, req):
            calls.append([i for i, marker in enumerate(markers) if marker.encode() in req.content])
            return httpx.Response(503, request=req)

        def deny(*_args, **_kwargs):
            attempted.append(True)
            raise AssertionError('external network unavailable')

        logs = io.StringIO()
        handler = logging.StreamHandler(logs)
        root = logging.getLogger()
        root.addHandler(handler)
        self.addCleanup(root.removeHandler, handler)
        with ExitStack() as stack:
            enter = stack.enter_context
            client = enter(TestClient(app, raise_server_exceptions=False))
            enter(patch.dict(os.environ, {'DISCORD_WEB_HOOK': 'https://discord.com/api/webhooks/synthetic/fixture'}))
            enter(patch.object(httpx.AsyncHTTPTransport, 'handle_async_request', intercept))
            enter(patch.object(socket.socket, 'connect', deny))
            enter(patch.object(socket, 'getaddrinfo', deny))
            enter(patch.object(BackgroundTasks, 'add_task', observe))
            enter(patch.object(feedback, 'get_conn', return_value=store))
            enter(patch.object(feedback_items, 'get_conn', return_value=store))
            enter(patch.object(feedback_items, 'require_user_id', return_value=22))
            enter(patch.object(feedback_items, 'fetch_user', return_value={'nickname': markers[0]}))
            enter(patch.object(limiter, 'enabled', False))
            item = dict(tab='bug', type='data', title=markers[1], body=markers[2], song_title=markers[5], song_id=75)
            song = dict(anon_id=markers[4], type='bpm', body=markers[3])
            for _ in range(2):
                a = client.post('/api/feedback', json=item)
                b = client.post('/api/songs/75/feedback', json=song)
                self.assertEqual((a.status_code, b.status_code), (201, 201))
                self.assertEqual(a.json()['author'], markers[0])
                self.assertEqual(a.json()['title'], markers[1])
                self.assertEqual(a.json()['body'], markers[2])
                self.assertEqual(b.json(), {'ok': True})
            self.assertIn(markers[3], store.writes[-1])
            self.assertNotIn(markers[4], store.writes[-1])
            for path, data in [('/api/feedback', item), ('/api/songs/75/feedback', song)]:
                self.assertEqual(client.post(path, json={**data, 'body': '  '}).status_code, 422)
                store.fail = True
                self.assertEqual(client.post(path, json=data).status_code, 500)
            self.assertEqual(store.commits, 4)
            leaked = sum(m in logs.getvalue() for m in markers)
            print(f'feedback synthetic commits={store.commits} scheduled={len(jobs)} transport={len(calls)} '
                  f'network={len(attempted)} log_markers={leaked} payload_indices={calls}')
            self.assertEqual((len(jobs), len(calls), len(attempted), leaked), (0, 0, 0, 0))

from contextlib import nullcontext
from threading import Lock
from time import monotonic, perf_counter

from fastapi import Response
from pydantic import TypeAdapter
from pydantic_core import to_json

from ai_artists import load_ai_artists
from models import MetaResponse, SongListItem


class CatalogCache:
    def __init__(self, model, ttl=8):
        self.adapter = TypeAdapter(model)
        self.ttl = ttl
        self._refresh = Lock()
        self._generation = 0
        self._entry = None

    def invalidate(self):
        self._generation += 1
        self._entry = None

    def response(self, build):
        with self._refresh:
            generation = self._generation
            entry = self._entry
            if entry and entry[0] == generation and entry[1] > monotonic():
                body = entry[2]
            else:
                body = self.adapter.dump_json(self.adapter.validate_python(build()))
                self._entry = (generation, monotonic() + self.ttl, body)
        return Response(body, media_type="application/json", headers={"Cache-Control": "private, no-store"})


class CatalogTiming:
    def __init__(self):
        self.start = self.last = perf_counter()
        self.parts = []

    def mark(self, stage):
        now = perf_counter()
        self.parts.append(f"{stage};dur={(now - self.last) * 1000:.1f}")
        self.last = now

    def header(self, status):
        total = (perf_counter() - self.start) * 1000
        return ", ".join([f"catalog;dur={total:.1f}", f"cache;desc={status}", *self.parts])


class SongCatalog:
    compact = "application/json; format=columns"

    def __init__(self, ttl=8):
        self.ttl = ttl
        self._refresh = Lock()
        self._generation = 0
        self._entry = None

    def invalidate(self):
        self._generation += 1
        self._entry = None

    def response(self, request, connection, build, *, private=False):
        timing = CatalogTiming()
        compact = request.headers.get("accept", "").lower().strip() == self.compact
        with nullcontext() if private else self._refresh:
            timing.mark("wait")
            generation = self._generation
            entry = None if private else self._entry
            with connection() as conn, conn.cursor() as cur:
                artists = load_ai_artists(cur)
                timing.mark("artists")
                hit = entry and entry[0] == generation and entry[1] > monotonic() and entry[2] == artists
                if hit:
                    rows, bodies = entry[3:]
                else:
                    rows = build(cur, artists, timing)
                    bodies = {}
            if compact not in bodies:
                if isinstance(rows, dict):
                    if compact:
                        body = to_json({"columns": rows})
                    else:
                        body = to_json([dict(zip(rows, values, strict=True))
                                        for values in zip(*rows.values(), strict=True)])
                elif compact:
                    columns = dict(zip(SongListItem.model_fields, zip(*rows), strict=True)) if rows else {}
                    body = to_json({"columns": columns})
                else:
                    body = to_json([row._asdict() for row in rows])
                bodies[compact] = body
                timing.mark("encode")
                if len(bodies) == 2:
                    rows.clear()
            if not private and not hit:
                self._entry = (generation, monotonic() + self.ttl, artists, rows, bodies)
        status = "private" if private else "hit" if hit else "miss"
        return Response(bodies[compact], media_type=self.compact if compact else "application/json", headers={
            "Cache-Control": "private, no-store", "Vary": "Accept", "Server-Timing": timing.header(status),
        })


kr_lists = (SongCatalog(), SongCatalog())
xyx_list = SongCatalog()
kr_meta = CatalogCache(MetaResponse)
xyx_meta = CatalogCache(MetaResponse)


def invalidate_catalog(route):
    if route in ("/api/songs/{song_id}/play", "/api/songs/{song_id}/perceived",
                 "/api/users/me/favorites/{song_id}"):
        for cache in kr_lists:
            cache.invalidate()
        if route.endswith("/play"):
            kr_meta.invalidate()
    elif route in ("/api/xyx/songs/{song_id}/play", "/api/xyx/songs/{song_id}/perceived",
                   "/api/users/me/xyx-favorites/{song_id}"):
        xyx_list.invalidate()
        if route.endswith("/play"):
            xyx_meta.invalidate()

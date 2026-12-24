from threading import Lock
from time import monotonic

from fastapi import Response
from pydantic import TypeAdapter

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

    def response(self, build, connection=None):
        with self._refresh:
            generation = self._generation
            artists = None
            if connection is not None:
                with connection() as conn, conn.cursor() as cur:
                    artists = load_ai_artists(cur)
            entry = self._entry
            if entry and entry[0] == generation and entry[1] > monotonic() and entry[2] == artists:
                body = entry[3]
            else:
                items = build(artists) if connection is not None else build()
                body = self.adapter.dump_json(self.adapter.validate_python(items))
                self._entry = (generation, monotonic() + self.ttl, artists, body)
        return Response(body, media_type="application/json", headers={"Cache-Control": "private, no-store"})


kr_lists = (CatalogCache(list[SongListItem]), CatalogCache(list[SongListItem]))
xyx_list = CatalogCache(list[SongListItem])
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

import logging
import os
from time import perf_counter_ns, process_time_ns

from catalog_cache import invalidate_catalog

logger = logging.getLogger("api.performance")
_PAGE_SIZE = os.sysconf("SC_PAGE_SIZE") if hasattr(os, "sysconf") else 0


def rss_kib():
    try:
        with open("/proc/self/statm", encoding="ascii") as stat:
            return int(stat.read().split()[1]) * _PAGE_SIZE // 1024
    except (OSError, ValueError, IndexError):
        return None


class ApiPerformance:
    def __init__(self, app):
        self.app = app
        self.active = 0
        self.started = 0

    async def __call__(self, scope, receive, send):
        if scope["type"] != "http" or not scope["path"].startswith("/api/"):
            return await self.app(scope, receive, send)

        self.active += 1
        self.started += 1
        concurrent = self.active > 1
        serial = self.started
        start = perf_counter_ns()
        cpu = process_time_ns()
        status = 500

        async def observe(message):
            nonlocal status
            if message["type"] == "http.response.start":
                status = message["status"]
                if scope["method"] in ("POST", "PUT", "PATCH", "DELETE") and 200 <= status < 300:
                    invalidate_catalog(getattr(scope.get("route"), "path", ""))
            await send(message)

        try:
            await self.app(scope, receive, observe)
        finally:
            self.active -= 1
            route = getattr(scope.get("route"), "path", None)
            if route and not route.startswith("/api/health/"):
                logger.info(
                    "api_perf method=%s route=%s status=%d wall_ms=%.3f process_cpu_ms=%.3f "
                    "rss_kib=%s overlap=%d",
                    scope["method"] if scope["method"] in ("GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS") else "OTHER",
                    route, status, (perf_counter_ns() - start) / 1e6, (process_time_ns() - cpu) / 1e6,
                    rss_kib(), concurrent or self.started != serial,
                )

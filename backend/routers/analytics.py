from datetime import datetime, timezone

from fastapi import APIRouter, Request, Response

from auth import require_admin
from rate_limit import limiter, user_key

router = APIRouter(prefix="/api", tags=["analytics"])


def _ignored(response: Response):
    response.headers["Cache-Control"] = "no-store"
    return {"ok": True, "ignored": "disabled"}


@router.post("/analytics/pageview")
@limiter.limit("60/minute;300/hour;1000/day", key_func=user_key)
def create_pageview(request: Request, response: Response):
    return _ignored(response)


@router.post("/analytics/catalog-view")
@limiter.limit("60/minute;300/hour;1000/day", key_func=user_key)
def create_catalog_view(request: Request, response: Response):
    return _ignored(response)


@router.get("/admin/analytics/summary")
def analytics_summary(request: Request, response: Response, days: int = 30):
    require_admin(request)
    response.headers["Cache-Control"] = "private, no-store"
    return {
        "disabled": True,
        "days": max(1, min(int(days or 30), 180)),
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "totals": {}, "series": [], "pages": [], "servers": [],
        "devices": [], "domains": [], "main_to_music": {},
        "referrers": [], "recent": [],
    }

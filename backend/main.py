import os
from math import ceil
from time import time
from fastapi import FastAPI, HTTPException
from fastapi.responses import JSONResponse
from psycopg2.pool import PoolError
from fastapi.middleware.cors import CORSMiddleware
from fastapi.staticfiles import StaticFiles
from contextlib import asynccontextmanager
from pathlib import Path
from threading import Thread
import logging
from slowapi.errors import RateLimitExceeded
from slowapi.middleware import SlowAPIMiddleware
from slowapi import _rate_limit_exceeded_handler
from starlette.middleware.trustedhost import TrustedHostMiddleware

from database import check_database, close_pool, init_pool
from api_performance import ApiPerformance
from rate_limit import limiter
from security_middleware import BrowserCSRFMiddleware
from routers import note_previews
from routers import shop
from routers import shop_image_search
from routers import shop_image_history
from routers import shop_sharing
from routers import shop_characters
from routers import shop_couples
from routers import songs, comments, perceived, feedback, records, parse_screenshot, auth_oauth, users, rankings, groups, personal_categories, feedback_items, pmang_songs, pmang_user, youtube_candidates, xyx_songs, xyx_categories, xyx_detail, analytics, practice_sections, release_history

STATIC_DIR = Path(__file__).parent.parent / "rnr_image"
XYX_STATIC_DIR = Path(__file__).parent.parent / "xyx" / "rnr_image"
PMANG_STATIC_DIR = Path(__file__).parent.parent / "pmang_image"

_default_origins = "http://localhost:5173,http://localhost:3000"
CORS_ORIGINS = [o.strip() for o in os.environ.get("CORS_ORIGINS", _default_origins).split(",")]
_default_trusted_hosts = "music.r2archive.com,xyx.r2archive.com,r2archive.com,localhost,127.0.0.1"
TRUSTED_HOSTS = [h.strip() for h in os.environ.get("TRUSTED_HOSTS", _default_trusted_hosts).split(",") if h.strip()]


@asynccontextmanager
async def lifespan(app: FastAPI):
    init_pool()
    def warm_image_search():
        try:
            from shop_outfit_search import configured, outfit_engine
            if configured():
                outfit_engine()
        except Exception:
            logging.getLogger(__name__).exception('Could not warm shop image search')
    Thread(target=warm_image_search, daemon=True).start()
    try:
        yield
    finally:
        close_pool()


app = FastAPI(title="R2Beat Archive API", lifespan=lifespan)


@app.exception_handler(PoolError)
async def pool_unavailable(request, exc):
    return JSONResponse({"detail": "database unavailable"}, status_code=503, headers={"Retry-After": "1"})


@app.get("/api/health/live", include_in_schema=False)
def health_live():
    return {"status": "ok"}


@app.get("/api/health/ready", include_in_schema=False)
def health_ready():
    try:
        if check_database():
            return {"status": "ready"}
    except Exception as exc:
        raise HTTPException(status_code=503, detail="database unavailable") from exc
    raise HTTPException(status_code=503, detail="database unavailable")

app.state.limiter = limiter
@app.exception_handler(RateLimitExceeded)
def too_many_requests(request, exc):
    response = _rate_limit_exceeded_handler(request, exc)
    item, keys = request.state.view_rate_limit
    reset, _ = limiter.limiter.get_window_stats(item, *keys)
    response.headers["Retry-After"] = str(max(1, ceil(reset - time())))
    return response

app.add_middleware(SlowAPIMiddleware)

app.add_middleware(
    CORSMiddleware,
    allow_origins=CORS_ORIGINS,
    allow_credentials=True,
    allow_methods=["GET", "POST", "PUT", "PATCH", "DELETE"],
    allow_headers=["Content-Type"],
)
app.add_middleware(TrustedHostMiddleware, allowed_hosts=TRUSTED_HOSTS)
app.add_middleware(BrowserCSRFMiddleware)
app.add_middleware(ApiPerformance)

app.include_router(songs.router)
app.include_router(note_previews.router)
app.include_router(comments.router)
app.include_router(perceived.router)
app.include_router(feedback.router)
app.include_router(records.router)
app.include_router(parse_screenshot.router)
app.include_router(auth_oauth.router)
app.include_router(shop_sharing.router)
app.include_router(shop_characters.router)
app.include_router(shop_couples.router)
app.include_router(users.router)
app.include_router(rankings.router)
app.include_router(groups.router)
app.include_router(personal_categories.router)
app.include_router(feedback_items.router)
app.include_router(pmang_songs.router)
app.include_router(pmang_user.router)
app.include_router(xyx_songs.router)
app.include_router(xyx_categories.router)
app.include_router(xyx_detail.router)
app.include_router(youtube_candidates.router)
app.include_router(analytics.router)
app.include_router(practice_sections.router)
app.include_router(release_history.router)
app.include_router(shop.router)
app.include_router(shop_image_search.router)
app.include_router(shop_image_history.router)
app.include_router(shop_image_history.admin_router)
app.include_router(shop_image_history.public_router)

if STATIC_DIR.exists():
    app.mount("/static/rnr_image", StaticFiles(directory=str(STATIC_DIR)), name="rnr_image")
if XYX_STATIC_DIR.exists():
    app.mount("/static/xyx/rnr_image", StaticFiles(directory=str(XYX_STATIC_DIR)), name="xyx_rnr_image")
if PMANG_STATIC_DIR.exists():
    app.mount("/static/pmang_image", StaticFiles(directory=str(PMANG_STATIC_DIR)), name="pmang_image")

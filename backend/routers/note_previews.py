import os
from pathlib import Path

from fastapi import APIRouter, Depends, HTTPException
from fastapi.responses import FileResponse

from auth import require_admin


router = APIRouter(prefix="/api/admin/note-previews", dependencies=[Depends(require_admin)])
PREVIEW_DIR = Path(os.environ.get(
    "NOTE_PREVIEW_DIR",
    Path(__file__).resolve().parents[2] / "record_screenshots" / ".note-previews",
))
PRIVATE = {"Cache-Control": "private, no-store", "Vary": "Cookie", "X-Content-Type-Options": "nosniff"}


def preview_file(filename: str, media_type: str) -> FileResponse:
    path = PREVIEW_DIR / "8072" / filename
    if not path.is_file():
        raise HTTPException(404, "미리보기 자료를 찾을 수 없습니다.", headers=PRIVATE)
    return FileResponse(path, media_type=media_type, headers=PRIVATE)


@router.get("/8072/timeline")
def chasing_timeline():
    return preview_file("timeline.json", "application/json")


@router.api_route("/8072/audio", methods=["GET", "HEAD"])
def chasing_audio():
    return preview_file("audio.mp3", "audio/mpeg")

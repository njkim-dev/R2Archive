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
PREVIEW_SONG_IDS = {8072, 8734, 38906}


def preview_file(song_id: int, filename: str, media_type: str) -> FileResponse:
    path = PREVIEW_DIR / str(song_id) / filename
    if song_id not in PREVIEW_SONG_IDS or not path.is_file():
        raise HTTPException(404, "미리보기 자료를 찾을 수 없습니다.", headers=PRIVATE)
    return FileResponse(path, media_type=media_type, headers=PRIVATE)


@router.get("/{song_id}/timeline")
def timeline(song_id: int):
    return preview_file(song_id, "timeline.json", "application/json")


@router.api_route("/{song_id}/audio", methods=["GET", "HEAD"])
def audio(song_id: int):
    return preview_file(song_id, "audio.mp3", "audio/mpeg")

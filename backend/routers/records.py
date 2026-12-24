import os
import re
import uuid
from io import BytesIO
from pathlib import Path
from urllib.parse import urlparse, parse_qs

import httpx
from fastapi import APIRouter, File, HTTPException, Request, UploadFile
from fastapi.responses import FileResponse
from work_capacity import WorkCapacity, run_blocking
from PIL import Image, UnidentifiedImageError
from pydantic import BaseModel, Field
from typing import Optional

from auth import fetch_user, get_current_user_id, require_user_id
from database import get_conn
from models import RecordCreate, RecordResponse
from rate_limit import limiter, ip_song_key
from record_policy import can_view_screenshot
from routers.songs import ensure_active_song, get_active_song_combo

_YT_ID_PATTERN = re.compile(r'^[A-Za-z0-9_-]{11}$')
_ALLOWED_IMG_EXT = {"png", "jpg", "jpeg", "webp"}
_CANONICAL_IMG_EXT = {"PNG": "png", "JPEG": "jpg", "WEBP": "webp"}
_ALLOWED_IMG_FORMATS = {"PNG", "JPEG", "WEBP"}  # Pillow가 보고하는 format 명
_UPLOAD_CAPACITY = WorkCapacity(2)
_MAX_IMG_DIMENSION = 4000  # 메모리 폭탄 방지 — 가로/세로 각각 4000px 한도
_SCREENSHOTS_DIR = Path(__file__).resolve().parent.parent.parent / "record_screenshots"
_SCREENSHOTS_DIR.mkdir(exist_ok=True)

router = APIRouter(prefix="/api", tags=["records"])


def _extract_video_id(url: str) -> str | None:
    try:
        u = urlparse(url)
    except Exception:
        return None
    if u.scheme != 'https':
        return None
    if u.hostname == 'youtu.be':
        vid = u.path.lstrip('/').split('/', 1)[0]
    elif u.hostname in ('www.youtube.com', 'youtube.com', 'm.youtube.com'):
        if u.path != '/watch':
            return None
        vid = parse_qs(u.query).get('v', [''])[0]
    else:
        return None
    return vid if _YT_ID_PATTERN.match(vid) else None


async def _fetch_youtube_title(url: str) -> str | None:
    video_id = _extract_video_id(url)
    if not video_id:
        return None
    try:
        async with httpx.AsyncClient(timeout=3.0) as client:
            r = await client.get(
                "https://www.youtube.com/oembed",
                params={"url": f"https://www.youtube.com/watch?v={video_id}", "format": "json"},
            )
        if r.status_code != 200:
            return None
        title = r.json().get("title")
        if not isinstance(title, str):
            return None
        return title.strip()[:200] or None
    except Exception:
        return None


def _mask_nickname(nickname: str, visibility: str, is_mine: bool) -> str:
    return nickname or ""


def _row_to_response(r: tuple, current_uid: int | None, *, public_video: bool = False) -> RecordResponse:
    # 호출처에 따라 길이가 다름: 뒤쪽 선택 컬럼은 기본값으로 보완한다.
    extended = (*r, None, False, False, False, "ultra")[:16]
    (rid, nickname, score, judgment_percent, combo, youtube_url,
     youtube_title, memo, visibility, created_at, row_user_id,
     screenshot_path, owner_show, memo_public, is_manual, speed) = extended

    is_mine = (current_uid is not None
               and row_user_id is not None
               and int(row_user_id) == int(current_uid))
    # 실제 파일 서빙은 /api/records/{id}/screenshot 에서 권한 검사.
    screenshot_url = (
        f"/api/records/{rid}/screenshot"
        if screenshot_path and (owner_show or is_mine)
        else None
    )
    visible_memo = memo if (memo_public or is_mine) else None
    can_view_video = is_mine or bool(owner_show) or public_video
    return RecordResponse(
        id=rid,
        nickname=_mask_nickname(nickname or "", visibility or "public", is_mine),
        score=score,
        judgment_percent=float(judgment_percent) if judgment_percent is not None else None,
        combo=combo,
        youtube_url=youtube_url if can_view_video else None,
        youtube_title=youtube_title if can_view_video else None,
        memo=visible_memo,
        memo_public=bool(memo_public),
        visibility=visibility or "public",
        is_mine=is_mine,
        is_manual=bool(is_manual),
        speed=speed or "ultra",
        screenshot_url=screenshot_url,
        owner_show_screenshot=bool(owner_show),
        created_at=created_at,
    )


@router.get("/songs/{song_id}/records", response_model=list[RecordResponse])
def get_records(request: Request, song_id: int):
    """곡 상세 '플레이 영상' 탭. 두 종류를 함께 반환:
      - judgment_percent IS NULL 인 기록 (영상/메모 기반, visibility 정책 적용)
      - is_play_video = TRUE 인 기록 (스크린샷 등록 시 옵션 체크 — visibility 무관 노출)
    is_play_video 기록은 visibility/memo_public을 'public'으로 강제 — 사용자가 명시적으로 공개 등록한 것.
    """
    current_uid = get_current_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                """
                SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
                       r.score, r.judgment_percent, r.combo, r.youtube_url,
                       r.youtube_title, r.memo,
                       CASE WHEN r.is_play_video THEN 'public' ELSE r.visibility END AS visibility,
                       r.created_at, r.user_id,
                       r.screenshot_path, COALESCE(u.show_screenshot, FALSE),
                       (r.memo_public OR r.is_play_video) AS memo_public,
                       r.is_manual, r.speed, r.is_play_video
                FROM records r
                LEFT JOIN users u ON u.id = r.user_id
                WHERE r.song_id = %s
                  AND (
                    r.is_play_video = TRUE
                    OR (
                      r.judgment_percent IS NULL
                      AND (
                        r.visibility = 'public'
                        OR r.user_id = %s
                        OR (
                          r.visibility = 'group'
                          AND %s IS NOT NULL
                          AND r.user_id IS NOT NULL
                          AND EXISTS (
                            SELECT 1 FROM group_members me
                            JOIN group_members them ON them.group_id = me.group_id
                            WHERE me.user_id = %s AND them.user_id = r.user_id
                          )
                        )
                      )
                    )
                  )
                ORDER BY r.score DESC NULLS LAST, r.created_at ASC
                """,
                (song_id, current_uid, current_uid, current_uid),
            )
            rows = cur.fetchall()
    return [_row_to_response(r[:16], current_uid, public_video=bool(r[16])) for r in rows]


@router.get("/songs/{song_id}/ranking", response_model=list[RecordResponse])
def get_ranking(request: Request, song_id: int, limit: int = 10):
    """판정 랭킹 TOP N. 유저별 최고 judgment_percent 1건, 비공개·수동입력은 미표시.
    로그인 유저의 닉네임은 users.nickname 최신값으로 치환.
    """
    current_uid = get_current_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                """
                SELECT id, nickname, score, judgment_percent, combo, youtube_url,
                       youtube_title, memo, visibility, created_at, user_id,
                       screenshot_path, owner_show_screenshot, memo_public, is_manual, speed, is_play_video
                FROM (
                    SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
                           r.score, r.judgment_percent, r.combo, r.youtube_url,
                           r.youtube_title, r.memo, r.visibility, r.created_at,
                           r.user_id, r.anon_id,
                           r.screenshot_path,
                           COALESCE(u.show_screenshot, FALSE) AS owner_show_screenshot,
                           r.memo_public,
                           r.is_manual,
                           r.speed,
                           r.is_play_video,
                           ROW_NUMBER() OVER (
                               PARTITION BY COALESCE(r.user_id::text, 'anon:' || r.anon_id)
                               ORDER BY r.judgment_percent DESC NULLS LAST, r.created_at ASC
                           ) AS rn
                    FROM records r
                    LEFT JOIN users u ON u.id = r.user_id
                    WHERE r.song_id = %s
                      AND r.judgment_percent IS NOT NULL
                      AND r.visibility = 'public'
                      AND NOT r.is_manual AND r.user_id IS NOT NULL AND r.screenshot_path IS NOT NULL
                ) t
                WHERE rn = 1
                ORDER BY judgment_percent DESC NULLS LAST, created_at ASC
                LIMIT %s
                """,
                (song_id, limit),
            )
            rows = cur.fetchall()
    return [_row_to_response(r[:16], current_uid, public_video=bool(r[16])) for r in rows]


@router.get("/songs/{song_id}/records/me", response_model=list[RecordResponse])
def get_my_records_for_song(request: Request, song_id: int):
    uid = require_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                """
                SELECT r.id, COALESCE(u.nickname, r.nickname) AS nickname,
                       r.score, r.judgment_percent, r.combo, r.youtube_url,
                       r.youtube_title, r.memo, r.visibility, r.created_at, r.user_id,
                       r.screenshot_path, COALESCE(u.show_screenshot, FALSE), r.memo_public,
                       r.is_manual, r.speed
                FROM records r
                LEFT JOIN users u ON u.id = r.user_id
                WHERE r.song_id = %s AND r.user_id = %s
                ORDER BY r.created_at DESC
                """,
                (song_id, uid),
            )
            rows = cur.fetchall()
    return [_row_to_response(r, uid) for r in rows]


@router.post("/songs/{song_id}/records", response_model=RecordResponse, status_code=201)
@limiter.limit("20/hour", key_func=ip_song_key)
async def add_record(request: Request, song_id: int, body: RecordCreate):
    nickname = (body.nickname or "").strip()
    current_uid = get_current_user_id(request)
    if body.judgment_percent is not None and current_uid is None:
        raise HTTPException(status_code=401, detail="판정 기록 등록에는 로그인이 필요합니다")

    user_row = fetch_user(current_uid) if current_uid is not None else None
    if user_row:
        nickname = (user_row.get("nickname") or "").strip()
    if not nickname:
        raise HTTPException(status_code=422, detail="닉네임을 입력해주세요")

    visibility = (user_row.get("default_visibility") or "public") if user_row else "public"

    youtube_title: str | None = None
    if body.youtube_url:
        if not _extract_video_id(body.youtube_url):
            raise HTTPException(
                status_code=422,
                detail="YouTube 주소 형식이 올바르지 않습니다 (https://youtu.be/<id> 또는 https://www.youtube.com/watch?v=<id>)",
            )
        youtube_title = await _fetch_youtube_title(body.youtube_url)
        if youtube_title is None:
            raise HTTPException(status_code=422, detail="비공개 영상은 등록할 수 없습니다.")

    with get_conn() as conn:
        with conn.cursor() as cur:
            if body.combo is not None:
                song_combo = get_active_song_combo(cur, song_id)
                if song_combo is not None and body.combo > song_combo:
                    raise HTTPException(status_code=422, detail="콤보가 곡의 최대값을 초과합니다")

            else:
                ensure_active_song(cur, song_id)

            is_play_video = bool(body.register_as_play_video and body.youtube_url)
            cur.execute(
                """
                INSERT INTO records
                    (song_id, user_id, anon_id, nickname, score, judgment_percent,
                     combo, youtube_url, youtube_title, memo, memo_public, visibility,
                     is_play_video, speed)
                VALUES (%s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s)
                RETURNING id, created_at
                """,
                (
                    song_id, current_uid, body.anon_id, nickname,
                    body.score, body.judgment_percent, body.combo,
                    body.youtube_url, youtube_title, body.memo, body.memo_public, visibility,
                    is_play_video, body.speed,
                ),
            )
            r = cur.fetchone()
        conn.commit()

    return RecordResponse(
        id=r[0],
        nickname=nickname,
        score=body.score,
        judgment_percent=body.judgment_percent,
        combo=body.combo,
        youtube_url=body.youtube_url,
        youtube_title=youtube_title,
        memo=body.memo,
        memo_public=body.memo_public,
        visibility=visibility,
        is_mine=current_uid is not None,
        speed=body.speed,
        created_at=r[1],
    )


@router.post("/records/{record_id}/screenshot")
@limiter.limit("30/hour")
async def upload_record_screenshot(
    request: Request,
    record_id: int,
    image: UploadFile = File(...),
):
    """기록에 스크린샷 첨부. 본인 기록만 가능. 파일은 record_screenshots/ 에 저장."""
    uid = require_user_id(request)
    with _UPLOAD_CAPACITY.enter(uid):
        return await _upload_record_screenshot(record_id, image, uid)


async def _upload_record_screenshot(record_id: int, image: UploadFile, uid: int):
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute("SELECT user_id FROM records WHERE id = %s", (record_id,))
            row = cur.fetchone()
            if not row:
                raise HTTPException(status_code=404, detail="기록을 찾을 수 없습니다")
            if row[0] is None or int(row[0]) != int(uid):
                raise HTTPException(status_code=403, detail="본인의 기록만 수정할 수 있습니다")

    original_name = image.filename or "upload"
    ext = Path(original_name).suffix.lower().lstrip(".")
    if ext not in _ALLOWED_IMG_EXT:
        raise HTTPException(status_code=422, detail=f"지원하지 않는 이미지 형식입니다: {ext}")

    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "SELECT id FROM records "
                "WHERE user_id = %s AND screenshot_filename = %s AND id <> %s LIMIT 1",
                (uid, original_name, record_id),
            )
            if cur.fetchone():
                raise HTTPException(
                    status_code=409,
                    detail=f"이미 등록한 스크린샷입니다: {original_name}",
                )

    content = await image.read(10 * 1024 * 1024 + 1)
    if len(content) > 10 * 1024 * 1024:
        raise HTTPException(status_code=413, detail="파일 용량이 너무 큽니다 (최대 10MB)")

    content, ext = await run_blocking(_canonical_image, content)
    filename = f"{uuid.uuid4().hex}.{ext}"
    filepath = _SCREENSHOTS_DIR / filename
    with open(filepath, "wb") as f:
        f.write(content)

    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute("SELECT screenshot_path FROM records WHERE id = %s", (record_id,))
            prev = cur.fetchone()
            prev_path = prev[0] if prev else None
            cur.execute(
                "UPDATE records SET screenshot_path = %s, screenshot_filename = %s "
                "WHERE id = %s",
                (filename, original_name, record_id),
            )
        conn.commit()
    if prev_path:
        try:
            (_SCREENSHOTS_DIR / prev_path).unlink(missing_ok=True)
        except Exception:
            pass

    return {"ok": True, "screenshot_path": filename}


def _canonical_image(content: bytes):
    # 매직바이트 검증 — 확장자만 믿지 않고 실제 이미지인지 확인.
    # verify()는 픽셀 디코드를 하지 않아 메모리/CPU 부담이 작음.
    try:
        with Image.open(BytesIO(content)) as im:
            img_format = im.format
            width, height = im.size
            im.verify()
    except Exception:
        raise HTTPException(status_code=422, detail="유효하지 않은 이미지 파일입니다")
    if img_format not in _ALLOWED_IMG_FORMATS:
        raise HTTPException(status_code=422, detail=f"지원하지 않는 이미지 형식입니다: {img_format}")
    if width > _MAX_IMG_DIMENSION or height > _MAX_IMG_DIMENSION:
        raise HTTPException(
            status_code=422,
            detail=f"이미지 크기가 너무 큽니다 (최대 {_MAX_IMG_DIMENSION}x{_MAX_IMG_DIMENSION})",
        )

    try:
        # 재인코딩해 메타데이터와 이미지 뒤에 붙은 페이로드를 제거한다.
        with Image.open(BytesIO(content)) as decoded:
            decoded.load()
            if decoded.mode not in {"RGB", "RGBA", "L"}:
                decoded = decoded.convert("RGBA" if "A" in decoded.getbands() else "RGB")
            if img_format == "JPEG" and decoded.mode != "RGB":
                decoded = decoded.convert("RGB")
            canonical = BytesIO()
            save_kwargs = {"quality": 92} if img_format in {"JPEG", "WEBP"} else {"optimize": True}
            decoded.save(canonical, format=img_format, **save_kwargs)
            content = canonical.getvalue()
    except (UnidentifiedImageError, OSError, ValueError):
        raise HTTPException(status_code=422, detail="이미지를 안전하게 처리할 수 없습니다.")

    return content, _CANONICAL_IMG_EXT[img_format]


@router.get("/records/{record_id}/screenshot")
def get_record_screenshot(request: Request, record_id: int):
    current_uid = get_current_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "SELECT r.user_id, r.screenshot_path, "
                "       COALESCE(u.show_screenshot, FALSE), "
                "       r.visibility "
                "FROM records r LEFT JOIN users u ON u.id = r.user_id "
                "WHERE r.id = %s",
                (record_id,),
            )
            row = cur.fetchone()
    if not row or not row[1]:
        raise HTTPException(status_code=404, detail="스크린샷을 찾을 수 없습니다")
    owner_uid, path, owner_show, visibility = row
    is_mine = (current_uid is not None and owner_uid is not None
               and int(owner_uid) == int(current_uid))
    shares_group = False
    if not is_mine and owner_show and visibility == "group" and current_uid is not None and owner_uid is not None:
        with get_conn() as conn2:
            with conn2.cursor() as cur2:
                cur2.execute(
                    """
                    SELECT 1 FROM group_members me
                    JOIN group_members them ON them.group_id = me.group_id
                    WHERE me.user_id = %s AND them.user_id = %s
                    LIMIT 1
                    """,
                    (current_uid, int(owner_uid)),
                )
                shares_group = cur2.fetchone() is not None
    if not can_view_screenshot(owner_uid, current_uid, visibility, owner_show, shares_group):
        raise HTTPException(status_code=403, detail="공유되지 않은 스크린샷입니다")

    safe_name = Path(path).name
    file_path = (_SCREENSHOTS_DIR / safe_name).resolve()
    if not str(file_path).startswith(str(_SCREENSHOTS_DIR.resolve())):
        raise HTTPException(status_code=404, detail="스크린샷을 찾을 수 없습니다")
    if not file_path.exists():
        raise HTTPException(status_code=404, detail="스크린샷 파일이 존재하지 않습니다")
    return FileResponse(
        str(file_path),
        headers={"Cache-Control": "private, no-store", "Vary": "Cookie"},
    )


@router.get("/users/me/screenshot-filenames")
def my_screenshot_filenames(request: Request):
    uid = require_user_id(request)
    with get_conn() as conn:
        with conn.cursor() as cur:
            cur.execute(
                "SELECT screenshot_filename FROM records "
                "WHERE user_id = %s AND screenshot_filename IS NOT NULL",
                (uid,),
            )
            rows = cur.fetchall()
    return {"filenames": [r[0] for r in rows if r[0]]}


class PlayVideoCreate(BaseModel):
    nickname: str = Field(min_length=1, max_length=30)
    youtube_url: str = Field(min_length=1, max_length=500)
    description: Optional[str] = Field(default=None, max_length=2000)


class PlayVideoResponse(BaseModel):
    id: int
    source: str = "achievement"
    nickname: str
    youtube_url: str
    youtube_title: Optional[str] = None
    description: Optional[str]
    created_at: str


@router.get("/songs/{song_id}/play-videos", response_model=list[PlayVideoResponse])
def get_play_videos(song_id: int):
    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                """
                SELECT source, id, nickname, youtube_url, youtube_title, description, created_at
                FROM (
                    SELECT
                        'achievement'::text AS source,
                        id,
                        nickname,
                        youtube_url,
                        NULL::text AS youtube_title,
                        description,
                        created_at
                    FROM achievements
                    WHERE song_id = %s

                    UNION ALL

                    SELECT
                        'record'::text AS source,
                        r.id,
                        COALESCE(u.nickname, r.nickname) AS nickname,
                        r.youtube_url,
                        r.youtube_title,
                        r.memo AS description,
                        r.created_at
                    FROM records r
                    LEFT JOIN users u ON u.id::text = r.user_id::text
                    WHERE r.song_id = %s
                      AND r.is_play_video IS TRUE
                      AND r.youtube_url IS NOT NULL
                ) v
                ORDER BY created_at DESC NULLS LAST, id DESC
                """,
                (song_id, song_id),
            )
            rows = cur.fetchall()
    return [
        PlayVideoResponse(
            id=int(r[1]) if r[0] == "achievement" else -int(r[1]),
            source=r[0],
            nickname=r[2] or "",
            youtube_url=r[3] or "",
            youtube_title=r[4],
            description=r[5],
            created_at=r[6].isoformat() if r[6] else "",
        )
        for r in rows
    ]


@router.post("/songs/{song_id}/play-videos", response_model=PlayVideoResponse, status_code=201)
@limiter.limit("20/hour", key_func=ip_song_key)
async def add_play_video(request: Request, song_id: int, body: PlayVideoCreate):
    nickname = (body.nickname or "").strip()
    current_uid = get_current_user_id(request)
    user_row = fetch_user(current_uid) if current_uid is not None else None
    if not nickname and user_row and user_row.get("nickname"):
        nickname = user_row["nickname"]
    if not nickname:
        raise HTTPException(status_code=422, detail="닉네임을 입력해주세요")

    if not _extract_video_id(body.youtube_url):
        raise HTTPException(
            status_code=422,
            detail="YouTube 주소 형식이 올바르지 않습니다 (https://youtu.be/<id> 또는 https://www.youtube.com/watch?v=<id>)",
        )
    if (await _fetch_youtube_title(body.youtube_url)) is None:
        raise HTTPException(status_code=422, detail="비공개 영상은 등록할 수 없습니다.")

    with get_conn() as conn:
        with conn.cursor() as cur:
            ensure_active_song(cur, song_id)
            cur.execute(
                """
                INSERT INTO achievements
                    (song_id, nickname, youtube_url, description)
                VALUES (%s, %s, %s, %s)
                RETURNING id, created_at
                """,
                (song_id, nickname, body.youtube_url, body.description),
            )
            r = cur.fetchone()
        conn.commit()

    return PlayVideoResponse(
        id=r[0], nickname=nickname,
        youtube_url=body.youtube_url, description=body.description,
        created_at=r[1].isoformat(),
    )

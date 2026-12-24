from models import BpmPoint
from native_core import core


def parse_bpm_timeline(raw: str) -> list[BpmPoint]:
    if not raw:
        return []
    if core is not None:
        events = core.bpm_events(raw)
        if events is not None:
            return [BpmPoint(time=seconds, bpm=bpm) for seconds, bpm in events]
    points = []
    for segment in raw.split("|"):
        try:
            frame, bpm = segment.strip().split(":", 1)
            points.append(BpmPoint(time=round(int(frame) / 60, 1), bpm=float(bpm)))
        except (ValueError, OverflowError):
            continue
    return points

import random
from pathlib import Path
from statistics import median
import sys
from tempfile import TemporaryDirectory
from time import perf_counter
from unittest.mock import patch

from PIL import Image
import r2_texture_native as native

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import prepare_shop as shop


def transform(image, enabled):
    with patch.object(shop, "_native_clear", native.clear_magenta if enabled else None):
        return shop.clear_magenta_edges(image)


def timing(image, enabled):
    samples = []
    for _ in range(5):
        start = perf_counter()
        result = transform(image, enabled)
        samples.append(1000 * (perf_counter() - start))
        assert result.size == image.size
    return median(samples)


assert shop._native_clear is native.clear_magenta
for data, w, h in [(b"", 0, 3), (b"xx", 1, 1), (bytes(4), 2**63, 2)]:
    try:
        native.clear_magenta(data, w, h)
    except ValueError:
        continue
    raise AssertionError("invalid dimensions accepted")

rng = random.Random(31)
pink = (255, 0, 255, 255)
colors = [pink, pink, (255, 0, 255, 0), (255, 1, 255, 255), (1, 2, 3, 128)]
for w, h in [(1, 1), (1, 32), (32, 1), (17, 13), (128, 128)]:
    for _ in range(10):
        image = Image.new("RGBA", (w, h))
        image.putdata(rng.choices(colors, k=w*h))
        assert transform(image, False).tobytes() == transform(image, True).tobytes()

image = Image.new("RGBA", (512, 512), pink)
image.paste((0, 0, 0, 255), (120, 120, 392, 392))
image.paste(pink, (180, 180, 332, 332))
with TemporaryDirectory() as tmp:
    path = Path(tmp) / "fixture.bmp"
    image.convert("RGB").save(path)
    result = shop.load_image(path)
    assert result.getpixel((0, 0))[-1] == 0 and result.getpixel((256, 256)) == pink
    assert result.tobytes() == transform(image, False).tobytes()

before = timing(image, False)
after = timing(image, True)
print(f"BMP 512x512 median Python {before:.3f} ms, Rust {after:.3f} ms, speedup {before / after:.2f}x")
assert after < before

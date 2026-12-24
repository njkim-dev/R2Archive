"""Differential checks on synthetic textures, search inputs, song rows and timing boundaries."""
from itertools import product
from pathlib import Path
from statistics import median
import struct
import json
from tempfile import TemporaryDirectory
import sys
from time import perf_counter
from unittest.mock import patch

import numpy as np
from PIL import Image, ImageOps
import r2_texture_native as native

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "backend"))
import bpm_timeline
import catalog_queries
import prepare_shop
import shop_pose
import shop_outfit_search as outfit


def benchmark(label, original, accelerated, n=15):
    def measure(fn):
        samples = []
        for _ in range(n):
            start = perf_counter()
            fn()
            samples.append((perf_counter() - start) * 1000)
        return median(samples)
    before, after = measure(original), measure(accelerated)
    print(f'NATIVE {label} Python={before:.4f} Rust={after:.4f} speedup={before/after:.2f}x', flush=True)


def compare(module, fn):
    with patch.object(module, "core", None):
        reference = fn()
    with patch.object(module, "core", native):
        actual = fn()
    return reference, actual


def both(label, module, fn):
    def run(value):
        with patch.object(module, "core", value):
            return fn()
    benchmark(label, lambda: run(None), lambda: run(native))


rng = np.random.default_rng(487)
assert prepare_shop._native_tga is native.indexed_tga
for kind, bits, depth, descriptor in product([1, 9], [15, 16, 24, 32], [8, 16], [0,16,32,48]):
    first = 4 if depth == 8 else 300
    header = struct.pack('<BBBHHBHHHHBB', 2, 1, kind, first, 8, bits, 0, 0, 8, 5, depth, descriptor)
    palette = rng.bytes(8*((bits+7)//8))
    indices = np.asarray([first, first+1, first+2, first+7, first, first+3, first+4, first], dtype='<u2' if depth == 16 else 'u1')
    data = header + b'ID' + palette + (indices.tobytes()*5 if kind == 1 else
                                      (b'\x07'+indices.tobytes()+b'\x87'+indices[:1].tobytes())*2+b'\x07'+indices.tobytes())
    with patch.object(prepare_shop, '_native_tga', None):
        expected = prepare_shop.indexed_tga(data)
    assert prepare_shop.indexed_tga(data).tobytes() == expected.tobytes()
    for bad in [b'', data[:15], data[:20], data[:-1], header+b'ID'+palette+b'\xff'*100]:
        try:
            native.indexed_tga(bad)
        except ValueError:
            continue
        raise AssertionError('accepted malformed TGA')

fixture = struct.pack('<BBBHHBHHHHBB', 0,1,9,0,2,24,0,0,512,512,8,32)+b'\0'*6+b'\xff\1'*(512*512//128)
def texture(value):
    with patch.object(prepare_shop, '_native_tga', value):
        return prepare_shop.indexed_tga(fixture)
benchmark('TGA-RLE', lambda: texture(None), lambda: texture(native.indexed_tga))

for side in (1, 3, 7, 128, 512):
    for alpha in (0, 100, 101, 255):
        pixels = rng.integers(0, 256, size=(side, side+3, 4), dtype=np.uint8)
        pixels[..., 3] = alpha
        image = Image.fromarray(pixels)
        (h1, a1), (h2, a2) = compare(outfit, lambda: outfit.color_descriptor(image))
        np.testing.assert_array_equal(h1,h2)
        assert a1 == a2
        np.testing.assert_array_equal(*compare(outfit, lambda: outfit.hair_palette(image)))
both('clothing', outfit, lambda: outfit.color_descriptor(image))
both('hair', outfit, lambda: outfit.hair_palette_views(image))

for n in (0, 1, 10, 108, 119, 120, 170, 4000):
    shape = rng.permutation(n)
    colors = rng.integers(0, 50, size=n).astype('f4')
    alternate = rng.random(n, dtype=np.float32)
    for variant in (None, alternate):
        np.testing.assert_array_equal(*compare(outfit, lambda: outfit.fuse_hair_candidates(shape, colors, variant)))
both('hair-rank', outfit, lambda: outfit.fuse_hair_candidates(shape, colors, alternate))

items = [dict(id=i, slot='hair' if i % 3 == 0 else 'top', sex=['male','female','common'][i%5%3],
              thumbnail=f'{i}.png') for i in range(15000)]
by_id = {str(row['id']): i for i,row in enumerate(items)}
allowed = {str(row['id']): {**row, 'thumbnail': row['thumbnail'] if i%17 else 'stale'}
           for i,row in enumerate(items) if i%23}
images = {i: row['thumbnail'] for i,row in allowed.items()}
index = native.CandidateIndex(items)
def baseline():
    return [i for i,row in enumerate(items) if row['sex'] in ('male','common') and row['slot'] == 'hair'
            and images.get(str(row['id'])) == row['thumbnail']]
def outfits():
    return sorted(by_id[i] for i,row in allowed.items() if i in by_id and row['slot']=='hair'
                  and row['sex'] in ('male','common') and items[by_id[i]]['thumbnail']==row['thumbnail'])
assert index.matching('male', 'hair', images) == baseline()
assert native.outfit_indices(allowed,by_id,items,'male','hair') == outfits()
benchmark('image-filter', baseline, lambda: index.matching('male', 'hair', images))
benchmark('outfit-filter', outfits, lambda: native.outfit_indices(allowed,by_id,items,'male','hair'))

def threshold(image, inverted):
    contrast = ImageOps.autocontrast(image)
    return contrast.point(lambda p: 0 if p>128 else 255) if inverted else contrast.point(lambda p: 255 if p>160 else 0)
for lo,hi in [(0,0),(1,1),(254,254),(0,255),(71,182),(20,247)]:
    gray = Image.fromarray(rng.integers(lo,hi+1,(160,375),dtype=np.uint8))
    for inv in (False,True):
        assert native.threshold(gray.tobytes(), inv) == threshold(gray, inv).tobytes()
benchmark('ocr-preprocessing', lambda: threshold(gray,True), lambda: Image.frombytes(
    'L', gray.size, native.threshold(gray.tobytes(),True)))

events = '|'.join(f'{i}:175.125' for i in range(-50, 7200))
for raw in ['', '0:120.1|60:220|bad|90:34.0', ' 1:1e2 |3:70.25|9:80| |', '1_200:123.5',events]:
    expected, actual = compare(bpm_timeline, lambda: bpm_timeline.parse_bpm_timeline(raw))
    assert actual == expected
both('bpm', bpm_timeline, lambda: bpm_timeline.parse_bpm_timeline(events))

class Cursor:
    def __init__(self, rows):
        self.responses = iter([rows, [(1,20),(2,300),(3,10)], [('AbCdEf123_4',345,'UCAR5Euqj20YJ1R3joEorAxA')]])
    def fetchall(self):
        return next(self.responses)
    def execute(self, statement):
        pass
    def mark(self,stage):
        pass

rows = [(i,'곡','ＶＡＬＯＦＥ',None,153.875,None,None,False,None,True,url,False,i,'rnr_image/곡.jpg',
         '中国', ['Alias'], [],None,i==2,2.675,4,None)
        for i,url in enumerate(['https://youtu.be/AbCdEf123_4','youtube.com/watch?v=AbCdEf123_4&t=10','',None],1)]
def catalog():
    cur = Cursor(rows)
    return catalog_queries.catalog_rows(cur, {'valofe'}, cur)
expected, actual = compare(catalog_queries, catalog)
assert json.loads(actual.render(False)) == [row._asdict() for row in expected]
actual = json.loads(actual.render(True))['columns']
assert list(actual) == list(catalog_queries.CatalogRow._fields)
assert [row._asdict() for row in expected] == [dict(zip(actual, row)) for row in zip(*actual.values())]
assert actual['play_count'] == [30]*4 and actual['youtube_view_count_only'] == [True,True,False,False]
assert shop_pose._pose is native.local_pose and shop_pose._keys is native.read_keys
with TemporaryDirectory() as tmp:
    fixture_path = Path(tmp)/'sample.ani'
    def records(width):
        values = rng.uniform(-2,2,size=(500,width)).astype('<f4')
        values[:,0] = np.arange(500)
        return values.tobytes()
    header = struct.pack('<IfB3sIII', 1,500,3,b'ABC',500,500,500)
    fixture_path.write_bytes(header+records(4)+records(5)+records(4))
    def read(enabled):
        with patch.object(shop_pose, '_keys', native.read_keys if enabled else None):
            return shop_pose.read_animation(fixture_path)
    assert read(False) == read(True)
    benchmark('keyframes',lambda: read(False),lambda: read(True))
    track = read(True)['tracks']['ABC']
    def sample(enabled):
        with patch.object(shop_pose, '_pose', native.local_pose if enabled else None):
            return [shop_pose.local_pose(track, bind, t) for t in times]
    times = [-1, 0, 0.5, 1, 2.345, 499, 510, *rng.uniform(0,500,size=60)]
    bind = np.diag([1.5,3.5,1,1])
    for subset in product([True,False], repeat=3):
        track = {k: v if present else [] for (k,v),present in zip(read(True)['tracks']['ABC'].items(), subset)}
        np.testing.assert_allclose(sample(True),sample(False),atol=2e-13,rtol=2e-13)
    track = read(True)['tracks']['ABC']
    benchmark('pose',lambda: sample(False),lambda: sample(True))

for payload in [bytes(20), bytes(21), struct.pack('<5f',1,1,0,0,float('inf')), struct.pack('<5f',1,0,0,0,1)*2]:
    try:
        native.read_keys(payload,10,True)
    except ValueError:
        continue
    raise AssertionError('invalid key accepted')

for visibility in ['private', 'group']:
    try:
        native.rankings([(1, 1, 'private', 200, 98, 50, visibility, 'normal', 1)], [], None)
    except ValueError:
        continue
    raise AssertionError('nonpublic top accepted')
print('Native parity OK')

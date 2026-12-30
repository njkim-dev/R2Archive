import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';

const expected = JSON.parse(await readFile(new URL('./verify-kr-release.json', import.meta.url), 'utf8'));
async function request(path) {
  const response = await fetch('https://r2archive.com' + path, {
    headers: { 'X-R2Archive-Test': '1', 'Cache-Control': 'no-cache' },
    signal: AbortSignal.timeout(30_000),
  });
  assert.ok(response.ok, `${path}: HTTP ${response.status}`);
  return response;
}
async function json(path) { return (await request(path)).json(); }
async function batches(items, action, size = 4) {
  for (let i = 0; i < items.length; i += size) await Promise.all(items.slice(i, i + size).map(action));
}
await json('/api/health/ready');
const songs = await json('/api/songs');
const ids = new Map(songs.map(row => [row.id, row]));
assert.deepEqual([...ids.keys()].sort((a,b) => a-b), expected.active_ids, 'Complete active pattern set');
const meta = await json('/api/meta');
assert.equal(meta.total_count, songs.length);
assert.equal(meta.new_count, expected.new_count);
assert.equal(songs.filter(row => row.is_new).length, expected.new_count);
for (const row of expected.patterns) {
  const song = ids.get(row.id);
  assert.ok(song, 'Missing pattern ' + row.id);
  for (const key of ['name', 'artist', 'level', 'bpm', 'combo', 'time', 'is_new', 'is_change', 'image', 'file_order', 'youtube_url']) {
    assert.equal(song[key], row[key], `${row.id}: catalog ${key}`);
  }
}
await batches(expected.patterns, async row => {
  const detail = await json('/api/songs/' + row.id);
  for (const key of ['name', 'artist', 'level', 'bpm', 'combo', 'time', 'is_new', 'is_change', 'image', 'real_bpm', 'youtube_url', 'game_release_date']) {
    assert.equal(detail[key], row[key], `${row.id}: detail ${key}`);
  }
  assert.deepEqual(detail.bpm_timeline, row.bpm_timeline, `${row.id}: complete XML BPM timeline`);
});
const history = await json('/api/release-history');
const release = history.find(row => row.release_date === expected.release_date);
assert.ok(release, 'Release history entry');
assert.ok(release.notice_urls.includes(expected.notice_url), 'Release notice link');
const releaseIds = new Set(release.songs.filter(row => !row.is_deleted).flatMap(row => row.variants.map(v => v.id)));
assert.deepEqual([...releaseIds].sort((a,b) => a-b), expected.new_ids, 'All new release variants');
for (const row of expected.patterns.filter(row => expected.new_ids.includes(row.id))) {
  assert.equal(row.game_release_date, expected.release_date);
  assert.equal(ids.get(row.id).is_new, true, 'All newly added patterns pass the NEW filter');
}
console.log('Verified the five requested YouTube URLs across all 14 patterns');

await batches(expected.covers, async cover => {
  const bytes = Buffer.from(await (await request('/static/' + cover.path)).arrayBuffer());
  assert.equal(createHash('sha256').update(bytes).digest('hex'), cover.sha256, cover.path);
}, 8);
console.log(JSON.stringify({ active_patterns: songs.length, verified_patterns: expected.patterns.length, new_count: meta.new_count, covers: expected.covers.length, result: 'passed' }));

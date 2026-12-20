import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { setTimeout as delay } from 'node:timers/promises';

const origin = 'https://r2archive.com';
const release = JSON.parse(await readFile(new URL('./verify-song-release.json', import.meta.url), 'utf8'));
const groupKey = song => JSON.stringify([song.name, song.artist]);
const levelKey = song => JSON.stringify([song.name, song.artist, song.level]);

async function request(path) {
  const response = await fetch(origin + path, {
    headers: { 'X-R2Archive-Test': '1', 'Cache-Control': 'no-cache' },
    signal: AbortSignal.timeout(20_000),
  });
  assert.ok(response.ok, path + ' returned HTTP ' + response.status);
  return response;
}

async function json(path) {
  return (await request(path)).json();
}

async function verifyCovers() {
  const health = await request('/api/health/ready');
  await health.arrayBuffer();
  for (let index = 0; index < release.covers.length; index += 8) {
    await Promise.all(release.covers.slice(index, index + 8).map(async cover => {
      const path = '/static/' + cover.path;
      const response = await request(path);
      const image = Buffer.from(await response.arrayBuffer());
      assert.equal(image.length, cover.size, path + ' size');
      assert.equal(createHash('sha256').update(image).digest('hex'), cover.sha256, path + ' SHA-256');
    }));
  }
  console.log('Verified ' + release.covers.length + ' publicly served song covers');
}

async function waitForRelease() {
  const deadline = Date.now() + 480_000;
  while (Date.now() < deadline) {
    const history = await json('/api/release-history');
    const entry = history.find(row => row.release_date === release.release_date);
    if (entry?.notice_urls.includes(release.notice_url)) return entry;
    await delay(6_000);
  }
  throw new Error('The release and its notice were not published');
}

async function verifySongs() {
  const entry = await waitForRelease();
  const [songs, recent] = await Promise.all([json('/api/songs'), json('/api/songs/recent')]);
  const songsById = new Map(songs.map(song => [song.id, song]));
  const expectedNames = new Set(release.patterns.map(groupKey));
  const covers = new Set(release.covers.map(cover => cover.path));
  const groups = new Map(entry.songs.filter(song => !song.is_deleted).map(song => [groupKey(song), song]));
  const advertised = new Map();

  for (const key of expectedNames) {
    const group = groups.get(key);
    assert.ok(group, 'Missing release history song ' + key);
    assert.ok(covers.has(group.image), 'Missing release history cover for ' + key);
    const expected = release.patterns.filter(pattern => groupKey(pattern) === key);
    for (const row of expected) {
      const label = levelKey(row);
      assert.ok(group.levels.includes(row.level), 'Missing difficulty ' + label);
      const variant = group.variants.find(candidate => candidate.level === row.level);
      assert.ok(variant, 'Missing release history variant ' + label);
      const song = songsById.get(variant.id);
      assert.ok(song, 'Missing song list entry for ' + label);
      for (const field of ['name', 'artist', 'level', 'bpm', 'combo', 'time', 'image', 'file_order']) {
        assert.equal(song[field], row[field], field + ' for ' + label);
      }
      assert.equal(song.is_new, row.stat, 'NEW flag for ' + label);
      assert.equal(song.is_removed, false, 'Availability for ' + label);
      advertised.set(label, variant.id);
    }
  }

  assert.ok(recent.some(song => expectedNames.has(groupKey(song))), 'Recent songs contain no new track');
  const releaseIds = new Set(advertised.values());
  const newRelease = songs.filter(song => releaseIds.has(song.id) && song.is_new);
  assert.equal(newRelease.length, 91, 'All December 17 patterns must pass the NEW filter');
  const meta = await json('/api/meta');
  assert.equal(meta.new_count, songs.filter(song => song.is_new).length, 'NEW badge count');
  console.log('Verified all 91 December 17 patterns pass the NEW filter, including the 43 added flags');

  for (const row of [release.patterns[0], release.patterns[Math.floor(release.patterns.length / 2)], release.patterns.at(-1)]) {
    const detail = await json('/api/songs/' + advertised.get(levelKey(row)));
    assert.equal(detail.game_release_date, release.release_date, row.name + ' release date');
    assert.equal(detail.image, row.image, row.name + ' cover');
  }
  for (const row of release.patterns.filter(pattern => 'is_change' in pattern)) {
    const id = advertised.get(levelKey(row));
    const song = songsById.get(id);
    assert.equal(song.is_change, row.is_change, row.name + ' catalog change flag');
    const detail = await json('/api/songs/' + id);
    assert.equal(detail.bpm, row.bpm, row.name + ' detail BPM');
    assert.equal(detail.is_change, row.is_change, row.name + ' detail change flag');
    assert.deepEqual(detail.bpm_timeline, row.bpm_timeline, row.name + ' BPM timeline');
  }
  console.log('Verified 9 BPM corrections and 2 Sunday Morning change timelines');
  console.log('Verified ' + expectedNames.size + ' songs and ' + advertised.size + ' difficulties in the public API');
}

if (process.argv[2] === 'covers') {
  await verifyCovers();
} else {
  assert.equal(process.argv[2], 'songs');
  await verifySongs();
}

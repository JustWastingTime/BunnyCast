'use strict';
const test = require('node:test');
const assert = require('node:assert');
const zlib = require('zlib');
const { parseRaceJson } = require('../src/replay/parseRaceJson');
const { RaceEngine } = require('../src/raceEngine');
const replaySource = require('../src/sources/replay');

// Build a tiny synthetic race file in the same binary layout as real exports.
function makeRaceFile({ distance = 100, horses = 3, finish = [10, 10.05, 11] } = {}) {
  const HF = 12, HR = 31;
  const times = [];
  for (let t = 0; t <= 12; t += 0.5) times.push(t);
  const parts = [];
  const i32 = (v) => { const b = Buffer.alloc(4); b.writeInt32LE(v); parts.push(b); };
  const f32 = (v) => { const b = Buffer.alloc(4); b.writeFloatLE(v); parts.push(b); };
  i32(4); i32(100000002); f32(10); i32(horses); i32(HF); i32(HR); i32(0); i32(times.length); i32(4 + horses * HF);
  for (const t of times) {
    f32(t);
    for (let h = 0; h < horses; h++) {
      const b = Buffer.alloc(HF);
      // constant speed so each horse hits `distance` exactly at finish[h], then keeps going
      b.writeFloatLE((distance / finish[h]) * t, 0);
      b.writeUInt16LE(Math.round((distance / finish[h]) * 100), 6);
      b.writeUInt16LE(1000 - t * 10, 8);
      parts.push(b);
    }
  }
  i32(0);
  const order = [...finish.keys()].sort((a, b) => finish[a] - finish[b]);
  for (let h = 0; h < horses; h++) {
    const b = Buffer.alloc(HR);
    b.writeInt32LE(order.indexOf(h), 0);
    b.writeUInt8(2, 22);
    b.writeFloatLE(finish[h], 27);
    parts.push(b);
  }
  i32(0); i32(1);
  const ev = Buffer.alloc(2 + 6 + 8);
  ev.writeInt16LE(14, 0); ev.writeFloatLE(5, 2); ev.writeInt8(3, 6); ev.writeInt8(2, 7); ev.writeInt32LE(1, 8); ev.writeInt32LE(200012, 12);
  parts.push(ev);
  return {
    raceType: 'Practice',
    courseDistanceType: 'Short',
    raceCourseSet: { distance, raceTrackId: 10006, ground: 1 },
    weather: 'Sunny',
    groundCondition: 'Good',
    raceHorse: Array.from({ length: horses }, (_, h) => ({ horseIndex: h, postNumber: h + 1, charaName: `Uma ${h}`, trainerName: `T${h}`, finishOrder: order.indexOf(h), finishTimeRaw: finish[h] })),
    simDataBase64: zlib.gzipSync(Buffer.concat(parts)).toString('base64'),
  };
}

test('parses runners, frames, results and skills', () => {
  const p = parseRaceJson(makeRaceFile());
  assert.strictEqual(p.runners.length, 3);
  assert.strictEqual(p.race.distance, 100);
  assert.strictEqual(p.race.track, 'Tokyo Turf');
  assert.strictEqual(p.runners[0].style, 'Leader');
  assert.strictEqual(p.skills.length, 1);
  assert.strictEqual(p.skills[0].id, '1');
  assert.ok(Math.abs(p.runners[1].finishTime - 10.05) < 1e-4);
});

test('rejects files without race data', () => {
  assert.throws(() => parseRaceJson({ raceHorse: [] }), /simDataBase64/);
  assert.throws(() => parseRaceJson({ simDataBase64: zlib.gzipSync(Buffer.alloc(8)).toString('base64') }));
});

test('replay locks the official finish order, even for a 0.05s photo finish', async () => {
  const engine = new RaceEngine();
  const ctx = { engine, alive: () => true, log: () => {} };
  const src = replaySource(ctx);
  await src.start();
  src.load(makeRaceFile({ finish: [10.05, 10, 11] }), 'x.json');
  src.setSpeed(4);
  src.play();
  await new Promise((r) => setTimeout(r, 4000));
  await src.stop();
  assert.deepStrictEqual(engine.finishOrder, ['1', '0', '2']);
  assert.strictEqual(engine.phase, 'finished');
  const rk = engine.ranking();
  assert.deepStrictEqual(rk.map((r) => r.finishTime), [10, 10.05, 11]);
});

test('seek backwards rebuilds the race and nudge shifts playback time', async () => {
  const engine = new RaceEngine();
  const src = replaySource({ engine, alive: () => true, log: () => {} });
  await src.start();
  src.load(makeRaceFile({ finish: [10.05, 10, 11] }), 'x.json');
  src.seek(10.5);
  assert.deepStrictEqual(engine.finishOrder, ['1', '0']);
  src.seek(5);
  assert.deepStrictEqual(engine.finishOrder, [], 'finishes after the seek point are undone');
  src.nudge(0.1);
  assert.ok(Math.abs(src.status().time - 5.1) < 1e-6);
  src.seek(99);
  assert.deepStrictEqual(engine.finishOrder, ['1', '0', '2']);
  await src.stop();
});

test('watch folder finds new files in subfolders and loads them without playing', async () => {
  const fs = require('fs');
  const os = require('os');
  const path = require('path');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bunny-'));
  fs.mkdirSync(path.join(dir, 'Practice'));
  fs.writeFileSync(path.join(dir, 'Practice', 'old.json'), JSON.stringify(makeRaceFile()));
  const engine = new RaceEngine();
  const src = replaySource({ engine, alive: () => true, log: () => {} });
  await src.start();
  src.setWatch(dir, false);
  await new Promise((r) => setTimeout(r, 1700));
  assert.strictEqual(src.status().loaded, false, 'files already there are ignored');
  fs.mkdirSync(path.join(dir, 'Room Match'));
  fs.writeFileSync(path.join(dir, 'Room Match', 'new.json'), '\uFEFF' + JSON.stringify(makeRaceFile()));
  await new Promise((r) => setTimeout(r, 3500));
  assert.strictEqual(src.status().file, 'new.json');
  assert.strictEqual(src.status().playing, false);
  assert.strictEqual(engine.phase, 'gate');
  await src.stop();
  fs.rmSync(dir, { recursive: true });
});

test('game clock sync follows a running clock and ignores a stale one', async () => {
  const engine = new RaceEngine();
  const src = replaySource({ engine, alive: () => true, log: () => {} });
  await src.start();
  src.load(makeRaceFile());
  // stale clock from a finished race (not running) must not move a fresh file
  src.syncClock(11.9, false);
  assert.strictEqual(src.status().time, 0);
  assert.strictEqual(src.status().playing, false);
  // gates open: clock starts running, overlay plays and snaps to the game
  src.syncClock(0.05, true);
  assert.strictEqual(src.status().playing, true);
  src.syncClock(3, true);
  assert.ok(Math.abs(src.status().time - 3) < 0.21);
  // small drift is left alone (local timer keeps it smooth)
  const before = src.status().time;
  src.syncClock(before + 0.1, true);
  assert.strictEqual(src.status().time, before);
  // game pauses: overlay stops exactly where the game is
  src.syncClock(4.2, false);
  assert.strictEqual(src.status().playing, false);
  assert.strictEqual(src.status().time, 4.2);
  // further stopped reports change nothing
  src.syncClock(1, false);
  assert.strictEqual(src.status().time, 4.2);
  await src.stop();
});

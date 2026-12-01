'use strict';
/**
 * Parses an exported race JSON file (the kind with `raceHorse` and
 * `simDataBase64`) into something BunnyCast can play back.
 *
 * This only READS a file on disk. It does not talk to the game in any way.
 *
 * simDataBase64 is a gzipped binary race scenario:
 *   header:  int32 headerSize, <headerSize bytes: int32 version>
 *   int32... float distanceDiffMax, int32 horseNum, int32 horseFrameSize,
 *            int32 horseResultSize, int32 pad1, int32 frameCount, int32 frameSize
 *   frames:  float time, then per horse (horseFrameSize bytes):
 *            float distance, u16 lane, u16 speed(cm/s), u16 hp, i8 temptation, i8 blockFront
 *   int32 pad2, horse results (horseResultSize bytes each),
 *   int32 pad3, int32 eventCount, events: i16 size, float time, i8 type, i8 paramCount, int32 params[]
 */
const zlib = require('zlib');

const STYLE = { 1: 'Runner', 2: 'Leader', 3: 'Betweener', 4: 'Chaser' };
const TRACKS = {
  10001: 'Sapporo', 10002: 'Hakodate', 10003: 'Niigata', 10004: 'Fukushima', 10005: 'Nakayama',
  10006: 'Tokyo', 10007: 'Chukyo', 10008: 'Kyoto', 10009: 'Hanshin', 10010: 'Kokura',
  10101: 'Ooi', 10103: 'Kawasaki', 10104: 'Funabashi', 10105: 'Morioka', 10201: 'Longchamp',
};
const EVENT_SKILL = 3;

class Reader {
  constructor(buf) {
    this.b = buf;
    this.o = 0;
  }
  need(n) {
    if (this.o + n > this.b.length) throw new Error('Race data is cut off or not in the expected format');
  }
  i32() { this.need(4); const v = this.b.readInt32LE(this.o); this.o += 4; return v; }
  f32() { this.need(4); const v = this.b.readFloatLE(this.o); this.o += 4; return v; }
  skipPadding() { const n = this.i32(); this.need(n); this.o += n; }
  i16() { this.need(2); const v = this.b.readInt16LE(this.o); this.o += 2; return v; }
}

/** "Bakushin＠BUNS" -> { trainer: "Bakushin", club: "BUNS" } */
function splitTrainer(name) {
  const m = String(name).match(/^(.*?)[＠@]([^＠@]+)$/);
  return m && m[1].trim() ? { trainer: m[1].trim(), club: m[2].trim() } : { trainer: String(name).trim(), club: '' };
}

function decodeSim(base64) {
  const buf = zlib.gunzipSync(Buffer.from(base64, 'base64'));
  const r = new Reader(buf);
  const headerSize = r.i32();
  r.need(headerSize);
  r.o += headerSize;
  r.f32(); // distanceDiffMax
  const horseNum = r.i32();
  const horseFrameSize = r.i32();
  const horseResultSize = r.i32();
  r.skipPadding();
  const frameCount = r.i32();
  const frameSize = r.i32();
  if (horseNum < 1 || horseNum > 30 || horseFrameSize < 10 || frameSize !== 4 + horseNum * horseFrameSize) {
    throw new Error(`Unrecognised race data layout (${horseNum}, ${horseFrameSize}, ${frameSize})`);
  }
  const frames = [];
  for (let f = 0; f < frameCount; f++) {
    r.need(frameSize);
    const start = r.o;
    const time = buf.readFloatLE(start);
    const horses = [];
    for (let h = 0; h < horseNum; h++) {
      const p = start + 4 + h * horseFrameSize;
      horses.push({ distance: buf.readFloatLE(p), lane: buf.readUInt16LE(p + 4), speed: buf.readUInt16LE(p + 6) / 100, hp: buf.readUInt16LE(p + 8) });
    }
    frames.push({ time, horses });
    r.o = start + frameSize;
  }
  r.skipPadding();
  const results = [];
  for (let h = 0; h < horseNum; h++) {
    r.need(horseResultSize);
    const p = r.o;
    results.push({ finishOrder: buf.readInt32LE(p), runningStyle: buf.readUInt8(p + 22), finishTimeRaw: buf.readFloatLE(p + 27) });
    r.o = p + horseResultSize;
  }
  const events = [];
  try {
    r.skipPadding();
    const count = r.i32();
    for (let i = 0; i < count; i++) {
      const size = r.i16();
      const p = r.o;
      r.need(size);
      const time = buf.readFloatLE(p);
      const type = buf.readInt8(p + 4);
      const n = buf.readInt8(p + 5);
      const params = [];
      for (let k = 0; k < n && 6 + k * 4 + 4 <= size; k++) params.push(buf.readInt32LE(p + 6 + k * 4));
      events.push({ time, type, params });
      r.o = p + size;
    }
  } catch {
    // events are a nice-to-have; positions and results are what matter
  }
  return { horseNum, frames, results, events };
}

/**
 * @param {object} json parsed race file
 * @param {object} [opts] { skillNames: {id: name}, title }
 */
function parseRaceJson(json, opts = {}) {
  if (!json || typeof json !== 'object') throw new Error('Not a JSON object');
  if (typeof json.simDataBase64 !== 'string' || !json.simDataBase64) throw new Error('This file has no simDataBase64 race data');
  const sim = decodeSim(json.simDataBase64);
  const horses = Array.isArray(json.raceHorse) ? json.raceHorse : [];
  const course = json.raceCourseSet || {};
  const distance = Number(course.distance) || Number(json.phaseCalculator?.courseDistance) || 2000;
  const skillNames = opts.skillNames || {};

  // lanes are in 1/10000ths of the course width; scale to what this race actually used
  let laneMax = 1;
  for (const f of sim.frames) for (const h of f.horses) if (h.lane > laneMax) laneMax = h.lane;

  const runners = [];
  for (let i = 0; i < sim.horseNum; i++) {
    const h = horses.find((x) => x.horseIndex === i) || horses[i] || {};
    const res = sim.results[i] || {};
    runners.push({
      id: String(i),
      name: h.charaName || `Runner ${i + 1}`,
      gate: i + 1, // horse number
      frame: h.postNumber || null, // bracket (waku) number 1-8
      ...splitTrainer(h.trainerName || h.responseHorseData?.trainer_name || ''),
      style: STYLE[res.runningStyle] || STYLE[h.responseHorseData?.running_style] || '',
      finishOrder: Number.isInteger(h.finishOrder) ? h.finishOrder : res.finishOrder,
      finishTime: Number(h.finishTimeRaw ?? res.finishTimeRaw),
      maxHp: sim.frames[0]?.horses[i]?.hp || 1,
    });
  }

  const skills = sim.events
    .filter((e) => e.type === EVENT_SKILL && e.params.length >= 2 && e.time > 0.05)
    .map((e) => ({ time: e.time, id: String(e.params[0]), skillId: e.params[1], name: skillNames[e.params[1]] || null }))
    .filter((s) => s.id < sim.horseNum);

  const trackName = TRACKS[course.raceTrackId] || '';
  const ground = course.ground === 2 ? 'Dirt' : 'Turf';
  return {
    race: {
      name: opts.title || `${json.raceType && json.raceType !== 'None' ? json.raceType : 'Race'} · ${json.courseDistanceType || `${distance}m`}`,
      track: [trackName, ground].filter(Boolean).join(' '),
      distance,
      weather: json.weather || '',
      ground: json.groundCondition || '',
    },
    runners,
    laneMax,
    frames: sim.frames,
    skills,
    duration: sim.frames.length ? sim.frames[sim.frames.length - 1].time : 0,
  };
}

module.exports = { parseRaceJson, decodeSim, splitTrainer };

'use strict';
/**
 * Demo source: a simulated race so you can try BunnyCast without the game.
 * It deliberately keeps runners moving PAST the finish line (like the real
 * game does) so you can see that the finish order stays locked.
 */

const NAMES = [
  'Carrot Comet', 'Mochi Dash', 'Clover Hop', 'Sugar Sprint', 'Peach Parfait',
  'Lop Ear Lady', 'Marshmallow Mile', 'Berry Breeze', 'Cotton Tail', 'Sakura Skip',
  'Honey Bun', 'Moonlit Thump', 'Pudding Pace', 'Twinkle Toes', 'Lavender Leap',
  'Daisy Dart', 'Bubble Bound', 'Starry Whisk',
];
const STYLES = ['Runner', 'Leader', 'Betweener', 'Chaser'];
const TRAINERS = ['Mimi', 'Kuro', 'Yuzu', 'Nana', 'Pip', 'Rin', 'Tofu', 'Lulu', 'Momo'];
const SKILLS = ['Bunny Burst', 'Carrot Cake Power', 'Fluffy Focus', 'Hop Step Jump', 'Sweet Second Wind', 'Moon Leap'];
const RACES = [
  { name: 'Strawberry Cup', track: 'Tokyo Turf', distance: 2000 },
  { name: 'Marshmallow Stakes', track: 'Kyoto Turf', distance: 1600 },
  { name: 'Moonlight Derby', track: 'Hanshin Turf', distance: 2400 },
];

function rand(seed) {
  let s = seed >>> 0;
  return () => ((s = (s * 1664525 + 1013904223) >>> 0) / 2 ** 32);
}

module.exports = function demoSource(ctx, opts = {}) {
  const tickMs = opts.tickMs ?? 100;
  const timeScale = opts.timeScale ?? 4; // 4x faster than real life
  const count = opts.count ?? 12;
  let timer = null;
  let between = null;
  let raceNo = 0;

  function newRace() {
    const rnd = rand(Date.now() + raceNo * 7919);
    const meta = RACES[raceNo++ % RACES.length];
    const pool = [...NAMES].sort(() => rnd() - 0.5).slice(0, count);
    const runners = pool.map((name, i) => ({
      id: `u${i + 1}`,
      name,
      gate: i + 1,
      frame: Math.min(8, Math.ceil(((i + 1) * 8) / count)),
      trainer: TRAINERS[Math.floor(rnd() * TRAINERS.length)],
      club: rnd() > 0.5 ? 'Bunny Club' : 'Carrot Patch',
      style: STYLES[Math.floor(rnd() * STYLES.length)],
      base: 15.6 + rnd() * 0.9,
      kick: 0.6 + rnd() * 1.6,
      spurtAt: 0.6 + rnd() * 0.2,
      d: 0,
      lane: i / count,
      stamina: 100,
    }));
    ctx.engine.startRace({ ...meta, weather: 'Sunny', ground: 'Firm' }, runners);
    ctx.log(`New demo race: ${meta.name}`);
    let t = 0;
    const doneAt = { v: null };
    timer = setInterval(() => {
      if (!ctx.alive()) return;
      const dt = (tickMs / 1000) * timeScale;
      t += dt;
      const frame = { t: +t.toFixed(3), runners: [] };
      for (const r of runners) {
        const p = r.d / meta.distance;
        let v = r.base + (rnd() - 0.5) * 0.3;
        if (p > r.spurtAt) v += r.kick * (r.stamina / 100);
        if (p >= 1) v = Math.max(4, 12 - (r.d - meta.distance) / 10); // cool-down past the line
        if (t < 2) v *= t / 2;
        r.stamina = Math.max(0, r.stamina - dt * (p > r.spurtAt ? 0.9 : 0.45));
        r.v = r.v == null ? v : r.v * 0.8 + v * 0.2; // smooth it out
        v = r.v;
        r.d += v * dt;
        r.lane = Math.min(1, Math.max(0, r.lane * 0.995 + (rnd() - 0.55) * 0.01));
        frame.runners.push({ id: r.id, lane: r.lane, distance: +r.d.toFixed(2), speed: +(v * 3.6).toFixed(1), stamina: r.stamina });
        if (p > 0.4 && p < 0.95 && rnd() < 0.002) ctx.engine.setSkill(r.id, SKILLS[Math.floor(rnd() * SKILLS.length)]);
      }
      ctx.engine.ingestFrame(frame);
      const snap = ctx.engine.snapshot();
      if (snap.phase === 'finished' && doneAt.v == null) doneAt.v = t;
      // keep streaming a few seconds after the finish to prove the lock holds
      if (doneAt.v != null && t - doneAt.v > 6 * timeScale) {
        clearInterval(timer);
        timer = null;
        between = setTimeout(() => ctx.alive() && newRace(), 6000);
      }
    }, tickMs);
  }

  return {
    async start() {
      newRace();
    },
    async stop() {
      clearInterval(timer);
      clearTimeout(between);
      timer = between = null;
    },
  };
};

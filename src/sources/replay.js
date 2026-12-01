'use strict';
/**
 * Replay source: plays back an exported race JSON file on the overlay.
 *
 * Only reads files. Never talks to the game. You press Play when the gates
 * open in the game (or turn on auto-play for new files in the watch folder).
 *
 * Finish order comes from the file's official results: each runner is locked
 * at their exact recorded finish time, so the board always matches the game.
 */
const fs = require('fs');
const path = require('path');
const { parseRaceJson } = require('../replay/parseRaceJson');

const TICK_MS = 50;
const CLOCK_TOLERANCE = 0.2; // seconds of drift allowed before snapping to the game clock

module.exports = function replaySource(ctx, opts = {}) {
  const skillNames = opts.skillNames || {};
  let parsed = null;
  let fileName = '';
  let t = 0; // playback time (race seconds)
  let speed = 1;
  let playing = false;
  let timer = null;
  let lastWall = 0;
  let frameIdx = 0;
  let skillIdx = 0;
  let finishIdx = 0;
  let finishQueue = [];
  // watch folder
  let watchTimer = null;
  let watchDir = '';
  let autoPlay = false;
  let lastSeen = { file: '', mtime: 0 };
  let onChange = opts.onChange || (() => {});

  function status() {
    return {
      file: fileName,
      loaded: !!parsed,
      playing,
      speed,
      time: +t.toFixed(2),
      duration: parsed ? +parsed.duration.toFixed(2) : 0,
      watchDir,
      autoPlay,
    };
  }
  const changed = () => onChange(status());

  function load(json, name = 'race.json') {
    const p = parseRaceJson(json, { skillNames });
    stopTimer();
    parsed = p;
    fileName = name;
    ctx.engine.startRace({ ...p.race, id: `replay-${Date.now()}` }, p.runners);
    finishQueue = [...p.runners].filter((r) => Number.isFinite(r.finishTime)).sort((a, b) => a.finishOrder - b.finishOrder);
    rewind();
    ctx.log(`Loaded ${name}: ${p.runners.length} runners, ${p.race.distance}m, ${p.duration.toFixed(1)}s`);
    changed();
    return status();
  }

  function rewind() {
    t = 0;
    frameIdx = 0;
    skillIdx = 0;
    finishIdx = 0;
  }

  function restart() {
    if (!parsed) throw new Error('Load a race file first');
    const wasPlaying = playing;
    stopTimer();
    ctx.engine.startRace({ ...parsed.race, id: `replay-${Date.now()}` }, parsed.runners);
    rewind();
    if (wasPlaying) play();
    changed();
  }

  function play() {
    if (!parsed) throw new Error('Load a race file first');
    if (playing) return;
    if (t >= parsed.duration) restart();
    playing = true;
    lastWall = Date.now();
    timer = setInterval(tick, TICK_MS);
    changed();
  }

  function pause() {
    stopTimer();
    changed();
  }

  function stopTimer() {
    playing = false;
    clearInterval(timer);
    timer = null;
  }

  /** Gates just opened in the game: start this race from 0 right now. */
  function go() {
    if (!parsed) throw new Error('Load a race file first');
    stopTimer();
    ctx.engine.startRace({ ...parsed.race, id: `replay-${Date.now()}` }, parsed.runners);
    rewind();
    play();
  }

  /** Jump to a race time. Going backwards rebuilds the race up to that point. */
  function seek(target) {
    if (!parsed) throw new Error('Load a race file first');
    target = Math.min(parsed.duration, Math.max(0, Number(target) || 0));
    if (target < t) {
      ctx.engine.startRace({ ...parsed.race, id: `replay-${Date.now()}` }, parsed.runners);
      rewind();
    }
    t = target;
    lastWall = Date.now();
    step({ quietSkills: true });
    changed();
  }

  /**
   * Follow the game's own race clock (sent by the BunnyCast Hachimi plugin).
   * gameT is the game's race time in seconds (0 = gates open); running says
   * whether that clock is moving. Only a running clock, or the moment it stops,
   * moves the overlay: a stale clock from a finished race never touches a newly
   * loaded file.
   */
  let clockWasRunning = false;
  function syncClock(gameT, running) {
    if (!parsed) return;
    gameT = Math.min(parsed.duration, Math.max(0, Number(gameT) || 0));
    if (running) {
      if (Math.abs(gameT - t) > CLOCK_TOLERANCE) seek(gameT);
      if (!playing && gameT < parsed.duration) play();
    } else if (clockWasRunning) {
      // the game paused (or the race ended): stop exactly where the game is
      stopTimer();
      seek(gameT);
    }
    clockWasRunning = !!running;
  }

  /** Shift the playback a little earlier/later to line up with the game. */
  function nudge(delta) {
    seek(t + (Number(delta) || 0));
  }

  function setSpeed(s) {
    speed = Math.min(4, Math.max(0.25, Number(s) || 1));
    changed();
  }

  function tick() {
    if (!ctx.alive() || !parsed) return stopTimer();
    const now = Date.now();
    t += ((now - lastWall) / 1000) * speed;
    lastWall = now;
    step();
    if (t >= parsed.duration) {
      stopTimer();
      changed();
    }
  }

  function step({ quietSkills = false } = {}) {
    const { frames, race } = parsed;
    while (frameIdx < frames.length - 2 && frames[frameIdx + 1].time <= t) frameIdx++;
    const a = frames[frameIdx];
    const b = frames[Math.min(frameIdx + 1, frames.length - 1)];
    const k = b.time > a.time ? Math.min(1, Math.max(0, (t - a.time) / (b.time - a.time))) : 1;

    const frame = { t: +t.toFixed(3), runners: [] };
    parsed.runners.forEach((r, i) => {
      const ha = a.horses[i];
      const hb = b.horses[i];
      let d = ha.distance + (hb.distance - ha.distance) * k;
      // the engine never auto-finishes replay runners: the official times below decide
      const trackDistance = d;
      d = Math.min(d, race.distance - 0.01);
      frame.runners.push({
        id: r.id,
        distance: d,
        trackDistance,
        speed: (ha.speed + (hb.speed - ha.speed) * k) * 3.6,
        stamina: (100 * (ha.hp + (hb.hp - ha.hp) * k)) / r.maxHp,
        lane: Math.min(1, (ha.lane + (hb.lane - ha.lane) * k) / parsed.laneMax),
      });
    });
    ctx.engine.ingestFrame(frame);

    while (finishIdx < finishQueue.length && finishQueue[finishIdx].finishTime <= t) {
      const r = finishQueue[finishIdx++];
      ctx.engine.markFinished(r.id, r.finishTime);
    }
    while (skillIdx < parsed.skills.length && parsed.skills[skillIdx].time <= t) {
      const s = parsed.skills[skillIdx++];
      // skills firing in the first seconds are mostly passives; show them quietly
      ctx.engine.setSkill(s.id, s.name, { quiet: quietSkills || s.time < 3 });
    }
  }

  function loadFile(full) {
    const json = JSON.parse(fs.readFileSync(full, 'utf8').replace(/^\uFEFF/, ''));
    return load(json, path.basename(full));
  }

  function setWatch(dir, auto) {
    watchDir = (dir || '').trim();
    autoPlay = !!auto;
    clearInterval(watchTimer);
    watchTimer = null;
    if (watchDir) {
      if (!fs.existsSync(watchDir) || !fs.statSync(watchDir).isDirectory()) {
        const bad = watchDir;
        watchDir = '';
        changed();
        throw new Error(`Folder not found: ${bad}`);
      }
      // remember what's already there so only NEW exports trigger a load
      lastSeen = newest(watchDir) || { file: '', mtime: Date.now() };
      watchTimer = setInterval(checkFolder, 1500);
      ctx.log(`Watching ${watchDir} (and its subfolders) for new race files`);
    }
    changed();
  }

  /** Newest .json anywhere under dir (subfolders too, a few levels deep). */
  function newest(dir, depth = 0) {
    let best = null;
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return null;
    }
    for (const e of entries) {
      const full = path.join(dir, e.name);
      let cand = null;
      if (e.isDirectory()) {
        if (depth < 4) cand = newest(full, depth + 1);
      } else if (e.name.toLowerCase().endsWith('.json')) {
        try {
          const st = fs.statSync(full);
          cand = { file: full, mtime: st.mtimeMs, size: st.size };
        } catch {}
      }
      if (cand && (!best || cand.mtime > best.mtime)) best = cand;
    }
    return best;
  }

  let pending = { file: '', size: -1, fails: 0 };
  function checkFolder() {
    if (!ctx.alive()) return;
    const n = newest(watchDir);
    if (!n || n.mtime <= lastSeen.mtime) return;
    // wait until the file stops growing (the exporter may still be writing it)
    if (n.file !== pending.file || n.size !== pending.size) {
      pending = { file: n.file, size: n.size, fails: 0 };
      return;
    }
    try {
      loadFile(n.file);
      lastSeen = n;
      pending = { file: '', size: -1, fails: 0 };
      if (autoPlay) play();
    } catch (err) {
      // maybe still half-written: retry a few times before giving up on it
      if (++pending.fails >= 4) {
        lastSeen = n;
        ctx.log(`Could not load ${path.basename(n.file)}: ${err.message}`);
      }
    }
  }

  return {
    async start() {
      ctx.log('Replay ready. Load a race file or set a watch folder.');
      changed();
    },
    async stop() {
      stopTimer();
      clearInterval(watchTimer);
      watchTimer = null;
    },
    status,
    load,
    loadFile,
    play,
    pause,
    go,
    seek,
    nudge,
    syncClock,
    restart,
    setSpeed,
    setWatch,
  };
};

'use strict';
/**
 * BunnyCast server. Localhost only.
 *   Control room:  http://127.0.0.1:5310/
 *   OBS overlay:   http://127.0.0.1:5310/broadcast   (1920x1080 browser source)
 */
const http = require('http');
const fs = require('fs');
const path = require('path');
const { RaceEngine } = require('./src/raceEngine');
const { LinkManager } = require('./src/linkManager');
const { Settings } = require('./src/settings');

const HOST = '127.0.0.1';
const PORT = Number(process.env.BUNNYCAST_PORT) || 5310;
const PUBLIC = path.join(__dirname, 'public');

const engine = new RaceEngine();
const settings = new Settings(path.join(__dirname, 'data', 'settings.json'));
const link = new LinkManager(engine, {
  demo: (ctx) => require('./src/sources/demo')(ctx),
  manual: (ctx) => require('./src/sources/manual')(ctx),
  external: (ctx) => ({ async start() { ctx.log('Waiting for a local tool to POST to /api/ingest'); }, async stop() {} }),
  replay: (ctx) => {
    const src = require('./src/sources/replay')(ctx, { skillNames: loadSkillNames(), onChange: () => broadcast() });
    const origStart = src.start;
    src.start = async () => {
      await origStart();
      const { replayFolder, replayAutoPlay } = settings.value;
      if (replayFolder) {
        try {
          src.setWatch(replayFolder, replayAutoPlay);
        } catch (err) {
          ctx.log(err.message);
        }
      }
    };
    return src;
  },
});

// ---- replay (race JSON files) ----
function loadSkillNames() {
  // optional: data/skill-names.json  { "201312": "Skill name", ... }
  try {
    return JSON.parse(fs.readFileSync(path.join(__dirname, 'data', 'skill-names.json'), 'utf8'));
  } catch {
    return {};
  }
}
async function replay() {
  if (!(link.status.state === 'linked' && link.status.source === 'replay')) await link.start('replay');
  const inst = link.current?.name === 'replay' && link.current.instance;
  if (!inst) throw httpError(500, link.status.message || 'Replay source failed to start');
  return inst;
}

// ---- game clock (BunnyCast Hachimi plugin) ----
const clock = { at: 0, t: 0, running: false };
function clockStatus() {
  const inst = link.status.state === 'linked' && link.current?.name === 'replay' ? link.current.instance : null;
  const r = inst ? inst.status() : null;
  return {
    ok: true,
    linked: !!inst,
    loaded: !!r?.loaded,
    file: r?.file || '',
    playing: !!r?.playing,
    time: r?.time || 0,
    duration: r?.duration || 0,
    overlayVisible: settings.value.overlayVisible,
    inGameOverlay: settings.value.inGameOverlay,
    clockSync: settings.value.clockSync,
  };
}

/** Just what the in-game overlay (Hachimi plugin) draws. */
function overlayState() {
  const e = engine.snapshot();
  const s = settings.value;
  const keep = ['id', 'name', 'gate', 'frame', 'trainer', 'club', 'color', 'rank', 'finished', 'finishPlace', 'distance', 'trackDistance', 'lane', 'change'];
  return {
    race: e.race ? { name: e.race.name, distance: e.race.distance, track: e.race.track, ground: e.race.ground } : null,
    phase: e.phase,
    clock: e.clock,
    ranking: e.ranking.map((r) => Object.fromEntries(keep.map((k) => [k, r[k] ?? null]))),
    settings: { side: s.side, scale: s.scale, opacity: s.opacity, accent: s.accent, modules: s.modules, labels: s.labels, inGameOverlay: s.inGameOverlay, overlayVisible: s.overlayVisible },
  };
}

// ---- director: who is featured on the runner card ----
const director = { featuredId: null, holdUntil: 0, rotateIndex: 0 };
function pickFeatured(id) {
  director.featuredId = id;
  director.holdUntil = Date.now() + 10000;
  broadcast();
}
setInterval(() => {
  if (!settings.value.autoRotate || Date.now() < director.holdUntil) return;
  const top = engine.snapshot().ranking.slice(0, 5);
  if (!top.length) return;
  director.rotateIndex = (director.rotateIndex + 1) % top.length;
  director.featuredId = top[director.rotateIndex].id;
  broadcast();
}, 8000);

// ---- log ring ----
const logs = [];
function log(msg) {
  logs.push({ t: Date.now(), msg });
  if (logs.length > 100) logs.shift();
  sendAll('log', logs[logs.length - 1]);
}
link.on('log', log);
link.on('status', (s) => {
  log(`Link: ${s.state}${s.source ? ` (${s.source})` : ''} - ${s.message}`);
  broadcast();
});

// ---- SSE ----
const clients = new Set();
function state() {
  const snap = engine.snapshot();
  if (!snap.ranking.find((r) => r.id === director.featuredId)) director.featuredId = snap.ranking[0]?.id ?? null;
  const inst = link.status.state === 'linked' && link.current?.name === 'replay' ? link.current.instance : null;
  const gameClock = { connected: Date.now() - clock.at < 3000, t: clock.t, running: clock.running };
  return { engine: snap, link: link.status, settings: settings.value, featuredId: director.featuredId, replay: inst ? inst.status() : null, gameClock };
}
function sendAll(event, data) {
  const payload = `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
  for (const res of clients) res.write(payload);
}
let pending = null;
function broadcast() {
  if (pending) return;
  pending = setTimeout(() => {
    pending = null;
    sendAll('state', state());
  }, 50); // coalesce to <= 20 updates/sec
}
engine.on('change', broadcast);

// ---- HTTP ----
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json' };

function readBody(req) {
  return new Promise((resolve, reject) => {
    let raw = '';
    req.on('data', (c) => {
      raw += c;
      if (raw.length > 50e6) reject(new Error('Body too large'));
    });
    req.on('end', () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        reject(new Error('Invalid JSON'));
      }
    });
  });
}
function json(res, code, data) {
  res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
  res.end(JSON.stringify(data));
}

const api = {
  'GET /api/state': () => state(),
  'POST /api/link': async (b) => link.start(b.source || 'demo'),
  'POST /api/unlink': async () => link.stop(),
  'POST /api/feature': (b) => (pickFeatured(String(b.id)), { ok: true }),
  'POST /api/feature/step': (b) => {
    const rk = engine.snapshot().ranking;
    if (!rk.length) return { ok: false };
    const i = Math.max(0, rk.findIndex((r) => r.id === director.featuredId));
    pickFeatured(rk[(i + (b.dir < 0 ? -1 : 1) + rk.length) % rk.length].id);
    return { ok: true };
  },
  'POST /api/settings': (b) => (settings.update(b), broadcast(), settings.value),
  'POST /api/label': (b) => {
    const key = String(b.key || '').trim();
    if (!key) throw httpError(400, 'Missing key');
    settings.update({ labels: { ...settings.value.labels, [key]: String(b.text ?? '') } });
    broadcast();
    return { ok: true, labels: settings.value.labels };
  },
  'POST /api/settings/reset': () => (settings.reset(), broadcast(), settings.value),
  'POST /api/manual': (b) => manual(b),
  'POST /api/replay': async (b) => {
    const r = await replay();
    switch (b.action) {
      case 'load':
        if (b.json) return r.load(typeof b.json === 'string' ? JSON.parse(b.json) : b.json, String(b.name || 'race.json'));
        throw httpError(400, 'No file content');
      case 'play': r.play(); break;
      case 'pause': r.pause(); break;
      case 'toggle': (r.status().playing ? r.pause() : r.play()); break;
      case 'restart': r.restart(); break;
      case 'go': r.go(); break;
      case 'seek': r.seek(b.value); break;
      case 'nudge': r.nudge(b.value); break;
      case 'speed': r.setSpeed(b.value); break;
      case 'watch':
        settings.update({ replayFolder: String(b.dir || ''), replayAutoPlay: !!b.autoPlay });
        r.setWatch(settings.value.replayFolder, settings.value.replayAutoPlay);
        break;
      default:
        throw httpError(400, `Unknown replay action "${b.action}"`);
    }
    return r.status();
  },
  // Hachimi plugin: { t, running } while a race plays; {} just asks for status.
  'GET /api/clock': () => clockStatus(),
  'GET /api/overlay': () => overlayState(),
  'POST /api/clock': async (b) => {
    if (Number.isFinite(b.t)) {
      const wasConnected = Date.now() - clock.at < 3000;
      Object.assign(clock, { at: Date.now(), t: b.t, running: !!b.running });
      if (!wasConnected) log('Game clock connected (Hachimi plugin)');
      if (settings.value.clockSync) {
        const r = await replay();
        r.syncClock(b.t, !!b.running);
      }
      broadcast();
    }
    return clockStatus();
  },
  'POST /api/ingest': (b) => {
    if (link.status.state !== 'linked' || link.status.source !== 'external') throw httpError(409, 'Link the "external" source first');
    return manual(b);
  },
};

function manual(b) {
  switch (b.action) {
    case 'race':
      engine.startRace(b.race || {}, b.runners || []);
      return { ok: true };
    case 'frame':
      engine.ingestFrame(b.frame || b);
      return { ok: true };
    case 'finish':
      return { ok: engine.markFinished(b.id) };
    case 'undo':
      return { ok: engine.undoLastFinish() };
    case 'order':
      engine.setRunningOrder(b.ids || []);
      return { ok: true };
    case 'skill':
      engine.setSkill(b.id, b.skill);
      return { ok: true };
    default:
      throw httpError(400, `Unknown action "${b.action}"`);
  }
}
function httpError(status, message) {
  return Object.assign(new Error(message), { status });
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, `http://${HOST}`);
  // Only accept requests addressed to localhost (blocks DNS-rebinding pages).
  const host = (req.headers.host || '').split(':')[0];
  if (!['127.0.0.1', 'localhost'].includes(host)) return json(res, 403, { error: 'localhost only' });

  if (url.pathname === '/events') {
    res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive' });
    res.write(`retry: 1000\nevent: state\ndata: ${JSON.stringify(state())}\n\n`);
    res.write(`event: logs\ndata: ${JSON.stringify(logs)}\n\n`);
    clients.add(res);
    const ping = setInterval(() => res.write(': ping\n\n'), 15000);
    req.on('close', () => {
      clearInterval(ping);
      clients.delete(res);
    });
    return;
  }

  const handler = api[`${req.method} ${url.pathname}`];
  if (handler) {
    try {
      if (req.method === 'POST' && !String(req.headers['content-type']).includes('application/json')) {
        throw httpError(415, 'Send JSON');
      }
      const body = req.method === 'POST' ? await readBody(req) : {};
      return json(res, 200, await handler(body));
    } catch (err) {
      return json(res, err.status || 400, { error: err.message });
    }
  }

  let file = url.pathname === '/' ? '/control.html' : url.pathname === '/broadcast' ? '/broadcast.html' : url.pathname;
  const full = path.normalize(path.join(PUBLIC, file));
  if (!full.startsWith(PUBLIC)) return json(res, 404, { error: 'not found' });
  fs.readFile(full, (err, data) => {
    if (err) return json(res, 404, { error: 'not found' });
    res.writeHead(200, { 'Content-Type': MIME[path.extname(full)] || 'application/octet-stream', 'Cache-Control': 'no-store' });
    res.end(data);
  });
});

if (require.main === module) {
  server.listen(PORT, HOST, () => {
    // ready to go: if a race folder is set, start watching it straight away

    console.log(`🐰 BunnyCast is hopping!`);
    console.log(`   Control room: http://${HOST}:${PORT}/`);
    console.log(`   OBS overlay:  http://${HOST}:${PORT}/broadcast  (1920x1080)`);
    if (settings.value.replayFolder && fs.existsSync(settings.value.replayFolder)) {
      link.start('replay');
      console.log(`   Watching:     ${settings.value.replayFolder}`);
    }
  });
}

module.exports = { server, engine, link, settings };

'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');

/** Where J's race exporter saves files, if it exists on this PC. */
function defaultReplayFolder() {
  const home = os.homedir();
  for (const docs of [path.join(home, 'Documents'), path.join(home, 'OneDrive', 'Documents')]) {
    const dir = path.join(docs, 'Saved races');
    try {
      if (fs.statSync(dir).isDirectory()) return dir;
    } catch {}
  }
  return '';
}

const DEFAULTS = {
  side: 'left', // left | right (standings)
  density: 'comfy', // comfy | compact
  scale: 100, // 70-130
  standingsY: 50, // standings height: 0 top, 50 centred above the tracker, 100 bottom
  opacity: 72, // 40-100 panel opacity
  accent: '#ff6fae',
  modules: {
    ranking: true, // standings
    tracker: true, // race tracker strip
    raceInfo: true, // race name + distance to go, left of the tracker
    subline: true, // player · club (or your label) under each name
    changes: true, // ▲▼ places gained/lost since the start
  },
  labels: {}, // player (or uma) name -> their team, e.g. "Team 1"
  teams: [], // the tournament's teams in order (sets their colours); from the Hachimi plugin
  replayFolder: defaultReplayFolder(),
  replayAutoPlay: false,
  overlayVisible: true, // show/hide the whole OBS overlay (Hachimi menu button)
  inGameOverlay: true, // Hachimi plugin draws the overlay inside the game window
  clockSync: true, // follow the game's race clock from the Hachimi plugin
};

class Settings {
  constructor(file) {
    this.file = file;
    this.value = structuredClone(DEFAULTS);
    try {
      const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
      this.value = merge(this.value, saved);
    } catch {}
  }
  update(patch) {
    this.value = sanitize(merge(this.value, patch || {}));
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify(this.value, null, 2));
    return this.value;
  }
  reset() {
    return this.update(structuredClone(DEFAULTS));
  }
}

function merge(base, patch) {
  const out = { ...base };
  for (const [k, v] of Object.entries(patch)) {
    out[k] = v && typeof v === 'object' && !Array.isArray(v) && k !== 'labels' ? { ...(base[k] || {}), ...v } : v;
  }
  return out;
}

function sanitize(s) {
  const clamp = (n, lo, hi, d) => (Number.isFinite(+n) ? Math.min(hi, Math.max(lo, +n)) : d);
  const labels = {};
  for (const [k, v] of Object.entries(s.labels || {}).slice(0, 300)) {
    const text = String(v ?? '').trim().slice(0, 40);
    if (text) labels[String(k).slice(0, 80)] = text;
  }
  return {
    side: s.side === 'right' ? 'right' : 'left',
    density: s.density === 'compact' ? 'compact' : 'comfy',
    scale: clamp(s.scale, 70, 130, 100),
    standingsY: clamp(s.standingsY, 0, 100, 50),
    opacity: clamp(s.opacity, 40, 100, 72),
    accent: /^#[0-9a-f]{6}$/i.test(s.accent) ? s.accent : DEFAULTS.accent,
    modules: Object.fromEntries(Object.keys(DEFAULTS.modules).map((k) => [k, s.modules?.[k] !== false])),
    labels,
    teams: Array.isArray(s.teams) ? s.teams.slice(0, 50).map((t) => String(t ?? '').trim().slice(0, 40)).filter(Boolean) : [],
    replayFolder: typeof s.replayFolder === 'string' ? s.replayFolder.slice(0, 500) : '',
    replayAutoPlay: !!s.replayAutoPlay,
    overlayVisible: s.overlayVisible !== false,
    inGameOverlay: s.inGameOverlay !== false,
    clockSync: s.clockSync !== false,
  };
}

module.exports = { Settings, DEFAULTS };

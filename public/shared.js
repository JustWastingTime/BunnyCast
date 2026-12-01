// Shared client helpers for BunnyCast pages.
// One EventSource per page, created once. The browser reconnects it on its
// own, and every 'state' message is a full snapshot, so a reconnect can never
// leave the page with stale or doubled-up state.
window.Bunny = (() => {
  const handlers = { state: [], log: [], logs: [], connection: [] };
  let es = null;

  function connect() {
    if (es) return; // never open a second stream
    es = new EventSource('/events');
    es.addEventListener('open', () => fire('connection', true));
    es.addEventListener('error', () => fire('connection', false));
    for (const ev of ['state', 'log', 'logs']) {
      es.addEventListener(ev, (m) => fire(ev, JSON.parse(m.data)));
    }
  }
  function on(ev, fn) {
    handlers[ev].push(fn);
  }
  function fire(ev, data) {
    for (const fn of handlers[ev]) {
      try {
        fn(data);
      } catch (e) {
        console.error(e);
      }
    }
  }
  async function post(url, body = {}) {
    const res = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || res.statusText);
    return data;
  }
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const PASTELS = ['#ff9ec7', '#a5d8ff', '#b9f3c6', '#ffd59e', '#d6b8ff', '#ffb3a7', '#9ee9e4', '#fff19e', '#ffc4e1', '#c3d1ff', '#d4f7a8', '#f7c6ff', '#ffcf9e', '#a8e6ff', '#e0c3fc', '#ffe0a3', '#b8f2e6', '#ffadad'];
  // bracket (waku) colours from real racing, in pastel: white, black, red, blue, yellow, green, orange, pink
  const FRAME = ['#ffffff', '#b9b3c4', '#ff9a9a', '#9ec5ff', '#ffe98a', '#a8e6b0', '#ffc48a', '#ffb3d9'];
  const colorFor = (r) => r.color || (r.frame >= 1 && r.frame <= 8 ? FRAME[r.frame - 1] : PASTELS[(Number(r.gate) - 1 + PASTELS.length) % PASTELS.length]);
  // real bracket (waku) colours: white, black, red, blue, yellow, green, orange, pink
  const WAKU = [['#f4f4f4', '#111'], ['#1b1b1f', '#fff'], ['#e2392f', '#fff'], ['#2f6fe0', '#fff'], ['#f5cf1f', '#111'], ['#2c9e4d', '#fff'], ['#f08424', '#fff'], ['#f06aa8', '#fff']];
  function numStyle(r) {
    let bg, fg;
    if (r.frame >= 1 && r.frame <= 8) [bg, fg] = WAKU[r.frame - 1];
    else {
      bg = colorFor(r);
      fg = '#111';
    }
    return `background:${bg};color:${fg}`;
  }
  /** Second line under a name: "Player - Team 3" if you gave them a note, otherwise "player · club". */
  function labelKey(r) {
    return r.trainer || r.name;
  }
  /** Each team its own colour: "Team 3" (any number) is always colour 3; other notes are hashed. Same as the in-game overlay. */
  const TEAM_COLORS = ['#4ea8ff', '#ff6b6b', '#ffd166', '#5ee096', '#c084fc', '#ff9f43', '#2dd4bf', '#f472b6'];
  function teamColor(note, teams = []) {
    const at = teams.indexOf(note.trim());
    if (at >= 0) return TEAM_COLORS[at % TEAM_COLORS.length];
    const m = /\d+/.exec(note);
    let i = m && Number(m[0]) > 0 ? Number(m[0]) - 1 : null;
    if (i == null) {
      let h = 7;
      for (const b of new TextEncoder().encode(note.trim().toLowerCase())) h = (Math.imul(h, 31) + b) >>> 0;
      i = h;
    }
    return TEAM_COLORS[i % TEAM_COLORS.length];
  }
  function subline(r, labels = {}, teams = []) {
    const label = labels[labelKey(r)];
    if (label) return { text: label, label: true, prefix: r.trainer || '', color: teamColor(label, teams) };
    const text = [r.trainer, r.club].filter(Boolean).join(' · ');
    return text ? { text, label: false } : null;
  }
  const ordinal = (n) => n + (['th', 'st', 'nd', 'rd'][(n % 100 >> 3) ^ 1 && n % 10] || 'th');
  const BUNNY = `<svg viewBox="0 0 64 64" aria-hidden="true"><g fill="#fff" stroke="#e86aa6" stroke-width="2.5" stroke-linejoin="round"><path d="M20 30C14 18 14 4 20 3s8 13 7 25z"/><path d="M44 30c6-12 6-26 0-27s-8 13-7 25z"/><ellipse cx="32" cy="42" rx="20" ry="17"/></g><path d="M20 30c-3-8-3-20 0-22M44 30c3-8 3-20 0-22" stroke="#ffb6d5" stroke-width="3" fill="none" stroke-linecap="round"/><circle cx="25" cy="40" r="2.6" fill="#5a3b4d"/><circle cx="39" cy="40" r="2.6" fill="#5a3b4d"/><ellipse cx="20" cy="47" rx="3.5" ry="2.2" fill="#ffb6d5"/><ellipse cx="44" cy="47" rx="3.5" ry="2.2" fill="#ffb6d5"/><path d="M29 46q3 3 6 0" stroke="#5a3b4d" stroke-width="2" fill="none" stroke-linecap="round"/></svg>`;
  return { connect, on, post, esc, colorFor, numStyle, subline, labelKey, teamColor, ordinal, BUNNY };
})();

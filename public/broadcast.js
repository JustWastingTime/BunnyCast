(() => {
  const { esc, numStyle, subline } = Bunny;
  const $ = (id) => document.getElementById(id);
  const rowEls = new Map();
  const dotEls = new Map();
  const markEls = new Map();
  let raceId = null;
  let latest = null; // last state from the server
  let receivedAt = 0;

  // ---------- settings ----------
  function applySettings(s) {
    const root = document.documentElement;
    root.style.setProperty('--accent', s.accent);
    root.style.setProperty('--panel-a', String(s.opacity / 100));
    document.body.className = [s.side === 'right' ? 'side-right' : '', s.density === 'compact' ? 'compact' : '', s.modules.raceInfo ? '' : 'no-info', s.overlayVisible === false ? 'overlay-off' : ''].join(' ');
    $('stage').style.transform = `scale(${s.scale / 100})`;
  }

  // ---------- standings ----------
  // vertical place: 0 = top, 50 = centred in the space above the tracker, 100 = just above it
  function placeStandings(s) {
    const el = $('standings');
    const h = el.offsetHeight;
    const top = 24;
    const bottom = s.modules.tracker ? 1080 - 20 - 180 - 24 : 1080 - 24;
    const pct = (s.standingsY ?? 50) / 100;
    el.style.top = `${Math.max(top, top + Math.max(0, bottom - top - h) * pct)}px`;
  }
  // position changes: only while racing, shown for a moment after each change
  const MOVE_SHOW = 2500;
  const SETTLE_T = 5; // race seconds after the gates open before arrows start
  const lastRank = new Map();
  const moves = new Map(); // id -> { net, at }
  function trackMoves(e) {
    const now = performance.now();
    // not during the break: the field sorts itself out from gate order first
    const settled = e.phase === 'running' && (e.clock ?? 0) >= SETTLE_T;
    if (!settled) moves.clear();
    for (const r of e.ranking) {
      const prev = lastRank.get(r.id);
      if (settled && !r.finished && prev != null && prev !== r.rank) {
        const m = moves.get(r.id);
        const net = (m && now - m.at < MOVE_SHOW ? m.net : 0) + (prev - r.rank);
        moves.set(r.id, { net, at: now });
      }
      if (r.finished) moves.delete(r.id);
      lastRank.set(r.id, r.rank);
    }
  }
  function moveOf(id) {
    const m = moves.get(id);
    if (!m || !m.net) return null;
    const age = performance.now() - m.at;
    return age < MOVE_SHOW ? { net: m.net } : null;
  }
  // re-render while an arrow is up, so it goes away on time even between updates
  setInterval(() => {
    if (moves.size && latest?.engine?.race) renderStandings(latest.engine, latest.settings);
  }, 200);

  const slotEls = [];
  function renderStandings(e, s) {
    const rowH = parseFloat(getComputedStyle(document.body).getPropertyValue('--row-h')) || 40;
    const live = new Set();
    e.ranking.forEach((r, i) => {
      live.add(r.id);
      let li = rowEls.get(r.id);
      if (!li) {
        li = document.createElement('li');
        li.style.transform = `translateY(${i * rowH}px)`;
        $('rows').appendChild(li);
        rowEls.set(r.id, li);
      }
      const sub = s.modules.subline ? subline(r, s.labels, s.teams) : null;
      li.className = `row${r.finished ? ' done' : ''}${sub?.color ? ' team' : ''}`;
      if (li._team !== (sub?.color || '')) li.style.setProperty('--team', (li._team = sub?.color || '') || null);
      // the place number stays in its slot; only the runner slides past it
      let slot = slotEls[i];
      if (!slot) {
        slot = slotEls[i] = document.createElement('li');
        $('rows').prepend(slot);
      }
      slot.className = `slot${r.finished ? ' done' : ''}`;
      slot.textContent = r.finished ? r.finishPlace : r.rank;
      slot.style.transform = `translateY(${i * rowH}px)`;
      const html = `<span class="rank"></span>
        <span class="num" style="${numStyle(r)}">${r.gate}</span>
        <span class="who"><span class="n">${esc(r.name)}</span>${sub ? `<span class="t">${sub.prefix ? `${esc(sub.prefix)} ` : ''}${sub.label ? `<span class="label">${esc(sub.text)}</span>` : esc(sub.text)}</span>` : ''}</span>
        ${s.modules.changes ? ((mv) => `<span class="chg${mv ? (mv.net > 0 ? ' up show' : ' down show') : ''}">${mv ? `${mv.net > 0 ? '▲' : '▼'}${Math.abs(mv.net)}` : ''}</span>`)(moveOf(r.id)) : ''}
        ${r.finished ? '<span class="fin"></span>' : ''}`;
      if (li._html !== html) {
        li.innerHTML = html;
        li._html = html;
      }
      li.style.transform = `translateY(${i * rowH}px)`;
    });
    for (const [id, li] of rowEls) if (!live.has(id)) (li.remove(), rowEls.delete(id));
    while (slotEls.length > e.ranking.length) slotEls.pop().remove();
    $('rows').style.height = `${e.ranking.length * rowH + 8}px`;
    placeStandings(s);
    $('stPhase').textContent = { gate: 'Ready', running: 'Live', finished: 'Final' }[e.phase] || '';
    $('stPhase').className = `phase${e.phase === 'running' ? ' live' : ''}`;
  }

  // ---------- tracker ----------
  // The visible window follows the pack: it always spans from the last runner to the
  // leader (plus padding), never narrower than MIN_SPAN metres, and eases between sizes
  // so the zoom feels like a camera, not a jump.
  const MIN_SPAN = 40;
  const view = { from: 0, to: MIN_SPAN, ready: false };

  // ---- smooth motion ----
  // Updates reach the page up to 20 times a second, at uneven intervals. Instead of
  // jumping to each one (or guessing ahead and snapping back), the tracker plays a
  // smooth race clock a little behind the newest update and interpolates every runner
  // between the two updates around it. Corrections to that clock (sync nudges, game
  // clock snaps) are eased in, so nothing ever teleports unless the race jumps by >1s.
  const DELAY = 0.12; // seconds behind the newest update
  let snaps = []; // [{ t, at, pos: Map(id -> { d, lane }) }]
  let renderT = null;
  let lastFrame = 0;

  function pushSnapshot(e) {
    if (!e.race) return;
    const t = Number(e.clock) || 0;
    const last = snaps[snaps.length - 1];
    if (last && t < last.t - 0.001) {
      // race went backwards (restart / seek): start over from here
      snaps = [];
      renderT = null;
    }
    if (last && Math.abs(t - last.t) < 0.0005) {
      last.at = performance.now(); // same instant again (paused / finished)
      return;
    }
    const pos = new Map();
    for (const r of e.ranking) pos.set(r.id, { d: r.trackDistance ?? r.distance, lane: r.lane });
    snaps.push({ t, at: performance.now(), pos });
    while (snaps.length > 60) snaps.shift();
  }

  function advanceClock(now) {
    const dt = lastFrame ? Math.min(0.1, (now - lastFrame) / 1000) : 0;
    lastFrame = now;
    if (!snaps.length) return null;
    const newest = snaps[snaps.length - 1];
    // where the race is now, by the server's clock, assuming it's still running
    const running = latest.engine.phase === 'running' && performance.now() - newest.at < 400;
    const target = Math.max(snaps[0].t, newest.t - DELAY + (running ? (performance.now() - newest.at) / 1000 : 0));
    if (renderT == null || Math.abs(target - renderT) > 1) renderT = target;
    else {
      renderT += running ? dt : 0;
      renderT += (target - renderT) * (1 - Math.exp(-dt * 4)); // ease toward the true clock
    }
    return Math.min(renderT, newest.t);
  }

  function positionsAt(t) {
    let i = snaps.length - 1;
    while (i > 0 && snaps[i - 1].t >= t) i--;
    const b = snaps[i];
    const a = snaps[Math.max(0, i - 1)];
    const k = b.t > a.t ? Math.min(1, Math.max(0, (t - a.t) / (b.t - a.t))) : 1;
    return (id, r) => {
      const pa = a.pos.get(id), pb = b.pos.get(id);
      if (!pa || !pb) return { d: r.trackDistance ?? r.distance, lane: r.lane };
      const lane = pa.lane == null || pb.lane == null ? pb.lane : pa.lane + (pb.lane - pa.lane) * k;
      return { d: pa.d + (pb.d - pa.d) * k, lane };
    };
  }
  let laneScale = 0.3;

  const PAST_GOAL = 4; // metres past the line where finished runners stay
  function niceStep(span) {
    for (const st of [5, 10, 25, 50, 100, 200, 400]) if (span / st <= 6) return st;
    return 800;
  }

  function renderTracker(now) {
    requestAnimationFrame(renderTracker);
    if (!latest || !latest.engine.race || $('tracker').classList.contains('hidden')) return;
    const e = latest.engine;
    const s = latest.settings;
    const D = e.race.distance;
    const frameDt = view.lastNow ? Math.min(0.1, (now - view.lastNow) / 1000) : 0;
    view.lastNow = now;
    const t = advanceClock(now);
    const at = t == null ? null : positionsAt(t);
    const ds = e.ranking.map((r) => {
      const p = at ? at(r.id, r) : { d: r.trackDistance ?? r.distance, lane: r.lane };
      // past the goal, runners pull up just after the line (the camera doesn't follow them off)
      return { r, d: r.finished ? Math.min(p.d, D + PAST_GOAL) : Math.min(p.d, D - 0.01), lane: p.lane };
    });
    let lo = Math.min(...ds.map((x) => x.d));
    let hi = Math.max(...ds.map((x) => x.d));
    if (ds.some((x) => x.r.finished)) {
      // keep the finish line in shot while they cross it
      lo = Math.min(lo, D);
      hi = Math.max(hi, D);
    }
    // the leader runs at 80% of the width with the field behind, so they come in from the left and move right
    const span = Math.max(MIN_SPAN, (hi - lo) / 0.75);
    // a touch of room ahead of the leader; the start line stays at the left edge, so the field starts there
    // and the goal line never goes further left than near the right edge
    // the start line stays pinned left until the field leaves it; the goal comes in
    // from the right and then stays at 80% of the width, whatever the zoom does
    const pin = (m, sp) => Math.min(Math.max(m, sp * (0.5 - 0.03)), D - sp * (0.8 - 0.5));
    const mid = pin(hi - span * 0.3, span);
    const target = { from: mid - span / 2, to: mid + span / 2 };
    if (!view.ready) Object.assign(view, target, { ready: true });
    // ease like a camera: frame-rate independent, and the span changes slower than the pan
    const kPan = 1 - Math.exp(-frameDt * 5);
    const kZoom = 1 - Math.exp(-frameDt * 1.5);
    const tMid = (target.from + target.to) / 2, tSpan = target.to - target.from;
    // move with the pack (no lag at race speed), then ease out what's left
    const follow = view.lastTMid != null && Math.abs(tMid - view.lastTMid) < 20 ? tMid - view.lastTMid : 0;
    view.lastTMid = tMid;
    const curMid = (view.from + view.to) / 2 + follow, curSpan = view.to - view.from;
    const nMid = curMid + (tMid - curMid) * kPan;
    const nSpan = curSpan + (tSpan - curSpan) * kZoom;
    const pMid = pin(nMid, nSpan);
    view.from = pMid - nSpan / 2;
    view.to = pMid + nSpan / 2;

    const w = $('track').clientWidth;
    const h = $('track').clientHeight;
    const x = (d) => ((d - view.from) / (view.to - view.from)) * w;

    // distance-to-go markers: reuse one element per marker, only move it
    const step = niceStep(view.to - view.from);
    const want = [];
    for (let m = Math.ceil(view.from / step) * step; m <= view.to; m += step) if (m >= 0 && m <= D) want.push(m);
    if (D > view.from && D < view.to && !want.includes(D)) want.push(D);
    const keep = new Set();
    for (const m of want) {
      const key = `${step}:${m}`;
      keep.add(key);
      let el = markEls.get(key);
      if (!el) {
        el = document.createElement('div');
        el.className = `mark${m === D ? ' goal' : ''}`;
        el.innerHTML = `<span>${m === D ? 'GOAL' : D - m}</span>`;
        el.style.left = '0px';
        $('marks').appendChild(el);
        markEls.set(key, el);
      }
      el.style.transform = `translate3d(${x(m).toFixed(2)}px, 0, 0)`;
    }
    for (const [key, el] of markEls) if (!keep.has(key)) (el.remove(), markEls.delete(key));

    // lanes: fill the strip with however wide the field is spread right now
    const wide = Math.max(0.3, ...ds.map((x) => x.lane ?? 0)) * 1.08;
    laneScale += (wide - laneScale) * (1 - Math.exp(-frameDt * 1.5));
    const leadId = e.ranking[0]?.id;
    const top = 36, bottom = h - 34;
    // draw back-markers first so leaders sit on top
    [...ds].sort((a, b) => a.d - b.d).forEach(({ r, d, lane: ln }, z) => {
      let el = dotEls.get(r.id);
      if (!el) {
        el = document.createElement('div');
        $('dots').appendChild(el);
        dotEls.set(r.id, el);
      }
      // team members wear their team colour; otherwise the leader gets the accent ring
      const team = s?.modules?.subline !== false ? subline(r, s?.labels, s?.teams)?.color : null;
      const cls = `dot num${r.finished ? ' done' : ''}${team ? ' team' : r.id === leadId ? ' lead' : ''}`;
      if (el.className !== cls) el.className = cls;
      if (el.textContent !== String(r.gate)) el.textContent = r.gate;
      const st = numStyle(r) + (team ? `;--team:${team}` : '');
      if (el._st !== st) {
        el.setAttribute('style', st);
        el._st = st;
      }
      const lane = ln == null ? (Number(r.gate) % 6) / 6 : Math.min(1, ln / laneScale);
      el.style.transform = `translate3d(${x(d).toFixed(2)}px, ${(top + lane * (bottom - top)).toFixed(2)}px, 0)`;
      el.style.zIndex = z;
    });
    for (const [id, el] of dotEls) if (!e.ranking.find((r) => r.id === id)) (el.remove(), dotEls.delete(id));

    const lead = ds.find((x) => x.r.id === leadId);
    $('toGo').textContent = Math.max(0, Math.ceil(D - (lead ? lead.d : 0)));
  }

  Bunny.on('state', (st) => {
    const { engine: e, settings: s } = st;
    latest = st;
    receivedAt = performance.now();
    applySettings(s);
    const hasRace = !!e.race;
    if (hasRace && e.race.id !== raceId) {
      raceId = e.race.id;
      lastRank.clear();
      moves.clear();
      rowEls.forEach((li) => li.remove());
      rowEls.clear();
      dotEls.forEach((el) => el.remove());
      dotEls.clear();
      markEls.forEach((el) => el.remove());
      markEls.clear();
      view.ready = false;
      view.lastTMid = null;
      snaps = [];
      renderT = null;
    }
    pushSnapshot(e);
    trackMoves(e);
    // hidden in the lineup, fades in when the gates open
    $('stage').classList.toggle('pre', !hasRace || (e.phase !== 'running' && e.phase !== 'finished'));
    $('standings').classList.toggle('hidden', !(hasRace && s.modules.ranking));
    $('tracker').classList.toggle('hidden', !(hasRace && s.modules.tracker));
    if (!hasRace) return;
    $('infoRace').textContent = e.race.name;
    $('infoMeta').textContent = [e.race.track, `${e.race.distance}m`, e.race.ground].filter(Boolean).join(' · ');
    renderStandings(e, s);
  });

  requestAnimationFrame(renderTracker);
  Bunny.connect();
})();

// Control room. Every listener here is attached exactly ONCE at page load.
// Rendering only swaps content and toggles disabled flags; it never adds
// listeners, so relinking (or the event stream reconnecting) can't create
// doubled or dead buttons. Runner rows use one delegated click handler.
(() => {
  const { esc, numStyle, labelKey, post } = Bunny;
  const $ = (id) => document.getElementById(id);
  let st = null;
  let busy = false; // a link/unlink request is in flight
  let settingsDirty = false;

  $('obsUrl').textContent = `${location.origin}/broadcast`;

  function toast(msg) {
    const t = $('toast');
    t.textContent = msg;
    t.classList.remove('hidden');
    clearTimeout(t._h);
    t._h = setTimeout(() => t.classList.add('hidden'), 2500);
  }

  async function act(fn, label) {
    try {
      return await fn();
    } catch (e) {
      toast(`${label}: ${e.message}`);
    }
  }

  // ---- link buttons ----
  async function linkAction(fn) {
    if (busy) return;
    busy = true;
    renderLink();
    try {
      await fn();
    } catch (e) {
      toast(e.message);
    } finally {
      busy = false; // always release, even on failure
      renderLink();
    }
  }
  $('linkBtn').addEventListener('click', () => linkAction(() => post('/api/link', { source: $('source').value })));
  $('unlinkBtn').addEventListener('click', () => linkAction(() => post('/api/unlink')));
  $('copyBtn').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText($('obsUrl').textContent);
      toast('Copied');
    } catch {
      toast('Select the URL and copy it by hand');
    }
  });

  function renderLink() {
    const l = st?.link || { state: 'idle', message: 'Not linked' };
    $('linkStatus').className = `status ${l.state}`;
    $('linkText').textContent = l.source && l.state !== 'idle' ? `${l.message} · ${l.source}` : l.message;
    const linked = l.state === 'linked';
    const sameSource = linked && l.source === $('source').value;
    $('linkBtn').disabled = busy || sameSource;
    $('linkBtn').textContent = linked && !sameSource ? 'Switch source' : 'Start race link';
    $('unlinkBtn').disabled = busy || l.state === 'idle';
    document.body.classList.toggle('manual', linked && (l.source === 'manual' || l.source === 'external'));
  }
  $('source').addEventListener('change', () => {
    renderLink();
    if (st) renderReplay();
  });

  // ---- replay (race JSON files) ----
  const replayPost = (body, label) => act(() => post('/api/replay', body), label);
  async function loadFile(file) {
    if (!file) return;
    if (!/\.json$/i.test(file.name)) return toast('Pick a .json race file');
    $('rFile').textContent = `Loading ${file.name}…`;
    const text = await file.text();
    const ok = await replayPost({ action: 'load', name: file.name, json: text }, 'Load');
    if (ok) toast(`Loaded ${file.name}. Tap Gates open when the race starts`);
    else $('rFile').textContent = 'No file loaded';
  }
  $('fileInput').addEventListener('change', (ev) => {
    loadFile(ev.target.files[0]);
    ev.target.value = ''; // allow loading the same file again
  });
  const drop = $('drop');
  drop.addEventListener('dragover', (ev) => {
    ev.preventDefault();
    drop.classList.add('over');
  });
  drop.addEventListener('dragleave', () => drop.classList.remove('over'));
  drop.addEventListener('drop', (ev) => {
    ev.preventDefault();
    drop.classList.remove('over');
    loadFile(ev.dataTransfer.files[0]);
  });
  $('rPlay').addEventListener('click', () => replayPost({ action: st?.replay?.playing ? 'pause' : 'play' }, 'Play'));
  $('rGo').addEventListener('click', () => replayPost({ action: 'go' }, 'Go'));
  document.querySelector('.nudge').addEventListener('click', (ev) => {
    const b = ev.target.closest('[data-nudge]');
    if (b) replayPost({ action: 'nudge', value: +b.dataset.nudge }, 'Nudge');
  });
  $('rRestart').addEventListener('click', () => replayPost({ action: 'restart' }, 'Restart'));
  $('rSpeed').addEventListener('change', () => replayPost({ action: 'speed', value: +$('rSpeed').value }, 'Speed'));
  $('rWatch').addEventListener('click', async () => {
    if (await replayPost({ action: 'watch', dir: $('rDir').value, autoPlay: $('rAuto').checked }, 'Watch folder')) {
      toast($('rDir').value.trim() ? 'Watching for new race files' : 'Stopped watching');
    }
  });
  let replayFormFilled = false;
  function renderReplay() {
    const r = st.replay;
    const on = $('source').value === 'replay' || st.link.source === 'replay';
    document.body.classList.toggle('replay', on);
    if (!replayFormFilled && st.settings) {
      $('rDir').value = st.settings.replayFolder || '';
      $('rAuto').checked = !!st.settings.replayAutoPlay;
      replayFormFilled = true;
    }
    const loaded = !!r?.loaded;
    $('rFile').textContent = loaded ? r.file : 'No file loaded';
    $('rTime').textContent = `${(r?.time || 0).toFixed(1)} / ${(r?.duration || 0).toFixed(1)}s`;
    $('rBar').style.width = loaded && r.duration ? `${Math.min(100, (r.time / r.duration) * 100)}%` : '0%';
    $('rPlay').textContent = r?.playing ? 'Pause' : 'Play';
    $('rPlay').disabled = !loaded;
    $('rRestart').disabled = !loaded;
    $('rGo').disabled = !loaded;
    document.querySelectorAll('[data-nudge]').forEach((b) => (b.disabled = !loaded));
    if (r && document.activeElement !== $('rSpeed')) $('rSpeed').value = String(r.speed);
    const g = st.gameClock || {};
    $('gClock').textContent = g.connected
      ? `Game clock: ${g.t.toFixed(1)}s ${g.running ? '(racing)' : '(stopped)'} · from the Hachimi plugin`
      : 'Game clock: not connected (install the BunnyCast Hachimi plugin for automatic sync)';
    $('gSync').checked = st.settings?.clockSync !== false;
    $('gShow').checked = st.settings?.overlayVisible !== false;
    $('gGame').checked = st.settings?.inGameOverlay !== false;
  }
  $('gSync').addEventListener('change', () => act(() => post('/api/settings', { clockSync: $('gSync').checked }), 'Clock sync'));
  $('gGame').addEventListener('change', () => act(() => post('/api/settings', { inGameOverlay: $('gGame').checked }), 'In-game overlay'));
  $('gShow').addEventListener('change', () => act(() => post('/api/settings', { overlayVisible: $('gShow').checked }), 'Overlay'));

  // ---- runners (single delegated handler) ----
  $('runnerList').addEventListener('click', (ev) => {
    const li = ev.target.closest('[data-id]');
    if (!li) return;
    const id = li.dataset.id;
    const btn = ev.target.closest('button[data-act]');
    if (btn) {
      ev.stopPropagation();
      const a = btn.dataset.act;
      if (a === 'finish') act(() => post('/api/manual', { action: 'finish', id }), 'Finish');
      if (a === 'up' || a === 'down') moveRunner(id, a === 'up' ? -1 : 1);
    }
  });

  function moveRunner(id, dir) {
    const running = st.engine.ranking.filter((r) => !r.finished).map((r) => r.id);
    const i = running.indexOf(id);
    const j = i + dir;
    if (i < 0 || j < 0 || j >= running.length) return;
    [running[i], running[j]] = [running[j], running[i]];
    act(() => post('/api/manual', { action: 'order', ids: running }), 'Reorder');
  }

  $('undoBtn').addEventListener('click', () => act(() => post('/api/manual', { action: 'undo' }), 'Undo'));
  $('loadFieldBtn').addEventListener('click', () => $('fieldDialog').showModal());
  $('fieldDialog').addEventListener('close', () => {
    if ($('fieldDialog').returnValue !== 'ok') return;
    const f = $('fieldForm');
    const runners = f.runners.value
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean)
      .map((line, i) => {
        const [name, trainer] = line.split('|').map((x) => x.trim());
        return { id: `m${i + 1}`, name, trainer, gate: i + 1 };
      });
    if (!runners.length) return toast('Add at least one runner');
    act(() => post('/api/manual', { action: 'race', race: { name: f.name.value, distance: +f.distance.value || 2000 }, runners }), 'Load field');
  });

  document.addEventListener('keydown', (ev) => {
    if (ev.target.closest('input, select, textarea, dialog')) return;
    if (st?.replay?.loaded && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
      if (ev.key === 'g' || ev.key === 'G') return replayPost({ action: 'go' }, 'Go');
      if (ev.key === ',') return replayPost({ action: 'nudge', value: -0.1 }, 'Nudge');
      if (ev.key === '.') return replayPost({ action: 'nudge', value: 0.1 }, 'Nudge');
    }
  });

  function renderRunners() {
    const e = st.engine;
    $('raceLabel').textContent = e.race ? `${e.race.name} · ${e.race.distance}m · ${e.phase}` : 'no race loaded yet';
    const manual = document.body.classList.contains('manual');
    const html = e.ranking
      .map((r) => {
        const pos = r.finished ? `${r.finishPlace}` : r.rank;
        const ctl = manual && !r.finished
          ? `<button class="mbtn" data-act="up" title="Move up">▲</button><button class="mbtn" data-act="down" title="Move down">▼</button><button class="mbtn primary" data-act="finish">Finish</button>`
          : r.finished ? '<span class="fin"></span>' : '';
        return `<li class="runner${r.finished ? ' done' : ''}" data-id="${esc(r.id)}">
          <span class="pos">${pos}</span><span class="num" style="${numStyle(r)}">${r.gate}</span>
          <span class="nm">${esc(r.name)}</span>${ctl}</li>`;
      })
      .join('');
    if ($('runnerList')._html !== html) {
      $('runnerList').innerHTML = html;
      $('runnerList')._html = html;
    }
  }

  // ---- labels (one row per player, rebuilt only when the race changes) ----
  let labelsRace = null;
  function renderLabels() {
    const e = st.engine;
    const id = e.race ? e.race.id : null;
    if (id === labelsRace) {
      // keep values in sync without touching the field being typed in
      $('labels').querySelectorAll('input[data-key]').forEach((inp) => {
        if (inp !== document.activeElement) inp.value = st.settings.labels[inp.dataset.key] || '';
      });
      return;
    }
    labelsRace = id;
    if (!e.race) {
      $('labels').innerHTML = '<p class="hint">Load a race to set labels.</p>';
      return;
    }
    const seen = new Set();
    const rows = [...e.ranking]
      .sort((a, b) => a.gate - b.gate)
      .filter((r) => !seen.has(labelKey(r)) && seen.add(labelKey(r)))
      .map((r) => {
        const key = labelKey(r);
        return `<label class="lab"><span class="num" style="${numStyle(r)}">${r.gate}</span>
          <span class="lab-who"><b>${esc(r.trainer || r.name)}</b><small>${esc(r.trainer ? [r.name, r.club].filter(Boolean).join(' · ') : '')}</small></span>
          <input data-key="${esc(key)}" maxlength="40" placeholder="e.g. Team 1" value="${esc(st.settings.labels[key] || '')}"></label>`;
      });
    $('labels').innerHTML = rows.join('');
  }
  $('labels').addEventListener('change', (ev) => {
    const inp = ev.target.closest('input[data-key]');
    if (inp) act(() => post('/api/label', { key: inp.dataset.key, text: inp.value }), 'Label');
  });
  $('labels').addEventListener('keydown', (ev) => {
    if (ev.key === 'Enter' && ev.target.matches('input[data-key]')) ev.target.blur();
  });

  // ---- settings form ----
  const form = $('settingsForm');
  function fillSettings(s) {
    if (settingsDirty) return; // don't clobber what the user is editing
    form.accent.value = s.accent;
    form.side.value = s.side;
    form.density.value = s.density;
    form.scale.value = s.scale;
    form.standingsY.value = s.standingsY ?? 50;
    form.opacity.value = s.opacity;
    for (const [k, v] of Object.entries(s.modules)) if (form[`m.${k}`]) form[`m.${k}`].checked = v;
    updateOutputs();
    document.documentElement.style.setProperty('--accent', s.accent);
  }
  function updateOutputs() {
    form.querySelectorAll('output').forEach((o) => (o.textContent = `${form[o.dataset.for].value}%`));
  }
  form.addEventListener('input', () => {
    settingsDirty = true;
    updateOutputs();
  });
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const modules = {};
    form.querySelectorAll('input[name^="m."]').forEach((c) => (modules[c.name.slice(2)] = c.checked));
    const body = {
      accent: form.accent.value, side: form.side.value, density: form.density.value,
      scale: +form.scale.value, standingsY: +form.standingsY.value, opacity: +form.opacity.value, modules,
    };
    const ok = await act(() => post('/api/settings', body), 'Save');
    if (ok) {
      settingsDirty = false;
      toast('Saved');
    }
  });
  $('resetBtn').addEventListener('click', async () => {
    settingsDirty = false;
    if (await act(() => post('/api/settings/reset'), 'Reset')) toast('Back to defaults');
  });

  // ---- log ----
  function addLog(entry) {
    const li = document.createElement('li');
    li.textContent = `${new Date(entry.t).toLocaleTimeString()}  ${entry.msg}`;
    $('log').prepend(li);
    while ($('log').children.length > 100) $('log').lastChild.remove();
  }

  Bunny.on('connection', (ok) => {
    $('conn').textContent = ok ? 'Connected' : 'Reconnecting…';
    $('conn').className = `conn ${ok ? 'ok' : 'bad'}`;
  });
  Bunny.on('logs', (all) => {
    $('log').innerHTML = '';
    all.forEach(addLog);
  });
  Bunny.on('log', addLog);
  let sourcePicked = false;
  Bunny.on('state', (s) => {
    st = s;
    // on first load, show whichever source is already linked (e.g. auto-linked replay)
    if (!sourcePicked && s.link.source && s.link.state === 'linked') $('source').value = s.link.source;
    sourcePicked = true;
    renderLink();
    renderReplay();
    renderRunners();
    renderLabels();
    fillSettings(s.settings);
  });

  Bunny.connect();
})();

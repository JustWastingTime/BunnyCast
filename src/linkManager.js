'use strict';
/**
 * Owns the one active data source ("race link").
 *
 * Avoids the "second link breaks the buttons" class of bug:
 *  - start/stop are serialized through a single promise chain, so double
 *    clicks and reconnects can never run two sources at once;
 *  - every start gets a new generation number, and anything a stale source
 *    emits after it was stopped is dropped;
 *  - status always ends in a settled state (linked / idle / error), even when
 *    a source throws, so the UI is never left with stuck, disabled buttons.
 */

const { EventEmitter } = require('events');

class LinkManager extends EventEmitter {
  constructor(engine, sources) {
    super();
    this.engine = engine;
    this.sources = sources; // name -> factory(ctx) => { start(), stop() }
    this.current = null; // { name, instance, gen }
    this.gen = 0;
    this.status = { state: 'idle', source: null, message: 'Not linked', since: Date.now() };
    this.queue = Promise.resolve();
  }

  _setStatus(state, source, message) {
    this.status = { state, source, message, since: Date.now() };
    this.emit('status', this.status);
  }

  _enqueue(fn) {
    const run = this.queue.then(fn, fn);
    this.queue = run.catch(() => {});
    return run;
  }

  start(name) {
    return this._enqueue(async () => {
      if (!this.sources[name]) throw new Error(`Unknown source "${name}"`);
      if (this.current && this.current.name === name && this.status.state === 'linked') {
        return this.status; // already linked: idempotent
      }
      await this._stopCurrent();
      const gen = ++this.gen;
      const alive = () => gen === this.gen;
      const ctx = {
        engine: guardEngine(this.engine, alive),
        log: (msg) => alive() && this.emit('log', `[${name}] ${msg}`),
        alive,
      };
      this._setStatus('linking', name, 'Linking…');
      try {
        const instance = this.sources[name](ctx);
        this.current = { name, instance, gen };
        await instance.start();
        if (alive()) this._setStatus('linked', name, 'Linked');
      } catch (err) {
        if (alive()) {
          this.current = null;
          this.gen++;
          this._setStatus('error', name, err.message || String(err));
        }
      }
      return this.status;
    });
  }

  stop() {
    return this._enqueue(async () => {
      await this._stopCurrent();
      this._setStatus('idle', null, 'Not linked');
      return this.status;
    });
  }

  async _stopCurrent() {
    const cur = this.current;
    this.current = null;
    this.gen++; // invalidate anything the old source still emits
    if (cur) {
      try {
        await cur.instance.stop();
      } catch (err) {
        this.emit('log', `[${cur.name}] stop failed: ${err.message}`);
      }
    }
  }
}

/** Wrap engine so calls from a stale source are silently ignored. */
function guardEngine(engine, alive) {
  const methods = ['startRace', 'ingestFrame', 'markFinished', 'setRunningOrder', 'setSkill', 'undoLastFinish'];
  const guarded = {};
  for (const m of methods) guarded[m] = (...args) => (alive() ? engine[m](...args) : undefined);
  guarded.snapshot = () => engine.snapshot();
  return guarded;
}

module.exports = { LinkManager };

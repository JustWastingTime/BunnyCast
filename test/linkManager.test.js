'use strict';
const test = require('node:test');
const assert = require('node:assert');
const { RaceEngine } = require('../src/raceEngine');
const { LinkManager } = require('../src/linkManager');

function fakeSources(record) {
  return {
    ticker: (ctx) => {
      let timer;
      return {
        async start() {
          record.starts++;
          ctx.engine.startRace({ distance: 1000 }, [{ id: 'a' }]);
          let t = 0;
          timer = setInterval(() => ctx.engine.ingestFrame({ t: ++t, runners: [{ id: 'a', distance: t }] }), 1);
        },
        async stop() {
          record.stops++;
          clearInterval(timer);
        },
      };
    },
    leaky: (ctx) => ({
      // a badly behaved source that keeps emitting after stop()
      async start() {
        setTimeout(() => ctx.engine.startRace({ name: 'ghost' }, []), 30);
      },
      async stop() {},
    }),
    broken: () => ({
      async start() {
        throw new Error('boom');
      },
      async stop() {},
    }),
  };
}

test('linking many times never runs two sources at once and always settles', async () => {
  const rec = { starts: 0, stops: 0 };
  const link = new LinkManager(new RaceEngine(), fakeSources(rec));
  await Promise.all([link.start('ticker'), link.start('ticker'), link.stop(), link.start('ticker'), link.stop(), link.start('ticker')]);
  assert.strictEqual(link.status.state, 'linked');
  assert.strictEqual(rec.starts - rec.stops, 1, 'exactly one live source');
  await link.stop();
  assert.strictEqual(link.status.state, 'idle');
  assert.strictEqual(rec.starts, rec.stops);
});

test('a stale source cannot touch the race after being unlinked', async () => {
  const engine = new RaceEngine();
  const link = new LinkManager(engine, fakeSources({ starts: 0, stops: 0 }));
  await link.start('leaky');
  await link.stop();
  await new Promise((r) => setTimeout(r, 60));
  assert.strictEqual(engine.race, null);
});

test('a failing source ends in error state and can be relinked', async () => {
  const rec = { starts: 0, stops: 0 };
  const link = new LinkManager(new RaceEngine(), fakeSources(rec));
  await link.start('broken');
  assert.strictEqual(link.status.state, 'error');
  await link.start('ticker');
  assert.strictEqual(link.status.state, 'linked');
  await link.stop();
});

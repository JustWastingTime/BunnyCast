'use strict';
const test = require('node:test');
const assert = require('node:assert');
const { RaceEngine } = require('../src/raceEngine');

function field(n = 3) {
  return Array.from({ length: n }, (_, i) => ({ id: `u${i + 1}`, name: `R${i + 1}`, gate: i + 1 }));
}
const order = (e) => e.ranking().map((r) => r.id);

test('finish order locks once a runner crosses, even if others pass them after the line', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 100 }, field(3));
  e.ingestFrame({ t: 1, runners: [{ id: 'u1', distance: 95 }, { id: 'u2', distance: 90 }, { id: 'u3', distance: 80 }] });
  e.ingestFrame({ t: 2, runners: [{ id: 'u1', distance: 101 }, { id: 'u2', distance: 99 }, { id: 'u3', distance: 90 }] });
  assert.deepStrictEqual(order(e), ['u1', 'u2', 'u3']);
  // u2 and u3 finish and run way past u1 (who slowed down after the line)
  e.ingestFrame({ t: 3, runners: [{ id: 'u1', distance: 102 }, { id: 'u2', distance: 115 }, { id: 'u3', distance: 104 }] });
  e.ingestFrame({ t: 4, runners: [{ id: 'u1', distance: 103 }, { id: 'u2', distance: 130 }, { id: 'u3', distance: 140 }] });
  assert.deepStrictEqual(order(e), ['u1', 'u2', 'u3']);
  assert.deepStrictEqual(e.ranking().map((r) => r.finishPlace), [1, 2, 3]);
  assert.strictEqual(e.phase, 'finished');
});

test('two runners crossing in the same frame are ordered by crossing time, not overshoot', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 100 }, field(2));
  e.ingestFrame({ t: 1, runners: [{ id: 'u1', distance: 99 }, { id: 'u2', distance: 90 }] });
  // u2 overshoots further, but u1 needed only 1m of a 3m step -> crossed first
  e.ingestFrame({ t: 2, runners: [{ id: 'u1', distance: 102 }, { id: 'u2', distance: 108 }] });
  assert.deepStrictEqual(order(e), ['u1', 'u2']);
});

test('finished runners show a time gap to the winner; running ones a distance gap', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 100 }, field(3));
  e.ingestFrame({ t: 1, runners: [{ id: 'u1', distance: 100 }, { id: 'u2', distance: 50 }, { id: 'u3', distance: 40 }] });
  const rk = e.ranking();
  assert.strictEqual(rk[0].gap, null);
  assert.deepStrictEqual(rk[2].gap, { kind: 'meters', value: 10 });
  e.ingestFrame({ t: 3, runners: [{ id: 'u2', distance: 100 }] });
  assert.strictEqual(e.ranking()[1].gap.kind, 'time');
});

test('positions never go backwards and stale frames are ignored', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 100 }, field(1));
  e.ingestFrame({ t: 2, runners: [{ id: 'u1', distance: 50 }] });
  e.ingestFrame({ t: 1, runners: [{ id: 'u1', distance: 10 }] });
  e.ingestFrame({ t: 3, runners: [{ id: 'u1', distance: 40 }] });
  assert.strictEqual(e.ranking()[0].distance, 50);
});

test('manual finish locks and undo releases only the last one', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 100 }, field(3));
  e.markFinished('u3');
  e.markFinished('u1');
  assert.strictEqual(e.markFinished('u1'), false, 'cannot finish twice');
  assert.deepStrictEqual(order(e).slice(0, 2), ['u3', 'u1']);
  e.undoLastFinish();
  assert.deepStrictEqual(e.finishOrder, ['u3']);
  e.setRunningOrder(['u2', 'u1', 'u3']);
  assert.deepStrictEqual(order(e), ['u3', 'u2', 'u1'], 'locked finisher stays on top, order applies to the rest');
});

test('lead changes need a clear margin, so a nose-to-nose battle does not spam pop-ups', () => {
  const e = new RaceEngine();
  e.startRace({ distance: 1000 }, field(2));
  let t = 0;
  for (let i = 0; i < 20; i++) {
    t += 0.5;
    const a = 100 + i * 10;
    e.ingestFrame({ t, runners: [{ id: 'u1', distance: a + (i % 2 ? 0.2 : 0) }, { id: 'u2', distance: a + (i % 2 ? 0 : 0.2) }] });
  }
  assert.strictEqual(e.events.filter((x) => x.kind === 'leader').length, 0);
});

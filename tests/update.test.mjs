// A waiting update installs only when the garden is quiet: no mochi working or asking, and none
// of their helpers (subagents) still out.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const w = /** @type {any} */ (globalThis).window ?? {};
w.__TAURI__ = {
  core: { invoke: async () => null },
  event: { listen: async () => () => {}, emitTo: async () => {} },
  window: { getCurrentWindow: () => undefined },
};
/** @type {any} */ (globalThis).window = w;

const { tabs } = await import('../ui/state.js');
const { mochisBusy } = await import('../ui/update.js');
const { spawnHelper, helperDone, updateHelpers } = await import('../ui/helpers.js');

/** @param {any} plot */
const only = (plot) => {
  tabs.clear();
  tabs.set('t1', /** @type {any} */ ({ plot }));
};
const plotOf = (more = {}) => /** @type {any} */ ({ id: 'p1', x: 10, y: 10, m: { x: 100, y: 100 }, live: true, activity: 'idle', ...more });

test('an idle garden is not busy', () => {
  only(plotOf());
  assert.equal(mochisBusy(), false);
});

test('a mochi that is working or asking is busy', () => {
  only(plotOf({ activity: 'working' }));
  assert.equal(mochisBusy(), true);
  only(plotOf({ bubble: '?' }));
  assert.equal(mochisBusy(), true);
});

test('a mochi whose turn is over is still busy while a subagent of its runs', () => {
  const p = plotOf();
  only(p);
  spawnHelper(p, 'a1', 'general-purpose', 0);
  assert.equal(mochisBusy(), true, 'just thrown');
  updateHelpers(p, 1, 1);
  assert.equal(mochisBusy(), true, 'working');
  helperDone(p, 'a1', 500, 2);
  assert.equal(mochisBusy(), false, 'on its way home');
});

test('a closed session does not hold an update back', () => {
  only(plotOf({ live: false, activity: 'working' }));
  assert.equal(mochisBusy(), false);
});

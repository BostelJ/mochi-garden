// Links in the terminal: a plain click opens one in the default browser, a drag across one
// (selecting it to copy) does not.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

// Stand in for the app's bridge before the page's modules load, to see what they ask Rust for.
/** @type {{ cmd: string, args: any }[]} */
const calls = [];
const w = /** @type {any} */ (globalThis).window ?? {};
w.__TAURI__ = {
  core: { invoke: async (/** @type {string} */ cmd, /** @type {any} */ args) => (calls.push({ cmd, args }), null) },
  event: { listen: async () => () => {}, emitTo: async () => {} },
  window: { getCurrentWindow: () => undefined },
};
/** @type {any} */ (globalThis).window = w;

const { openLink } = await import('../ui/terminal.js');

const URL_ = 'https://claude.ai/artifacts/0b6e7c1a-93f4-4d2e-8a51-7c2f9e3d4b10';
const click = (mods = {}) => /** @type {any} */ ({ button: 0, metaKey: false, ctrlKey: false, clientX: 100, clientY: 50, ...mods });
const term = (selected = false) => ({ hasSelection: () => selected });
const opened = () => calls.filter((c) => c.cmd === 'open_url').map((c) => c.args.url);

test('a plain click opens the link, with no modifier key', () => {
  calls.length = 0;
  openLink(click(), URL_, term());
  assert.deepEqual(opened(), [URL_]);
});

test('Cmd or Ctrl+click still opens it', () => {
  calls.length = 0;
  openLink(click({ metaKey: true }), URL_, term());
  openLink(click({ ctrlKey: true }), URL_, term());
  assert.deepEqual(opened(), [URL_, URL_]);
});

test('a drag that selected text opens nothing', () => {
  calls.length = 0;
  openLink(click(), URL_, term(true));
  assert.deepEqual(opened(), []);
});

test('a drag across a link opens nothing, even when the terminal has no selection of its own', () => {
  // Claude Code tracks the mouse and draws its own selection, so the terminal's stays empty.
  calls.length = 0;
  openLink(click({ clientX: 180 }), URL_, term(), { x: 100, y: 50 });
  openLink(click({ clientY: 65 }), URL_, term(), { x: 100, y: 50 });
  assert.deepEqual(opened(), []);
});

test('a click that wobbles a pixel or two still opens the link', () => {
  calls.length = 0;
  openLink(click({ clientX: 102, clientY: 51 }), URL_, term(), { x: 100, y: 50 });
  assert.deepEqual(opened(), [URL_]);
});

test('a right or middle click opens nothing', () => {
  calls.length = 0;
  openLink(click({ button: 2 }), URL_, term());
  openLink(click({ button: 1 }), URL_, term());
  assert.deepEqual(opened(), []);
});

// Typing effects: which input counts as typing, and when a letter has really landed.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { fire, flowAfterKey, kindOfInput, landed, strikeAt } = await import('../ui/typefx.js');

test('letters, deletes and Enter are ours; keys, mouse reports and pastes are not', () => {
  assert.equal(kindOfInput('a'), 'type');
  assert.equal(kindOfInput(' '), 'type');
  assert.equal(kindOfInput('é'), 'type');
  assert.equal(kindOfInput('\r'), 'send');
  assert.equal(kindOfInput('\x7f'), 'delete');
  assert.equal(kindOfInput('\x1b[A'), null); // an arrow key
  assert.equal(kindOfInput('\x1b\r'), null); // Shift+Enter: a new line in the prompt
  assert.equal(kindOfInput('\x1b[<0;12;4M'), null); // the mouse
  assert.equal(kindOfInput('a whole pasted sentence'), null);
});

test('a letter lands only once the terminal shows it left of the caret', () => {
  assert.equal(landed('h', '❯ '), 0);
  assert.equal(landed('h', '❯ h'), 1);
  assert.equal(landed('hel', '❯ h'), 1, 'the rest is still on its way');
  assert.equal(landed('hel', '❯ hel'), 3);
  assert.equal(landed('1', '  2. No'), 0, 'a menu that answers to a key shows no letter');
});

test('a quick rhythm builds flow, a slow one has none', () => {
  const after = (gap) => Array.from({ length: 25 }).reduce((/** @type {number} */ f) => flowAfterKey(f, gap), 0);
  assert.ok(after(0.08) > 0.9);
  assert.equal(after(0.4), 0);
  assert.ok(flowAfterKey(1, 5) < 1, 'and a pause takes some off');
});

test('letters that arrive together strike one after another, none kept waiting', () => {
  const at = [];
  for (let i = 0; i < 12; i++) at.push(strikeAt(at.at(-1) ?? -1e9, 10));
  assert.equal(at[0], 10);
  assert.ok(at[1] > at[0] && at[2] > at[1]);
  assert.ok(Math.max(...at) <= 10.12);
  assert.equal(strikeAt(10, 11), 11);
});

test('fire runs from white-hot to a dull red', () => {
  assert.equal(fire(1), 'rgb(255,250,226)');
  assert.equal(fire(0), 'rgb(96,24,12)');
  assert.equal(fire(0.45), 'rgb(255,112,20)');
  assert.equal(fire(7), fire(1));
});

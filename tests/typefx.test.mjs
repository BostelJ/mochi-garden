// Typing effects: which input counts as typing, and when a letter has really landed.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { FLOW_KEY, clearAbove, flowAfter, kindOfInput, landed } = await import('../ui/typefx.js');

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

test('flow fades to nothing, never below', () => {
  assert.ok(flowAfter(1, 1) < 1);
  assert.equal(flowAfter(FLOW_KEY, 60), 0);
});

test('the little mochi stands on blank space or a box line, never on words', () => {
  assert.equal(clearAbove('    '), true);
  assert.equal(clearAbove('────'), true);
  assert.equal(clearAbove(' fix'), false);
});

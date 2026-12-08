// What a session is called in the sidebar, and its light.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { lightOf } = await import('../ui/sidebar.js');
const { nameOf, rename, titleOf } = await import('../ui/titles.js');

test('a session is green while working, an orange ! when it needs you, a gold ! when unseen, red otherwise', () => {
  assert.equal(lightOf('working'), 'green');
  assert.equal(lightOf('asking'), 'orange');
  assert.equal(lightOf('done'), 'gold'); // finished, not looked at yet
  for (const k of ['idle', 'ended']) assert.equal(lightOf(k), 'red');
});

test('your own name wins, then the short name for the current title, then the title', () => {
  const p = /** @type {any} */ ({ id: 'a', title: 'Steal a City gift scaling experiment', shortTitle: 'Gift scaling', shortFrom: 'Steal a City gift scaling experiment' });
  assert.equal(nameOf(p), 'Gift scaling');
  p.title = 'Steal a City gift scaling and more'; // a new AI title: the old short name no longer fits
  assert.equal(nameOf(p), 'Steal a City gift scaling and more');
  rename(p, '  Gift   sizes ');
  assert.equal(nameOf(p), 'Gift sizes');
  rename(p, '');
  assert.equal(p.customTitle, null);
  p.name = 'Pip';
  p.title = 'Deploys';
  assert.equal(titleOf(p), 'Pip · Deploys'); // already short: kept as it is
});

test('a reply ending in a question to you counts as needing you', async () => {
  const { endsInQuestion } = await import('../ui/events.js');
  assert.equal(endsInQuestion('Done.\n\nWant me to add it to Things?'), true);
  assert.equal(endsInQuestion('Built it.\n\n**Should I ship it?**  \n'), true);
  assert.equal(endsInQuestion('Is it fixed? Yes.\n\nIt works now.'), false);
  assert.equal(endsInQuestion('```js\nconst a = b ? c : d?\n```'), false);
  assert.equal(endsInQuestion(undefined), false);
});

test("the what's-new card lists only the versions since the one you had", async () => {
  const { changesSince, compareVersions } = await import('../ui/changelog.js');
  assert.equal(compareVersions('0.1.10', '0.1.9'), 1);
  assert.deepEqual(changesSince('0.1.10', '0.1.12').map((c) => c.version), ['0.1.12']);
  assert.deepEqual(changesSince('0.1.8', '0.1.12').map((c) => c.version), ['0.1.12', '0.1.9']);
  assert.deepEqual(changesSince('0.1.12', '0.1.12'), []);
});

test('a model id becomes a short label in its family', async () => {
  const { modelLabel } = await import('../ui/sidebar.js');
  assert.deepEqual(modelLabel('claude-opus-5-5'), { family: 'opus', label: 'Opus 5.5' });
  assert.deepEqual(modelLabel('claude-fable-5-2[1m]'), { family: 'fable', label: 'Fable 5.2' });
  assert.deepEqual(modelLabel('claude-sonnet-4-20250514'), { family: 'sonnet', label: 'Sonnet 4' });
  assert.equal(modelLabel(null), null);
});

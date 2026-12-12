// The [+] menu: which folders it offers, and how it names them.
//   npm test
import './setup.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { mergeRecent, parentPath } = await import('../ui/newmenu.js');

test('recent folders merge into one list: each once, at its latest time, newest first', () => {
  const heard = [{ path: '/c/skyline', at: 300 }, { path: '/c/unboxing', at: 200 }];
  const picked = [{ path: '/c/unboxing/', at: 900 }, { path: '/c/new-game', at: 100 }, { path: '', at: 5 }, null];
  assert.deepEqual(mergeRecent(heard, picked), [{ path: '/c/unboxing', at: 900 }, { path: '/c/skyline', at: 300 }, { path: '/c/new-game', at: 100 }]);
  assert.deepEqual(mergeRecent([], []), []);
  assert.deepEqual(heard[1], { path: '/c/unboxing', at: 200 }, 'the lists themselves are left alone');
});

test('a folder is said with the folder it sits in', () => {
  assert.equal(parentPath('/Users/josh/code/skyline'), '~/code');
  assert.equal(parentPath('/Users/josh/code/skyline/'), '~/code');
  assert.equal(parentPath('/Users/josh/skyline'), '~');
  assert.equal(parentPath('C:\\Users\\josh\\code\\skyline'), '~\\code');
  assert.equal(parentPath('/opt/games/skyline'), '/opt/games');
  assert.equal(parentPath('/opt'), '/');
});

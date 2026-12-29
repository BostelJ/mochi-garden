// Reference pixels for the Rust version: draws the page's own art (ui/*.js) in Node and writes it
// down, so native/ can check that it draws exactly the same: node tools/golden.mjs
// Each file: a line per picture, "name width height rrggbbaa…" (one group per pixel).
import { writeFileSync } from 'node:fs';
import { createCanvas, Image } from '@napi-rs/canvas';

globalThis.document = { createElement: () => createCanvas(1, 1), hidden: true };
globalThis.Image = Image;
const { FLAVOUR_ORDER, mochiSprite, miniSprite, prop, shadeHex, BUBBLE_ASK, BUBBLE_BANG, ZZZ, PLANK } = await import('../ui/sprites.js');

const lines = [];
const add = (name, c) => {
  const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
  lines.push(`${name} ${c.width} ${c.height} ${Buffer.from(d).toString('hex')}`);
};
for (const f of FLAVOUR_ORDER) {
  for (const pose of ['idle', 'back', 'sleep']) add(`mochi:${f}:${pose}`, mochiSprite(f, pose));
  add(`mini:${f}`, miniSprite(f));
}
for (const [n, rows] of Object.entries({ ask: BUBBLE_ASK, bang: BUBBLE_BANG, zzz: ZZZ, plank: PLANK })) add(`prop:${n}`, prop(n, rows));
writeFileSync(new URL('../native/core/golden/sprites.txt', import.meta.url), lines.join('\n') + '\n');

// the scatter function and the shading, by value
const hash = (x, y, salt = 0) => {
  let h = (x * 374761393 + y * 668265263 + salt * 2246822519) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
};
const nums = [];
for (const [x, y, s] of [[0, 0, 0], [1, 2, 3], [79, 55, 999], [-3, 7, 77], [12, -9, 40], [1279, 895, 101]]) nums.push(`hash ${x} ${y} ${s} ${hash(x, y, s)}`);
for (const [c, by] of [['#d97757', 0.25], ['#d97757', -0.35], ['#8db580', 0.55], ['#f3ebdd', -0.25], ['#000000', 0.5]]) nums.push(`shade ${c.slice(1)} ${by} ${shadeHex(c, by).slice(1)}`);
writeFileSync(new URL('../native/core/golden/numbers.txt', import.meta.url), nums.join('\n') + '\n');
console.log(`${lines.length} pictures, ${nums.length} numbers`);

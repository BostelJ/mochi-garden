// Reference pixels for the Rust version: draws the page's own art (ui/*.js) in Node and writes it
// down, so native/ can check that it draws exactly the same: node tools/golden.mjs
// sprites.txt: a line per picture, "name width height rrggbbaa…" (one group per pixel).
// The other pictures are many, so each is a hash: see `shot` below.
import { readFileSync, writeFileSync } from 'node:fs';
import { createCanvas, Image } from '@napi-rs/canvas';
import '../tests/setup.mjs';

// a browser with a real canvas, and its pictures there from the start (Node decodes them later)
const element = document.createElement;
document.createElement = (tag) => (tag === 'canvas' ? createCanvas(1, 1) : element(tag));
const art = {};
for (const path of ['art/crops.png', 'art/lantern_post.png']) {
  art[path] = new Image();
  art[path].src = readFileSync(new URL('../ui/' + path, import.meta.url));
  await art[path].decode();
}
globalThis.Image = function () {
  const c = createCanvas(1, 1);
  return Object.defineProperties(c, {
    src: {
      set(path) {
        [c.width, c.height] = [art[path].width, art[path].height];
        c.getContext('2d').drawImage(art[path], 0, 0);
      },
    },
    complete: { value: true },
    naturalWidth: { get: () => c.width },
  });
};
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
const { Garden, WORLD_COLS, WORLD_ROWS, drawGrass, hash } = await import('../ui/garden.js');
const nums = [];
for (const [x, y, s] of [[0, 0, 0], [1, 2, 3], [79, 55, 999], [-3, 7, 77], [12, -9, 40], [1279, 895, 101]]) nums.push(`hash ${x} ${y} ${s} ${hash(x, y, s)}`);
for (const [c, by] of [['#d97757', 0.25], ['#d97757', -0.35], ['#8db580', 0.55], ['#f3ebdd', -0.25], ['#000000', 0.5]]) nums.push(`shade ${c.slice(1)} ${by} ${shadeHex(c, by).slice(1)}`);
writeFileSync(new URL('../native/core/golden/numbers.txt', import.meta.url), nums.join('\n') + '\n');

// Everything else ------------------------------------------------------------------------------

const out = (file, list) => writeFileSync(new URL(`../native/core/golden/${file}.txt`, import.meta.url), list.join('\n') + '\n');
let pictures = lines.length;
// A picture as "name hash soft": the hash covers every pixel, with the see-through ones only marked
// as such. Those depend on how a canvas rounds, so what they look like on grass is listed instead
// (soft: colour*count, in reading order) and compared with a little room.
// `washed` pictures have a see-through colour laid over solid ones, so all of them is listed (hash~).
const GRASS = '#94bb5c';
function shot(name, w, h, draw, washed = false) {
  const pixels = (back) => {
    const c = createCanvas(w, h), g = c.getContext('2d');
    if (back) {
      g.fillStyle = back;
      g.fillRect(0, 0, w, h);
    }
    draw(g);
    return g.getImageData(0, 0, w, h).data;
  };
  const clear = pixels(null), grass = pixels(GRASS);
  const soft = [];
  let sum = 0;
  for (let i = 0; i < clear.length; i += 4) {
    const [d, a] = [clear, clear[i + 3]];
    let v = 0;
    if (a === 255 && !washed) v = 0xff000000 | (d[i] << 16) | (d[i + 1] << 8) | d[i + 2];
    else if (a) {
      v = 1;
      const c = Buffer.from(grass.subarray(i, i + 3)).toString('hex');
      if (soft.at(-1)?.c === c) soft.at(-1).n++;
      else soft.push({ c, n: 1 });
    }
    sum = Math.imul(sum ^ v, 0x9e3779b1);
    sum ^= sum >>> 15;
  }
  pictures++;
  return `${name} ${(sum >>> 0).toString(16)}${washed ? '~' : ''} ${soft.map((s) => `${s.c}*${s.n}`).join(',') || '-'}`;
}

// The buildable pieces: piece:variant:seed:t:build:neighbours (bits, n s w e nw ne sw se from the lowest)
const { PIECES, PieceArt, pieceTextAnchor } = await import('../ui/pieces.js');
const AROUND = [[0, -1], [0, 1], [-1, 0], [1, 0], [-1, -1], [1, -1], [-1, 1], [1, 1]];
const pieces = [];
const piece = (from, k, v, seed, t, build, near) =>
  pieces.push(shot(['piece', k, v, seed, t, build, near].join(':'), 72, 96, (g) =>
    from.draw(g, k, 20, 48, { variant: v || undefined, seed, t, build, same: (dx, dy) => !!(near >> AROUND.findIndex(([x, y]) => x === dx && y === dy) & 1) })));
let fresh = 0;
for (const [k, def] of Object.entries(PIECES)) {
  for (const v of ['', ...(def.variants || []), ...(def.variants ? ['nonsense'] : [])]) {
    for (const seed of [0, 0.3, 0.55, 0.66, 0.8, 0.93]) for (const t of [0, 0.4, 1.3, 7.77, 61.2, 98765.43]) piece(PieceArt, k, v, seed, t, 1, 0);
    if (def.connects) for (let near = 0; near < 256; near++) piece(PieceArt, k, v, ((near * 37) % 101) / 101, 2.5, 1, near);
    if (def.layer === 'ground') for (const build of [0.2, 0.5, 0.8]) for (let near = 0; near < 256; near += 17) piece(PieceArt, k, v, ((near * 37) % 101) / 101, 2.5, build, near);
    else for (const seed of [0, 0.35, 0.8]) {
      // The page measures a piece's height the first time it goes up and keeps it, so what it draws
      // depends on what was built before (a spark or a bee may stand higher): each starts afresh.
      const { PieceArt: anew } = await import(`../ui/pieces.js?${fresh++}`);
      for (const build of [0, 0.2, 0.39, 0.5, 0.6, 0.8]) piece(anew, k, v, seed, 3.3, build, 0);
    }
    const c = PieceArt.icon(k, v === 'nonsense' ? '' : v);
    pieces.push(shot(`icon:${k}:${v}:${c.width}:${c.height}`, c.width, c.height, (g) => g.drawImage(c, 0, 0)));
  }
  const a = pieceTextAnchor(k, 32, 48);
  pieces.push(`def:${k} ${a.x} ${a.y} ${def.cost} ${def.layer} ${(def.size || [1, 1]).join('x')} ${(def.variants || []).join(',')} ${!!def.text} ${def.above || 0} ${def.desc}`);
}
out('pieces', pieces);

// The town square: its cobbles (square:x:y (its tile):tokens), what stands on them (town:x:y:tokens:t,
// without the cobbles, so its shadows show as see-through), and where its bulbs hang
const { TOWN, drawSquareGround, drawTownLights, townItems, townLightSpots } = await import('../ui/town.js');
const town = [];
for (const [x, y] of [[1, 3], [6, 2]]) {
  Garden.square = { x, y };
  for (const tokens of [0, ...Object.values(TOWN).flatMap((n) => [n - 1, n])]) {
    Garden.plots = [{ tokens }];
    town.push(shot(`square:${x}:${y}:${tokens}`, 256, 144, drawSquareGround));
    for (const t of [0, 1.2, 6.4, 33.3, 98765.43]) {
      town.push(shot(`town:${x}:${y}:${tokens}:${t}`, 256, 144, (g) => {
        for (const it of townItems(t).sort((a, b) => a.y - b.y)) it.draw(g);
        drawTownLights(g, t);
      }));
    }
    town.push(`bulbs:${x}:${y}:${tokens} ${townLightSpots().map((b) => `${b.x},${b.y},${b.c.slice(1)}`).join(' ')}`.trimEnd());
  }
}
[Garden.square, Garden.plots] = [null, []];
out('town', town);

// Clothes: wear:item:colour:pose
const { WEAR, WEAR_COLOURS, WEAR_ORDER, drawWear, wearIcon } = await import('../ui/wardrobe.js');
const wear = [];
for (const [item, def] of Object.entries(WEAR)) {
  const colours = item === 'beanie' ? Object.keys(WEAR_COLOURS) : ['navy', 'cream'];
  for (const c of ['', ...colours, 'matcha', '#12ab9f', 'nonsense']) {
    for (const pose of ['idle', 'back', 'sleep']) wear.push(shot(`wear:${item}:${c}:${pose}`, 40, 40, (g) => drawWear(g, item, c, 12, 14, pose)));
  }
  const c = wearIcon(item, 'teal');
  wear.push(shot(`icon:${item}:${c.width}:${c.height}`, c.width, c.height, (g) => g.drawImage(c, 0, 0)));
  wear.push(`def:${item} ${def.slot} ${def.colour} ${def.dflt || '-'} ${def.desc}`);
}
wear.push(`colours ${Object.entries(WEAR_COLOURS).map(([k, v]) => `${k}=${v.slice(1)}`).join(' ')}`);
wear.push(`order ${[WEAR_ORDER, WEAR_ORDER.fromBehind].map((o) => `${o.under.join(',')}/${o.over.join(',')}`).join(' ')}`);
out('wardrobe', wear);

// The desk going up (desk:build), one typewriter at a time (type:col:line:key:keyAt:dingAt:t), and a
// long run of typing with the chances spelled out (run:step).
const { drawDesk, updateTypewriter } = await import('../ui/desk.js');
const desk = [];
const plot = { x: 1, y: 2, built: false, live: true, activity: 'working', m: { x: 34, y: 65 } };
const deskShot = (name, p, t) => desk.push(shot(name, 80, 80, (g) => drawDesk(g, p, t), p.tw?.pages.length > 0)); // a page flies off over the desk
for (const build of [0, 0.01, 0.2, 0.35, 0.5, 0.65, 0.8, 0.9]) deskShot(`desk:${build}`, { ...plot, build }, 1);
const built = { ...plot, built: true };
deskShot('desk:1', built, 1);
for (let line = 0; line < 5; line++) for (let col = 0; col < 11; col++) {
  for (const [keyAt, dingAt] of [[9.95, -1], [9, 9.9], [9, 9.76], [9, 9.72]]) {
    const key = (line * 3 + col) % 11;
    deskShot(`type:${col}:${line}:${key}:${keyAt}:${dingAt}:10`, { ...built, tw: { col, line, key, keyAt, dingAt, pages: [] } }, 10);
  }
}
const [random, chances] = [Math.random, [0.05, 0.92, 0.41, 0.77, 0.3, 0.68, 0.13]];
let drawn = 0;
Math.random = () => chances[drawn++ % chances.length];
for (let step = 0, t = 5; step < 900; step++) {
  t += 1 / 30;
  built.activity = step % 300 < 260 ? 'working' : 'done';
  built.effort = (step % 7) * 3;
  updateTypewriter(built, 1 / 30, t);
  deskShot(`run:${step}`, built, t);
}
Math.random = random;
out('desk', desk);

// Crops: crop:kind:seeds:grown for:x:t, and the flowers a seed leaves on bare grass (wild:seeds:x:y)
const { CROP_KINDS, drawCrop, wildPatch } = await import('../ui/farm.js');
const crops = [];
for (const k of [...CROP_KINDS, 'gold', 'crystal']) for (const w of [0, 4, 5, 15, 16, 35, 36, 65, 66, 200]) {
  for (const grown of ['', 0, 0.05, 0.12, 0.2, 0.3, 0.4]) for (const [x, t] of [[16, 10], [32, 11.3]]) {
    crops.push(shot(`crop:${k}:${w}:${grown}:${x}:${t}`, 64, 48, (g) => drawCrop(g, x, 24, { k, w, grew: grown === '' ? undefined : t - grown }, t), k === 'gold' && w >= 66));
  }
}
for (const n of [6, 9, 10, 14, 18, 22, 60]) for (const [x, y] of [[0, 0], [1, 2], [2, 1], [3, 2]]) crops.push(shot(`wild:${n}:${x}:${y}`, 64, 48, (g) => wildPatch(g, x * 16, y * 16, n, x, y)));
out('crops', crops);

// The meadow through the year: grass:columns:rows:how much of the week is left
const { seasonPalette } = await import('../ui/sky.js');
const meadow = [];
const grass = (cols, rows, w) => meadow.push(shot(`grass:${cols}:${rows}:${w}`, cols * 16, rows * 16, (g) => g.drawImage(drawGrass(cols, rows, seasonPalette(w)), 0, 0)));
for (const w of [1.5, 1, 0.85, 0.7, 0.62, 0.5, 0.36, 0.2, 0.14, 0.07, 0, -1]) grass(12, 9, w);
grass(WORLD_COLS, WORLD_ROWS, 0.85);
for (let i = 0; i <= 25; i++) {
  const p = seasonPalette(i / 25);
  meadow.push(`palette:${i / 25} ${[p.base, ...p.specks, p.tuft, p.tuftHi].map((c) => c.slice(1)).join(' ')}`);
}
out('meadow', meadow);
console.log(`${pictures} pictures, ${nums.length} numbers`);

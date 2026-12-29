// Typing effects: the terminal comes alive under your own typing. Each letter you type pops in
// the session's flavour, grass and flowers sprout along the line beneath it, and a tiny mochi
// hops along on the caret. Typing in a steady flow brings more of everything; Enter blows the
// flowers off the line; a pause and it all sinks back into the ground.
//
// Nothing is guessed: a letter only pops once the terminal has really shown it left of the caret,
// so menus, permission prompts and pastes stay still. Drawn on a small canvas over the terminal
// (one canvas px = PX screen px) that only runs while something is moving.

import { Sound, tone } from './rewards.js';
import { FLAVOURS, FLAVOUR_ORDER, miniSprite, shadeHex } from './sprites.js';
import { TypeFx } from './state.js';

export const PX = 2; // css px per effect pixel
export const PENDING_MS = 500; // a key not shown by then was never going to be
export const IDLE = 1.6; // s without a key before the line sinks back
const MAX_BITS = 220;
const GRAVITY = 190; // effect px / s^2

// How many of the typed characters in `pending` the terminal has shown: the longest start of it
// that the text left of the caret ends with.
/** @param {string} pending @param {string} left */
export function landed(pending, left) {
  for (let n = pending.length; n > 0; n--) if (left.endsWith(pending.slice(0, n))) return n;
  return 0;
}

// What a chunk of terminal input is: letters to watch for, a delete, a send, or none of ours
// (arrow keys, mouse reports, a paste).
/** @param {string} data @returns {'type' | 'delete' | 'send' | null} */
export function kindOfInput(data) {
  if (data === '\r') return 'send';
  if (data === '\x7f' || data === '\b') return 'delete';
  return data.length <= 4 && !/[\x00-\x1f\x7f]/.test(data) ? 'type' : null;
}

// Flow: how much of a rhythm you're in, 0..1. Each letter adds to it, every second takes some off.
export const FLOW_KEY = 0.045;
export const FLOW_FADE = 0.3;
/** @param {number} flow @param {number} dt */
export const flowAfter = (flow, dt) => Math.max(0, flow - FLOW_FADE * dt);

/** May the little mochi stand on this text (what the row above the caret says there)? */
/** @param {string} above */
export const clearAbove = (above) => /^[\s\u2500-\u257f]*$/.test(above);

const calm = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
const pick = (list) => list[Math.floor(Math.random() * list.length)];

/**
 * Watch a terminal and draw over it.
 * @param {any} term the xterm.js terminal
 * @param {HTMLElement} el the element it was opened in
 * @param {() => Plot} plotOf the session it shows right now, for its flavour
 */
export function attachTypeFx(term, el, plotOf) {
  const layer = document.createElement('div');
  layer.className = 'typefx';
  const canvas = document.createElement('canvas');
  layer.appendChild(canvas);
  el.appendChild(layer);
  const g = canvas.getContext('2d');

  let pending = '', pendingAt = 0, typed = 0, flow = 0, lastKey = -1e9;
  /** @type {{ x: number, y: number } | null} the caret when we last looked */
  let seen = null;
  /** @type {{ w: number, h: number, x: number, y: number } | null} a cell's size and the first one's corner, css px */
  let cell = null;
  /** @type {any[]} */
  let bits = [];
  /** @type {Map<number, any>} column -> what grows under it */
  const sprouts = new Map();
  /** @type {any} */
  let rider = null;
  let raf = 0, last = 0, lastClick = 0;
  /** @type {HTMLElement[]} */
  const ghosts = [];

  const flavour = () => FLAVOURS[plotOf().flavour] || FLAVOURS.terracotta;
  const now = () => performance.now() / 1000;

  // Reading sizes makes the browser lay the page out, so it's done once per resize, not per key.
  function measure() {
    const screen = el.querySelector('.xterm-screen');
    if (!screen) return null;
    const s = screen.getBoundingClientRect(), o = el.getBoundingClientRect();
    if (!s.width) return null;
    const w = Math.ceil(o.width / PX), h = Math.ceil(o.height / PX);
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    canvas.style.width = w * PX + 'px';
    canvas.style.height = h * PX + 'px';
    return { w: s.width / term.cols, h: s.height / term.rows, x: s.left - o.left, y: s.top - o.top };
  }
  function reset() {
    cell = null;
    bits = [];
    sprouts.clear();
    rider = null;
    seen = null;
    wake();
  }

  // A cell's corner in effect px.
  const cx = (col) => (cell.x + col * cell.w) / PX;
  const cy = (row) => (cell.y + row * cell.h) / PX;

  function caret() {
    const b = term.buffer.active;
    return b.viewportY === b.baseY ? { x: b.cursorX, y: b.cursorY } : null; // scrolled back: not in view
  }
  const rowText = (row, from, to) => term.buffer.active.getLine(term.buffer.active.baseY + row)?.translateToString(false, from, to) ?? '';

  /** @param {string} data */
  function input(data) {
    if (!TypeFx.on || calm()) return;
    const kind = kindOfInput(data);
    if (!kind) return;
    if (kind === 'send') {
      pending = '';
      if (typed) send();
      typed = 0;
      return;
    }
    if (kind === 'delete') {
      pending = '';
      const c = caret();
      if (typed && c && (cell = cell || measure())) rubOut(c);
      typed = Math.max(0, typed - 1);
      return;
    }
    if (performance.now() - pendingAt > PENDING_MS) pending = '';
    pending += data;
    pendingAt = performance.now();
  }

  // The terminal has new text on it: has anything we're waiting for shown up?
  function shown() {
    if (!pending) return;
    if (performance.now() - pendingAt > PENDING_MS) return void (pending = '');
    const c = caret();
    if (!c || (seen && seen.x === c.x && seen.y === c.y)) return;
    const n = landed(pending, rowText(c.y, 0, c.x));
    if (!n) return;
    cell = cell || measure();
    if (!cell) return;
    // (a prompt box that grows upward keeps the caret on its row, so going back left tells too)
    if (seen && typed && (seen.y !== c.y || c.x < seen.x)) newLine();
    seen = c;
    const chars = [...pending.slice(0, n)];
    pending = pending.slice(n);
    let col = c.x;
    for (const ch of chars.reverse()) {
      const wide = term.buffer.active.getLine(term.buffer.active.baseY + c.y)?.getCell(col - 1)?.getWidth() === 0;
      col -= wide ? 2 : 1;
      if (col < 0) break;
      land(ch, col, c.y);
    }
    ride(c);
    lastKey = now();
    wake();
  }

  function land(ch, col, row) {
    typed++;
    flow = Math.min(1, flow + FLOW_KEY);
    if (ch !== ' ') ghost(ch, col, row);
    const f = flavour(), x = cx(col) + cell.w / PX / 2, base = cy(row + 1);
    // seeds hop out of the letter: one or two, a small fountain in full flow
    const n = ch === ' ' ? 0 : 1 + Math.floor(flow * 3 + Math.random());
    for (let i = 0; i < n; i++) {
      const colour = flow > 0.85 && Math.random() < 0.5 ? FLAVOURS[pick(FLAVOUR_ORDER)].b : Math.random() < 0.45 ? '#ffd45c' : f.b;
      bit({ x, y: base - 5, vx: (Math.random() - 0.5) * 46, vy: -34 - Math.random() * 30 - flow * 16, life: 0.55 + Math.random() * 0.3, colour, size: Math.random() < 0.3 ? 2 : 1 });
    }
    // and something grows where it landed
    const flower = ch !== ' ' && Math.random() < 0.1 + flow * 0.3;
    sprouts.set(col, {
      x: cx(col), w: Math.max(3, Math.round(cell.w / PX)), base: Math.round(base), born: now(), seed: Math.random(),
      flower: flower ? (flow > 0.6 ? FLAVOURS[pick(FLAVOUR_ORDER)].b : pick([f.b, '#fff6d8', '#f29ac2'])) : null,
    });
    click(ch === ' ');
  }

  // The letter itself, big and bright for a moment, shrinking into the one the terminal drew.
  // Paler than the mochi, which is right beside it.
  function ghost(ch, col, row) {
    const s = ghosts.length < 10 ? layer.appendChild(document.createElement('span')) : ghosts.shift();
    ghosts.push(s);
    s.textContent = ch;
    s.style.cssText = `left:${cell.x + col * cell.w}px;top:${cell.y + row * cell.h}px;width:${cell.w}px;height:${cell.h}px;line-height:${cell.h}px;color:${shadeHex(flavour().b, 0.55)}`;
    s.getAnimations?.().forEach((a) => a.cancel());
    const big = 1.4 + flow * 0.35;
    s.animate?.([{ transform: `translateY(-1px) scale(${big})`, opacity: 1 }, { transform: 'translateY(0) scale(1)', opacity: 0 }], { duration: 210, easing: 'cubic-bezier(.2,.8,.3,1)', fill: 'both' });
  }

  function rubOut(c) {
    seen = null;
    const gone = sprouts.get(c.x - 1);
    sprouts.delete(c.x - 1);
    for (let i = 0; i < (gone ? 4 : 2); i++) bit({ x: cx(c.x) - 1, y: cy(c.y + 1) - 2, vx: (Math.random() - 0.5) * 34, vy: -12 - Math.random() * 16, life: 0.3, colour: pick(['#8b6a4a', '#a07f5c', '#6f5238']), size: 1 });
    flow = Math.max(0, flow - FLOW_KEY * 2);
    ride({ x: c.x - 1, y: c.y });
    lastKey = now();
    wake();
  }

  // The line wrapped: like a carriage return, what grew on the old one is let go.
  function newLine() {
    scatter(0.4);
    rider = null;
    if (Sound.on) tone(2637, 0, { gain: 0.016, dur: 0.4 });
  }

  // Enter: a gust runs along the line, every flower goes up in petals, and the mochi leaps after.
  function send() {
    if (!(cell = cell || measure())) return;
    scatter(1);
    if (rider) Object.assign(rider, { leapAt: now(), hopAt: -1 });
    flow *= 0.5;
    lastKey = now();
    if (Sound.on) [1046.5, 1568].forEach((f, i) => tone(f, i * 0.06, { gain: 0.03, dur: 0.3, type: 'triangle' }));
    wake();
  }
  function scatter(force) {
    const from = Math.min(...sprouts.keys());
    for (const [col, s] of sprouts) {
      const n = s.flower ? 4 : Math.random() < 0.5 ? 1 : 0;
      for (let i = 0; i < n; i++) {
        bit({ x: s.x + Math.random() * s.w, y: s.base - 4, vx: 18 + Math.random() * 46 * force, vy: -(20 + Math.random() * 62) * force, life: 0.7 + Math.random() * 0.6, wait: (col - from) * 0.006, colour: s.flower || '#8fbf5f', size: s.flower ? 2 : 1, float: true });
      }
    }
    sprouts.clear();
  }

  // The tiny mochi on the caret: it hops to each new letter, where there's room to stand.
  function ride(c) {
    const x = Math.round(cx(c.x) + cell.w / PX / 2 - 3), y = Math.round(cy(c.y)) - 6;
    const room = c.y > 0 && clearAbove(rowText(c.y - 1, Math.max(0, c.x - 2), c.x + 2));
    if (!room || typed < 3) return void (rider = null);
    if (!rider || rider.leapAt) rider = { x, y, tx: x, ty: y, hopAt: now(), upAt: now(), seed: Math.random() * 6 };
    else Object.assign(rider, { tx: x, ty: y, hopAt: now() });
  }

  function bit(b) {
    if (bits.length < MAX_BITS) bits.push({ age: 0, wait: 0, ph: Math.random() * 6, ...b });
  }

  function click(space) {
    if (!Sound.on || performance.now() - lastClick < 45) return;
    lastClick = performance.now();
    tone(space ? 900 : 1500 + Math.random() * 500, 0, { gain: 0.012, dur: space ? 0.04 : 0.025, type: 'square', drop: 0.5 });
  }

  function wake() {
    if (raf) return;
    last = performance.now();
    raf = requestAnimationFrame(frame);
  }
  function frame(ms) {
    raf = 0;
    const dt = Math.min(0.05, Math.max(0, (ms - last) / 1000)), t = now();
    last = ms;
    step(dt, t);
    g.clearRect(0, 0, canvas.width, canvas.height);
    draw(t);
    if (bits.length || sprouts.size || rider) raf = requestAnimationFrame(frame);
  }

  function step(dt, t) {
    flow = flowAfter(flow, dt);
    for (const b of bits) {
      if (b.wait > 0) {
        b.wait -= dt;
        continue;
      }
      b.age += dt;
      b.vy += (b.float ? GRAVITY * 0.28 : GRAVITY) * dt;
      if (b.float) b.vx += Math.sin(b.age * 9 + b.ph) * 60 * dt;
      b.x += b.vx * dt;
      b.y += b.vy * dt;
    }
    bits = bits.filter((b) => b.age < b.life);
    const idle = t - lastKey;
    if (idle > IDLE + 0.5) sprouts.clear();
    if (rider) {
      const k = 1 - Math.exp(-dt * 26);
      rider.x += (rider.tx - rider.x) * k;
      rider.y += (rider.ty - rider.y) * k;
      if (rider.leapAt ? t - rider.leapAt > 0.7 : idle > IDLE + 0.3) rider = null;
    }
    if (idle > IDLE + 0.5) typed = 0;
  }

  function draw(t) {
    const sink = Math.max(0, Math.min(1, (t - lastKey - IDLE) / 0.4)); // 0 standing .. 1 gone
    for (const s of sprouts.values()) {
      const up = Math.min(1, (t - s.born) / 0.16) * (1 - sink);
      const sway = Math.sin(t * 5 + s.seed * 6) > 0.6 ? 1 : 0;
      const x = Math.round(s.x);
      for (let i = 0; i < s.w; i += 2) {
        const h = Math.round((1 + ((s.seed * 97 + i * 5) % 2)) * up);
        if (h <= 0) continue;
        g.fillStyle = (i + Math.floor(s.seed * 4)) % 4 ? '#5f8f3e' : '#86b35a';
        g.fillRect(x + i, s.base - h + 1, 1, h);
      }
      if (s.flower && up > 0.5) {
        const fx = x + 1 + sway, fy = s.base - 1;
        g.fillStyle = s.flower;
        g.fillRect(fx - 1, fy, 3, 1);
        g.fillRect(fx, fy - 1, 1, 3);
        g.fillStyle = '#fff3c4';
        g.fillRect(fx, fy, 1, 1);
      }
    }
    for (const b of bits) {
      if (b.wait > 0) continue;
      g.globalAlpha = Math.min(1, ((b.life - b.age) / b.life) * 2);
      g.fillStyle = b.colour;
      g.fillRect(Math.round(b.x), Math.round(b.y), b.size, b.float && Math.sin(b.age * 14 + b.ph) > 0 ? 1 : b.size);
    }
    g.globalAlpha = 1;
    if (rider) drawRider(t);
  }

  function drawRider(t) {
    const spr = miniSprite(plotOf().flavour);
    let y = rider.y, x = rider.x;
    if (rider.leapAt) {
      // off after the message: up, over and away
      const k = (t - rider.leapAt) / 0.7;
      x += k * 34;
      y -= Math.sin(k * Math.PI * 0.8) * 20;
      g.globalAlpha = Math.max(0, Math.min(1, (1 - k) * 2));
    } else {
      const hop = (t - rider.hopAt) / 0.14;
      if (hop < 1) y -= Math.sin(hop * Math.PI) * 3;
      const down = Math.max(0, Math.min(1, (t - lastKey - IDLE) / 0.3)), up = Math.min(1, (t - rider.upAt) / 0.12);
      const show = Math.round(7 * up * (1 - down)); // peeks up from behind the line, and back down
      if (show > 0) g.drawImage(spr, 0, 0, 7, show, Math.round(x), Math.round(y) + 7 - show, 7, show);
      return;
    }
    g.drawImage(spr, Math.round(x), Math.round(y));
    g.globalAlpha = 1;
  }

  const subs = [term.onData(input), term.onWriteParsed(shown), term.onResize(reset)];
  const sized = new ResizeObserver(() => (cell = null));
  sized.observe(el);
  return {
    reset,
    dispose() {
      subs.forEach((s) => s?.dispose?.());
      sized.disconnect();
      cancelAnimationFrame(raf);
      layer.remove();
    },
  };
}

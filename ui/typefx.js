// Typing effects: the terminal as a typewriter on fire. Each letter you type strikes the page
// white-hot, throws sparks, and cools through orange into the one the terminal drew. The quicker
// your rhythm the harder it strikes, the wider it glows and the longer it burns; Enter sends the
// line up in embers.
//
// Nothing is guessed: a letter only strikes once the terminal has really shown it left of the
// caret, so menus, permission prompts and pastes stay still. Letters that arrive together strike
// one after another, as keys do. The letters and their glow are elements the browser animates by
// itself; the sparks are on a small canvas (one canvas px = PX screen px) that only runs while
// something is moving.

import { Sound, knock, tone } from './rewards.js';
import { TypeFx } from './state.js';

export const PX = 2; // css px per effect pixel
export const PENDING_MS = 500; // a key not shown by then was never going to be
const STRIKE = 0.11; // s for a letter to come down on the page
const APART = 0.028; // s between letters that arrive together, the last no later than LATEST
const LATEST = 0.12;
const COOL = 0.75; // s a letter stays hot, and how much longer at full speed
const COOL_MORE = 0.55;
const MAX_BITS = 420;
const MAX_LETTERS = 80;
const MAX_LINE = 160;
const GRAVITY = 210; // effect px / s^2
// Seconds between keys: at SLOW there is no rhythm yet, at QUICK you're flying.
const SLOW = 0.32;
const QUICK = 0.1;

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

// Flow: how fast you're going, 0..1. Each key moves it towards what its gap to the last one says.
/** @param {number} flow @param {number} gap seconds since the last key */
export function flowAfterKey(flow, gap) {
  const quick = Math.max(0, Math.min(1, (SLOW - gap) / (SLOW - QUICK)));
  return flow + (quick - flow) * 0.22;
}

/** When the next letter strikes: at once, or a moment after the last one. */
/** @param {number} last when the last one strikes @param {number} now */
export const strikeAt = (last, now) => Math.min(Math.max(last + APART, now), now + LATEST);

// Fire by its heat: 1 is white-hot, 0 is out.
const RAMP = [
  [0, 96, 24, 12],
  [0.2, 196, 52, 16],
  [0.45, 255, 112, 20],
  [0.7, 255, 168, 48],
  [0.88, 255, 220, 130],
  [1, 255, 250, 226],
];
/** @param {number} heat */
export function fire(heat) {
  const h = Math.max(0, Math.min(1, heat));
  const i = Math.min(RAMP.length - 2, RAMP.filter((r) => r[0] <= h).length - 1);
  const [a, b] = [RAMP[i], RAMP[i + 1]], k = (h - a[0]) / (b[0] - a[0]);
  return `rgb(${[1, 2, 3].map((c) => Math.round(a[c] + (b[c] - a[c]) * k)).join(',')})`;
}

const calm = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * Watch a terminal and draw over it.
 * @param {any} term the xterm.js terminal
 * @param {HTMLElement} el the element it was opened in
 */
export function attachTypeFx(term, el) {
  const layer = document.createElement('div');
  layer.className = 'typefx';
  const page = layer.appendChild(document.createElement('div')); // under the light
  const glows = layer.appendChild(document.createElement('div'));
  const canvas = layer.appendChild(document.createElement('canvas'));
  const letters = layer.appendChild(document.createElement('div'));
  el.appendChild(layer);
  const g = canvas.getContext('2d');

  let pending = '', pendingAt = 0, typed = 0, flow = 0, lastKey = -1e9, lastStrike = -1e9;
  /** @type {{ x: number, y: number } | null} the caret when we last looked */
  let seen = null;
  /** @type {{ w: number, h: number, x: number, y: number } | null} a cell's size and the first one's corner, css px */
  let cell = null;
  /** @type {any[]} */
  let bits = [];
  /** @type {{ ch: string, col: number, row: number, cells: number, at: number, cool: number, flow: number, struck: boolean, els: HTMLElement[] }[]} */
  let hot = [];
  /** @type {[number, number][]} where the letters of this line are */
  let line = [];
  let raf = 0, last = 0, lastClick = 0;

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
    line = [];
    pending = '';
    typed = 0;
    seen = null;
    cool(() => false);
    wake();
  }

  // A cell's corner in effect px.
  const cx = (col) => (cell.x + col * cell.w) / PX;
  const cy = (row) => (cell.y + row * cell.h) / PX;

  function caret() {
    const b = term.buffer.active;
    return b.viewportY === b.baseY ? { x: b.cursorX, y: b.cursorY } : null; // scrolled back: not in view
  }
  const lineAt = (row) => term.buffer.active.getLine(term.buffer.active.viewportY + row);

  // Keep only the letters `stays` says yes to.
  /** @param {(l: { ch: string, col: number, row: number }) => boolean} stays */
  function cool(stays) {
    hot = hot.filter((l) => {
      if (stays(l)) return true;
      l.els.forEach((e) => e.remove());
      return false;
    });
  }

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
    // how close together the keys come is the rhythm, however the screen keeps up
    flow = flowAfterKey(flow, now() - lastKey);
    lastKey = now();
  }

  // The terminal has new text on it: has anything we're waiting for shown up?
  function shown() {
    // the program may have moved or replaced a letter since
    if (hot.length) cool((l) => lineAt(l.row)?.getCell(l.col)?.getChars() === l.ch);
    if (!pending) return;
    if (performance.now() - pendingAt > PENDING_MS) return void (pending = '');
    const c = caret();
    if (!c || (seen && seen.x === c.x && seen.y === c.y)) return;
    const n = landed(pending, lineAt(c.y)?.translateToString(false, 0, c.x) ?? '');
    if (!n) return;
    cell = cell || measure();
    if (!cell) return;
    // (a prompt box that grows upward keeps the caret on its row, so going back left tells too)
    if (seen && typed && (seen.y !== c.y || c.x < seen.x)) newLine();
    seen = c;
    const chars = [...pending.slice(0, n)];
    pending = pending.slice(n);
    // where each stands, from the caret back
    const places = [];
    let col = c.x;
    for (const ch of chars.reverse()) {
      const cells = lineAt(c.y)?.getCell(col - 1)?.getWidth() === 0 ? 2 : 1;
      col -= cells;
      if (col < 0) break;
      places.unshift({ ch, col, cells });
    }
    for (const p of places) land(p.ch, p.col, c.y, p.cells);
    wake();
  }

  function land(ch, col, row, cells) {
    typed++;
    if (ch === ' ') return click(true);
    const at = (lastStrike = strikeAt(lastStrike, now()));
    cool((l) => l.col !== col || l.row !== row);
    if (hot.length >= MAX_LETTERS) cool((l) => l !== hot[0]);
    const l = { ch, col, row, cells, at, flow, cool: COOL + COOL_MORE * flow, struck: false, els: [] };
    l.els = drawn(l, at - now());
    hot.push(l);
    if (line.length < MAX_LINE) line.push([col, row]);
  }

  // A letter's elements, animated from `wait` seconds on: a flash of light and its slow glow, a
  // bare page under it while it comes down, and the letter, large and white, slamming into place.
  function drawn(l, wait) {
    const left = cell.x + l.col * cell.w, top = cell.y + l.row * cell.h, w = l.cells * cell.w;
    const put = (to, cls, css) => {
      const e = to.appendChild(document.createElement('i'));
      e.className = cls;
      e.style.cssText = css;
      return e;
    };
    const box = `left:${left}px;top:${top}px;width:${w}px;height:${cell.h}px;line-height:${cell.h}px`;
    const delay = Math.max(0, wait) * 1000, cooling = l.cool * 1000, f = l.flow;
    const big = 54 + f * 48, bright = 0.76 + f * 0.24;
    const glow = put(glows, 'glow', `left:${left + w / 2 - big / 2}px;top:${top + cell.h / 2 - big * 0.4}px;width:${big}px;height:${big * 0.8}px`);
    const ember = 0.16 + f * 0.14, rest = (34 + f * 22) / big;
    glow.animate(
      [
        { opacity: bright, transform: 'scale(1)', offset: 0 },
        { opacity: ember + bright * 0.33, transform: `scale(${rest + (1 - rest) * 0.33})`, offset: 100 / cooling },
        { opacity: ember * 0.7, transform: `scale(${rest})`, offset: 300 / cooling },
        { opacity: ember * 0.2, transform: `scale(${rest})`, offset: 0.6 },
        { opacity: 0, transform: `scale(${rest})`, offset: 1 },
      ],
      { duration: cooling, delay, fill: 'both' },
    );
    if (delay) glow.animate([{ visibility: 'hidden' }, { visibility: 'hidden' }], { duration: delay });
    const els = [glow];
    if (lineAt(l.row)?.getCell(l.col)?.isBgDefault()) {
      const bare = put(page, 'bare', box);
      bare.animate([{ opacity: 1 }, { opacity: 1 }], { duration: delay + STRIKE * 1000 });
      els.push(bare);
    }
    const e = put(letters, 'hot', box);
    e.textContent = l.ch;
    const from = 1.55 + f * 0.6;
    // it falls faster and faster, squashes a little as it hits, and springs back
    e.animate(
      [
        { transform: `translateY(${-(from - 1) * 7}px) scale(${from})`, easing: 'cubic-bezier(.5,0,.9,.6)', offset: 0 },
        { transform: 'scale(0.88)', offset: 0.6 },
        { transform: 'none', offset: 1 },
      ],
      { duration: STRIKE * 1000, delay, fill: 'backwards' },
    );
    e.animate(
      [1, 0.88, 0.7, 0.45, 0.25].map((h) => ({ color: fire(h), opacity: 1, offset: 1 - h })).concat({ color: fire(0), opacity: 0, offset: 1 }),
      { duration: cooling, delay, fill: 'forwards' },
    );
    if (delay) e.animate([{ visibility: 'hidden' }, { visibility: 'hidden' }], { duration: delay });
    els.push(e);
    return els;
  }

  // The hammer hits the page: a fan of sparks, and an ember or two that hang in the air.
  function burst(l) {
    const x = cx(l.col + l.cells / 2), y = cy(l.row + 0.62);
    for (let i = 7 + Math.floor(l.flow * 9 + Math.random()); i > 0; i--) {
      const angle = -Math.PI * (0.08 + 0.84 * Math.random()), speed = 34 + Math.random() * (46 + l.flow * 60);
      bit({ x, y, vx: Math.cos(angle) * speed, vy: Math.sin(angle) * speed, life: 0.22 + Math.random() * (0.24 + l.flow * 0.16), size: Math.random() < 0.3 ? 2 : 1, heat: 0.8 + Math.random() * 0.2 });
    }
    for (let i = Math.floor(l.flow * 2.4 + Math.random() * 1.3); i > 0; i--) ember(l.col, l.row, 0);
  }

  // A glowing speck that rises off a letter and winks out.
  function ember(col, row, wait) {
    bit({ x: cx(col + Math.random()), y: cy(row + 0.3), vx: (Math.random() - 0.5) * 14, vy: -10 - Math.random() * 22, life: 0.5 + Math.random() * 0.7, wait, heat: 0.55 + Math.random() * 0.3, rises: true });
  }

  // A letter was deleted: it goes out in a wisp of smoke.
  function rubOut(c) {
    seen = null;
    const col = Math.max(0, c.x - 1);
    cool((l) => l.row !== c.y || l.col < col);
    line = line.filter(([x, y]) => x !== col || y !== c.y);
    for (let i = 0; i < 3; i++) bit({ x: cx(col + Math.random()), y: cy(c.y + 0.6), vx: (Math.random() - 0.5) * 12, vy: -10 - Math.random() * 14, life: 0.35, rises: true });
    flow *= 0.8;
    wake();
  }

  // The line wrapped: a typewriter's bell, and nothing is left burning on the old one.
  function newLine() {
    cool(() => false);
    line = [];
    if (Sound.on) tone(2637, 0, { gain: 0.016, dur: 0.4 });
  }

  // Enter: the carriage flies back and the line goes up in embers behind it.
  function send() {
    cool(() => false);
    if (!(cell = cell || measure())) return;
    line.forEach(([col, row], i) => {
      ember(col, row, i * 0.004);
      if (Math.random() < 0.6) ember(col, row, i * 0.004);
    });
    line = [];
    flow *= 0.5;
    seen = null;
    if (Sound.on) {
      // it runs back over its teeth and stops
      for (let i = 0; i < 7; i++) knock(5200 - i * 260, i * 0.017, { gain: 0.02, dur: 0.012 });
      knock(1800, 0.125, { gain: 0.045, dur: 0.04 });
      tone(120, 0.125, { gain: 0.05, dur: 0.08, type: 'triangle', drop: 0.6 });
    }
    wake();
  }

  function bit(b) {
    if (bits.length < MAX_BITS) bits.push({ age: 0, wait: 0, heat: 0, size: 1, ph: Math.random() * 6, ...b });
  }

  // A typewriter: the snap of the type on paper, and the body of the machine under it.
  function click(space) {
    if (!Sound.on || performance.now() - lastClick < 45) return;
    lastClick = performance.now();
    if (space) {
      knock(1500, 0, { gain: 0.03, dur: 0.03 });
      return tone(140, 0, { gain: 0.045, dur: 0.06, type: 'triangle', drop: 0.6 });
    }
    const by = 0.88 + Math.random() * 0.24;
    knock(9000 * by, 0, { gain: 0.045, dur: 0.016 });
    knock(2300 * by, 0, { gain: 0.03, dur: 0.03 });
    tone(230 * by, 0, { gain: 0.035, dur: 0.045, type: 'triangle', drop: 0.6 });
  }

  function wake() {
    if (raf) return;
    last = performance.now();
    raf = requestAnimationFrame(frame);
  }
  function frame(ms) {
    raf = 0;
    const dt = Math.min(0.05, Math.max(0, (ms - last) / 1000));
    last = ms;
    step(dt, now());
    g.clearRect(0, 0, canvas.width, canvas.height);
    draw();
    if (bits.length || hot.length) raf = requestAnimationFrame(frame);
  }

  function step(dt, t) {
    if (t - lastKey > SLOW) flow *= Math.exp(-dt * 2.2);
    for (const b of bits) {
      if (b.wait > 0) {
        b.wait -= dt;
        continue;
      }
      b.age += dt;
      if (b.rises) {
        b.vx += Math.sin(b.age * 8 + b.ph) * 46 * dt;
        b.vy -= 9 * dt;
      } else {
        b.vy += GRAVITY * dt;
        b.vx *= Math.exp(-dt * 1.8);
      }
      b.x += b.vx * dt;
      b.y += b.vy * dt;
    }
    bits = bits.filter((b) => b.age < b.life);
    cool((/** @type {any} */ l) => t < l.at + l.cool);
    if (!cell) return;
    for (const l of hot) {
      if (!l.struck && l.at <= t) {
        l.struck = true;
        burst(l);
        click(false);
      }
      // at speed the line keeps burning behind you
      if (l.struck && 1 - (t - l.at) / l.cool > 0.35 && Math.random() < Math.max(0, l.flow - 0.35) * 5 * dt) ember(l.col, l.row, 0);
    }
  }

  // The sparks.
  function draw() {
    for (const b of bits) {
      if (b.wait > 0) continue;
      const left = 1 - b.age / b.life, see = Math.min(1, left * 2.5);
      if (!b.heat) {
        g.globalAlpha = see * 0.4;
        g.fillStyle = '#8a8078';
        g.fillRect(Math.round(b.x), Math.round(b.y), b.size, b.size);
        continue;
      }
      if (!b.rises && left > 0.4) {
        // a fast spark leaves a streak
        g.globalAlpha = see * 0.6;
        g.fillStyle = fire(b.heat * left * 0.6);
        g.fillRect(Math.round(b.x - b.vx * 0.016), Math.round(b.y - b.vy * 0.016), 1, 1);
      }
      g.globalAlpha = see;
      // an ember flickers as it goes
      g.fillStyle = fire(b.heat * (0.25 + 0.75 * left) * (b.rises ? 0.82 + 0.18 * Math.sin(b.age * 30 + b.ph) : 1));
      g.fillRect(Math.round(b.x), Math.round(b.y), b.size, b.size);
    }
    g.globalAlpha = 1;
  }

  const subs = [term.onData(input), term.onWriteParsed(shown), term.onResize(reset), term.onScroll(() => cool(() => false))];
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

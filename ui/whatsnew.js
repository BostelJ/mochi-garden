// After an update, one card saying what's new since the version you last opened (changelog.js):
// a little parade of mochis over the grass, then each big change with its picture, then the small
// ones. A first install shows nothing: there's no "before" to compare with.

import { changesSince } from './changelog.js';
import { harvestChime } from './harvest.js';
import { grassSprite } from './sidebar.js';
import { FLAVOUR_ORDER, mochiSprite } from './sprites.js';
import { appVersion } from './tauri.js';

const SEEN = 'mg.seenVersion';

/** `force`: show the changes since that version and remember nothing (MOCHI_WHATSNEW, for a look). */
export async function showWhatsNew(force) {
  const now = await appVersion().catch(() => null);
  if (!now) return;
  let seen = force || null;
  if (!force) {
    try {
      seen = localStorage.getItem(SEEN);
      localStorage.setItem(SEEN, now);
    } catch {}
    if (!seen || seen === now) return;
  }
  renderWhatsNew(now, seen);
}

/** @param {string} tag @param {string} [cls] @param {string} [text] */
function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

/** @param {HTMLCanvasElement | HTMLImageElement} src @param {number} w @param {number} h */
function pixels(src, w, h) {
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  c.getContext('2d')?.drawImage(src, 0, 0);
  return c;
}

// The three lights, live, with what each one means.
function lightsDemo() {
  const box = el('div', 'wn-legend');
  for (const [cls, mark, label] of [['green', '', 'working'], ['orange', '!', 'needs you'], ['gold', '!', "finished, you haven't looked yet"], ['red', '', 'all done']]) {
    const row = el('div', 'sess wn-light-row');
    row.append(el('span', `light ${cls}`, mark), el('span', '', label));
    box.appendChild(row);
  }
  return box;
}

/** The card for an update from `seen` to `now`; shows nothing if the log has nothing between. */
export function renderWhatsNew(now, seen) {
  const changes = changesSince(seen, now).slice(0, 3);
  if (!changes.length) return;
  const back = el('div', 'modal-back wn-back');
  const card = el('div', 'wn');

  // the banner: every flavour hopping over the grass, and the version
  const banner = el('div', 'wn-banner');
  const parade = el('div', 'wn-parade');
  FLAVOUR_ORDER.forEach((f, i) => {
    const m = pixels(mochiSprite(f, 'idle'), 13, 11);
    m.style.animationDelay = `${-i * 110}ms`;
    parade.appendChild(m);
  });
  const grass = pixels(grassSprite(), 160, 9);
  grass.className = 'wn-grass';
  banner.append(el('div', 'wn-kicker', 'your garden grew'), el('div', 'wn-version', `v${now}`), parade, grass);
  card.appendChild(banner);

  const body = el('div', 'wn-body');
  for (const c of changes) {
    if (changes.length > 1) body.appendChild(el('div', 'wn-v', `v${c.version}`));
    body.appendChild(el('div', 'wn-headline', c.headline));
    for (const f of c.features) {
      const row = el('div', 'wn-feature');
      const text = el('div', 'wn-text');
      text.append(el('div', 'wn-title', f.title), el('div', 'wn-desc', f.text));
      if (f.before && f.after) {
        const ba = el('div', 'wn-ba');
        ba.append(el('s', '', f.before), el('span', 'wn-arrow', '→'), el('b', '', f.after));
        text.appendChild(ba);
      }
      if (f.demo === 'lights') text.appendChild(lightsDemo());
      row.appendChild(text);
      if (f.img) {
        const shot = el('div', 'wn-shot');
        const img = /** @type {HTMLImageElement} */ (el('img'));
        img.src = f.img;
        img.alt = f.title;
        shot.appendChild(img);
        row.appendChild(shot);
      }
      body.appendChild(row);
    }
    if (c.small.length) {
      const small = el('div', 'wn-small');
      for (const [what, how] of c.small) {
        const item = el('div', 'wn-small-item');
        item.append(el('b', '', what), ` ${how}`);
        small.appendChild(item);
      }
      body.appendChild(small);
    }
  }
  card.appendChild(body);

  const foot = el('div', 'modal-buttons');
  const ok = el('button', 'primary', '[ lovely ]');
  const close = () => {
    back.remove();
    document.removeEventListener('keydown', onKey, true);
  };
  /** @param {KeyboardEvent} e */
  const onKey = (e) => {
    if (e.key === 'Escape' || e.key === 'Enter') {
      e.preventDefault();
      close();
    }
  };
  ok.onclick = close;
  back.onclick = (e) => e.target === back && close();
  document.addEventListener('keydown', onKey, true);
  foot.appendChild(ok);
  card.appendChild(foot);
  back.appendChild(card);
  document.body.appendChild(back);
  ok.focus();
  harvestChime();
}

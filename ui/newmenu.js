// The [+] menu: where a new session starts. A plain one (in the home folder), a folder picked
// from the system's own dialog, or one of the folders worked in lately: every folder a Claude
// Code prompt was sent from, newest first (lib.rs recent_projects), plus the ones picked here.

import { newSession } from './sessions.js';
import { ago, potSprite, projectFlavour, projectName, shortPath } from './sidebar.js';
import { FLAVOURS, OUTLINE, gridCanvas, mochiSprite } from './sprites.js';
import { $, tabs, ui } from './state.js';
import { invoke } from './tauri.js';

/** @typedef {{ path: string, at: number }} Recent a folder and when it was last worked in (ms) */

/** How many recent folders the menu shows. */
export const RECENT_MAX = 7;

const same = (a, b) => a.replace(/[\\/]+$/, '') === b.replace(/[\\/]+$/, '');

// The lists as one: each folder once, at its latest time, newest first.
/** @param {Recent[][]} lists @returns {Recent[]} */
export function mergeRecent(...lists) {
  /** @type {Recent[]} */
  const out = [];
  for (const r of lists.flat()) {
    if (!r || !r.path) continue;
    const had = out.find((o) => same(o.path, r.path));
    if (had) had.at = Math.max(had.at, r.at || 0);
    else out.push({ path: r.path, at: r.at || 0 });
  }
  return out.sort((a, b) => b.at - a.at);
}

// The folder a project folder sits in, the way the menu says it: "~/code" for ~/code/skyline.
export function parentPath(path) {
  const short = shortPath(path).replace(/[\\/]+$/, '');
  const cut = Math.max(short.lastIndexOf('/'), short.lastIndexOf('\\'));
  return cut > 0 ? short.slice(0, cut) : cut === 0 ? '/' : '';
}

// Folders picked with "open folder…": a folder nobody has sent a prompt from yet is in nobody's
// history, so the menu keeps its own short list too.
/** @returns {Recent[]} */
function loadPicked() {
  try {
    return JSON.parse(localStorage.getItem('mg.picked') || '[]');
  } catch {
    return [];
  }
}
function rememberPick(path) {
  try {
    localStorage.setItem('mg.picked', JSON.stringify(mergeRecent([{ path, at: Date.now() }], loadPicked()).slice(0, 20)));
  } catch {}
}

/** @type {Recent[]} what recent_projects last said, so the menu opens with its rows in place */
let heard = [];
export async function refreshRecent() {
  const list = await invoke('recent_projects').catch(() => null);
  if (Array.isArray(list)) heard = list;
  return heard;
}

// A folder, for "open folder…".
const FOLDER = [
  '.oooo......',
  'oddddo.....',
  'odddddoooo.',
  'oFFFFFFFFFo',
  'oFFFFFFFFFo',
  'oFFFFFFFFFo',
  'oFFFFFFFFso',
  'oFsssssssso',
  '.ooooooooo.',
];
let folderCanvas = null;
function folderSprite() {
  folderCanvas ||= gridCanvas(FOLDER, (ch) => ({ o: OUTLINE, F: FLAVOURS.mango.b, d: FLAVOURS.mango.s, s: FLAVOURS.mango.s })[ch]);
  return folderCanvas;
}

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
function copyOf(src) {
  const c = document.createElement('canvas');
  c.width = src.width;
  c.height = src.height;
  c.getContext('2d').drawImage(src, 0, 0);
  return c;
}

/** @type {{ close: () => void } | null} the menu, while it is open */
let open = null;
export const closeNewMenu = () => open?.close();

// The [+] that is on screen right now (the keyboard's way in has no button of its own).
function plusButton() {
  for (const sel of ['#path .head .add', '#new2', '#new']) {
    const b = $(sel);
    if (b && b.getClientRects && b.getClientRects().length) return b;
  }
  return null;
}

/** Open the menu under a [+] (or close it, if it is open). */
export function toggleNewMenu(anchor) {
  if (open) return open.close();
  anchor = anchor || plusButton();
  const now = Date.now();
  /** @type {{ kind: string, path?: string, node: HTMLElement }[]} */
  let rows = [];
  let at = 0;

  const menu = el('div', 'nm');
  menu.tabIndex = -1;
  menu.setAttribute('role', 'menu');
  const list = el('div', 'nm-list');
  const foot = el('div', 'nm-foot');
  foot.append(el('span', '', '↑↓ choose'), el('span', '', 'enter open'), el('span', '', 'esc close'));
  menu.append(list, foot);

  const mark = () => rows.forEach((r, i) => r.node.classList.toggle('on', i === at));
  const row = (kind, icon, name, hint, path) => {
    const node = el('div', `nm-row ${kind}`);
    node.setAttribute('role', 'menuitem');
    const text = el('span', 't');
    text.appendChild(el('b', '', name));
    node.append(icon, text);
    if (hint) node.appendChild(el('span', 'hint', hint));
    const i = rows.length;
    node.onmousemove = () => {
      if (at !== i) {
        at = i;
        mark();
      }
    };
    node.onclick = () => choose(i);
    rows.push({ kind, path, node });
    return { node, text };
  };
  const draw = () => {
    const recent = mergeRecent(heard, loadPicked()).slice(0, RECENT_MAX);
    rows = [];
    list.textContent = '';
    row('new', copyOf(mochiSprite('terracotta', 'idle')), 'new session', '').text.appendChild(el('span', 'in', 'in ~'));
    row('open', copyOf(folderSprite()), 'open folder…', '');
    for (const r of rows) list.appendChild(r.node);
    if (recent.length) list.appendChild(el('div', 'nm-cap', 'recent'));
    for (const r of recent) {
      const name = projectName(r.path);
      const made = row('recent', copyOf(potSprite(projectFlavour(name))), name, r.at ? ago(now - r.at) : '', r.path);
      made.text.appendChild(el('span', 'in', parentPath(r.path)));
      made.node.title = shortPath(r.path);
      list.appendChild(made.node);
    }
    at = Math.min(at, rows.length - 1);
    mark();
  };

  const close = () => {
    if (open !== handle) return;
    open = null;
    menu.remove();
    document.removeEventListener('keydown', onKey, true);
    document.removeEventListener('mousedown', onDown, true);
    removeEventListener('blur', close);
    removeEventListener('resize', close);
    anchor?.classList.remove('nm-open');
    tabs.get(ui.activeTab)?.term?.focus(); // back to typing
  };
  const handle = { close };
  async function choose(i) {
    const r = rows[i];
    if (!r) return;
    close();
    if (r.kind === 'new') return newSession();
    if (r.kind === 'recent') return newSession(null, r.path);
    const dir = await invoke('pick_folder').catch(() => null);
    if (!dir) return;
    rememberPick(dir);
    newSession(null, dir);
  }
  const onKey = (e) => {
    if (e.metaKey || e.ctrlKey) return; // not ours (the app's own shortcuts never get here: terminal.js)
    e.stopPropagation();
    e.preventDefault();
    const n = rows.length;
    if (e.key === 'Escape') close();
    else if (e.key === 'Enter') choose(at);
    else if (e.key === 'ArrowDown' || (e.key === 'Tab' && !e.shiftKey)) at = (at + 1) % n;
    else if (e.key === 'ArrowUp' || e.key === 'Tab') at = (at - 1 + n) % n;
    else if (e.key === 'Home') at = 0;
    else if (e.key === 'End') at = n - 1;
    mark();
  };
  const onDown = (e) => {
    if (menu.contains(e.target)) return;
    // the [+] itself closes the menu with its own click
    if (anchor && anchor.contains(e.target)) return;
    close();
  };

  draw();
  document.body.appendChild(menu);
  place(menu, anchor);
  anchor?.classList.add('nm-open');
  open = handle;
  document.addEventListener('keydown', onKey, true);
  document.addEventListener('mousedown', onDown, true);
  addEventListener('blur', close);
  addEventListener('resize', close);
  menu.focus();
  // what it opened with was the last answer; the folders may have moved on since
  const was = JSON.stringify(heard);
  refreshRecent().then(() => {
    if (open !== handle || JSON.stringify(heard) === was) return;
    draw();
    place(menu, anchor);
  });
}

// Under its button: from the button's left edge (from its right edge where that would run off
// the window), or centred under a button wider than a [+]. Kept inside the window.
function place(menu, anchor) {
  const gap = 6, edge = 8;
  const w = menu.offsetWidth, h = menu.offsetHeight;
  const a = anchor?.getBoundingClientRect?.();
  let x = a ? a.left : (innerWidth - w) / 2;
  let y = a ? a.bottom + gap : innerHeight * 0.2;
  if (a && a.width > 120) x = a.left + (a.width - w) / 2;
  else if (a && x + w > innerWidth - edge) x = a.right - w;
  if (a && y + h > innerHeight - edge && a.top - gap - h > edge) y = a.top - gap - h; // no room below: above
  menu.style.left = `${Math.round(Math.max(edge, Math.min(x, innerWidth - edge - w)))}px`;
  menu.style.top = `${Math.round(Math.max(edge, y))}px`;
}

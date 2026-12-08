// What a session is called. Your own name for it (right-click a session to rename it) wins;
// otherwise a short name boiled down from Claude Code's AI title (titles.rs), and the raw title
// until that arrives. A mochi that named itself keeps its name in front.

import { projectName } from './sidebar.js';
import { invoke } from './tauri.js';

const asking = new Set(); // plot ids with a short name on its way
export const Titles = { changed: () => {} }; // sessions.js re-renders and saves

/** The session's name alone. @param {Plot} p */
export function nameOf(p) {
  if (p.customTitle) return p.customTitle;
  wantShort(p);
  if (p.shortTitle && p.shortFrom === p.title) return p.shortTitle;
  return p.title || 'new session';
}

/** With the mochi's own name in front, if it picked one. @param {Plot} p */
export function titleOf(p) {
  return p.name ? `${p.name} · ${nameOf(p)}` : nameOf(p);
}

// Ask once for each AI title the session gets; a title already this short stays as it is.
/** @param {Plot} p */
function wantShort(p) {
  const title = p.title;
  if (!title || p.shortFrom === title || asking.has(p.id)) return;
  if (title.length <= 22 && title.split(/\s+/).length <= 3) {
    p.shortTitle = title;
    p.shortFrom = title;
    return;
  }
  asking.add(p.id);
  invoke('short_title', { project: projectName(p.cwd), title, prompt: p.firstPrompt || null })
    .then((/** @type {string | null} */ short) => {
      p.shortFrom = title; // even with no answer, so a failing claude isn't asked again and again
      p.shortTitle = short || title;
      Titles.changed();
    })
    .catch(() => {})
    .finally(() => asking.delete(p.id));
}

/** Your own name for the session; empty goes back to the automatic one. @param {Plot} p */
export function rename(p, text) {
  const t = String(text || '').replace(/\s+/g, ' ').trim().slice(0, 40);
  p.customTitle = t || null;
  Titles.changed();
}

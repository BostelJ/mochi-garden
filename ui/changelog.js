// What changed in each version, newest first: shown once after an update (whatsnew.js). Add the
// new version's entry here before `npm run release` (RELEASING.md); keep each line short.

/**
 * Each version: a headline, its big changes (a picture from ui/art/news, a live demo from
 * whatsnew.js, or a before → after), and small ones as one-liners.
 * @typedef {{ title: string, text: string, img?: string, demo?: 'lights', before?: string, after?: string }} Feature
 * @type {{ version: string, headline: string, features: Feature[], small: [string, string][] }[]}
 */
export const CHANGES = [
  {
    version: '0.1.15',
    headline: 'your typing is on fire',
    features: [
      {
        title: 'Letters that burn',
        text: 'Each letter you type in the terminal strikes the page white-hot, throws sparks and cools through orange. The faster you type, the wider it glows. Enter sends the line up in embers. [ typing ] turns it off.',
      },
    ],
    small: [['Typewriter sounds', 'with [ sound: all ], keys clack and Enter runs the carriage back']],
  },
  {
    version: '0.1.14',
    headline: 'start a session right where you work',
    features: [
      {
        title: 'A menu on [+]',
        text: 'The [+] buttons and Cmd+T now ask where to start: a plain new session, any folder you choose, or one of the folders you worked in lately, newest first. Arrow keys and Enter pick one.',
        img: 'art/news/0.1.14-newmenu.png',
      },
    ],
    small: [],
  },
  {
    version: '0.1.13',
    headline: 'a calmer, prettier sidebar',
    features: [
      {
        title: 'A fresh sidebar',
        text: 'Sessions hang from curling vines, the one you have open sits on a soft tile in its mochi\'s colour, and a working session\'s leaf rustles. A folded project shows one small light per session.',
        img: 'art/news/0.1.13-sidebar.png',
      },
      {
        title: 'Model and effort',
        text: 'Under each session, quietly: the model it runs on and its effort level as five little bars.',
      },
    ],
    small: [],
  },
  {
    // 0.1.10's changes too (0.1.11 was never published): they came out before this card existed
    version: '0.1.12',
    headline: 'see how every session is doing at a glance',
    features: [
      {
        title: 'A light for each session',
        text: "Green while it (or its helpers) work, a shaking orange ! when it needs you, a gold ! when it finished and you haven't looked yet, red when it is all done. A reply that ends by asking you something counts as needing you.",
        img: 'art/news/0.1.10-lights.png',
        demo: 'lights',
      },
      {
        title: 'Short names, or your own',
        text: 'Long titles are boiled down to a few words. Right-click any session to name it yourself.',
        before: 'Steal a city gift scaling experiment',
        after: 'Gift size tuning',
        img: 'art/news/0.1.10-rename.png',
      },
    ],
    small: [
      ["What's new", 'a card like this one after each update'],
      ['Links', 'a plain click opens a link in your browser; a drag still selects'],
      ['Updates', "wait while a session's helpers are still out"],
    ],
  },
  {
    version: '0.1.9',
    headline: 'usage that holds still, and a calendar of your days',
    features: [],
    small: [
      ['Usage bars', 'hold still with several sessions open'],
      ["Fable's bar", "Fable's weekly allowance under the week"],
      ['Reset ready', "a mark while you're holding an unused limit reset"],
      ['Calendar', 'a square a day under the grass, greener the more you used'],
    ],
  },
];

/** -1, 0 or 1, comparing "1.2.3" versions. */
export function compareVersions(a, b) {
  const pa = String(a).split('.').map(Number), pb = String(b).split('.').map(Number);
  for (let i = 0; i < 3; i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) < (pb[i] || 0) ? -1 : 1;
  return 0;
}

/** The entries newer than `seen`, up to and including `now`, newest first. */
export function changesSince(seen, now) {
  return CHANGES.filter((c) => compareVersions(c.version, seen) > 0 && compareVersions(c.version, now) <= 0);
}

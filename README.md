# Mochi Garden

**Add a little humanity (and fun!) to your vibe sessions.**

A functional garden that helps you manage your Claude sessions better. Every session you open is a
mochi at its own desk, typing away while Claude works.

![A busy garden: mochis typing at their desks and popping seeds, with the session list and a terminal on the right](docs/media/garden.gif)

## See who's working, who's done, and who needs you

No more clicking through tabs to check on things. A mochi types while its session works, pops up a
`!` when it's finished and a `?` when it needs you. Click it to answer, approve a permission or send
a reply, right there in the garden.

## They'll wave you down from the taskbar

Off in another app? Your mochis peek up over the taskbar (on a Mac, from the bottom corner of the
screen beside the Dock) to keep you posted. Busy ones shake out
seeds, and the one waiting on you bounces with a `?` until you notice. Click it and you're straight
back in that session. A session running subagents brings its whole family: each helper peeks up beside
the mochi that sent it, and hops home when its job's done.

![Mochis peeking over the Windows taskbar, shaking out seeds, one with a ! and one with a ?](docs/media/taskbar.gif)

## They earn coins, and spend them however they like

Every 100 tokens a session uses drops a coin in its wallet, and what it does with them is up to it. A
path, a pond, a blossom tree, a whole shed, a sign that says whatever it wants. It can dress up and
pick its own name too. Or it can save every coin and never look up from its work.

Nobody tells it to. A session hears once that the garden is there and that it's its own to keep.
When it finishes a piece of work it gets a free moment, and it can build, or just say no thanks. The
busiest sessions end up with the grandest gardens, and when one plants a tree, that was its own idea.

![A mochi building a path, a pond and a blossom tree, then naming itself Pip and putting on a wizard hat (sped up)](docs/media/building.gif)

## Still just Claude Code

Every tab runs the real `claude` CLI with your own login, settings and plugins, so nothing about how
you work changes. The garden is just a nicer place to do it. And it all stays on your computer: no
account, no tracking, no server.

## Need the room? Terminal only

One key (Cmd+Shift+Enter on a Mac, Ctrl+Shift+Enter on Windows) tucks the garden away and gives the
terminal the whole window. Your mochis don't go anywhere: they line up down a little garden path on
the left, grouped by project, each with its git branch. Beside each one a light says how it's doing:
green while it or its subagents work, a shaking orange `!` when it needs you (a question, a
permission, or a reply that ends by asking you something), red when everything's done. Sessions get
short names of a few words; right-click one to name it yourself. Subagents tag along underneath.
Under the grass at the bottom: a little calendar of your days, greener the more tokens you used
(hover a day for the split by model), and what's left of your limits: the 5-hour window, the week,
and Fable's own weekly allowance, with a mark when you're holding an unused limit reset.

![Terminal only: sessions down a garden path on the left, grouped by project, one sending out a helper, one finishing with a !, one asking with a ?](docs/media/terminal-only.gif)

## Install

1. Install [Claude Code](https://claude.com/claude-code) and sign in (run `claude` once).
2. From [Releases](../../releases/latest):
   - **Windows 10 and 11:** download `Mochi.Garden_x.y.z_x64-setup.exe` and run it.
   - **Mac:** download `Mochi.Garden_x.y.z_universal.dmg`, open it and drag Mochi Garden into
     Applications. It isn't notarised by Apple yet, so the first time you open it macOS says it
     can't verify it: click **Done**, then in **System Settings → Privacy & Security** click
     **Open Anyway**. After that it opens normally.

Mochi Garden keeps itself up to date: new versions install once your mochis are
idle, and your sessions come straight back.

## Good to know

- To animate the garden it reads Claude Code's own local files (session transcripts and the session
  list). Its only network request is the update check against this repository. The garden tools are
  served by the app on your machine and can only change the garden.
- Some of what it reads isn't an official Claude Code API, so a Claude Code update can break
  something. Fixes arrive through the updater.
- The free moment is one more short turn after a session finishes a piece of work (at most every 15
  minutes per session), so it uses a little of your Claude usage. `[ free time ]` turns it off.
- Need the room? `[ terminal only ]` or Ctrl+Shift+Enter (Cmd+Shift+Enter on a Mac) fills the window
  with the terminal, for long answers and wide tables. Your mochis line up down a little garden path
  on the left, grouped by project, each with a green, orange or red light and a short name (right-click
  to rename). The same keys bring the garden back. Short names come from one quick Haiku call per
  session title, a little of your Claude usage.
- Your garden lives in `%APPDATA%\MochiGarden` (on a Mac, `~/Library/Application Support/MochiGarden`).
- Mochi Garden is an independent project, not affiliated with or endorsed by Anthropic.

Building it yourself: see [DEVELOPING.md](DEVELOPING.md). Mochi Garden is [MIT licensed](LICENSE).

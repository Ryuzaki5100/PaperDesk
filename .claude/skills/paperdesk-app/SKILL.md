---
name: paperdesk-app
description: Makes a new app (or a large new part of one) for PaperDesk, the pixel desktop that runs in a terminal. Use when somebody wants an app, a client for a web service, a tool or a game inside PaperDesk, wants a website replaced by one, or wants an app there to look, move, sound or run better. Covers the files to touch, the kit, the look, the animation, the small sounds, and the speed every app has to reach.
---

# An app for PaperDesk

PaperDesk draws a desktop as pictures in a terminal. It is used through SSH, often from a phone's hotspot, and runs on a
Raspberry Pi. So an app is good when it looks as if it had always been there, makes one smile, and is fast on a slow line.

## 1. Choose the way

| What it is | Way |
|---|---|
| a service with an API or a command line program | own app on `page.rs`, as `src/github.rs`, `src/spotify.rs` |
| files or a small tool | own app, as in `src/apps.rs`, `src/music.rs`, `src/viewer.rs`, `src/books.rs` (long text, pages as one `Photo`) |
| a service with a command line program that talks in lines of JSON | as `src/talk.rs` (Claude, OpenCode): a thread reads, `tick` collects |
| a service that has only a website, or forbids other clients | the website, dressed: section 8. No Rust is needed |

Never ask for a password or a token, and never draw one. Signing in happens on the service's own page or in its own
program (`gh auth login`), and the app waits for it. Do not build on ways a service forbids.

## 2. The files

1. `src/<name>.rs`: `//!` with two lines on what it is, a struct, `impl App`. Add `mod <name>;` to `src/main.rs`.
2. `src/desk.rs`: a line at `"@github" => (size, Inside::App(Box::new(...)))`; add the command to `alone()` if there is
   never a second window.
3. `src/config.rs`: a line in the list of apps (`("d7-github", app("GitHub", "github", "@github"))`). The key orders them.
   Something not everybody wants is `App { on: false, .. }`, and everything that can be removed has a line in `WARES` in
   `src/store.rs`: name, icon, command, a few words, and the program it needs.
4. `src/icons.rs`: the icon, in `paint()` and in `ALL`: 64 by 64, on a `tile`, out of `Paints` only, so that it follows the
   theme; `step` is its film. A known sign is taken from its real outline (`shape`, as Spotify's), not from memory. Look at
   it at the size of the dock, in night, paper and one more theme.
   `src/canvas.rs`: the simple one for a small or a plain screen, in `icon()` and in the list above it. 32 by 32 dots, at most three tones, readable at a
   glance; give it a `film()` of a few steps that runs when the app starts.
5. Something to count? `badge()` in `src/desk.rs`. Something for the desktop itself? a kind in `src/widgets.rs`.
6. It needs another program? `nix/package.nix`, and a plain sentence in the app when it is missing.
7. `README.md`, and checks (section 7).

## 3. The `App` trait (`src/apps.rs`)

- `draw(&self, pen, id, rect, front)`: only draws. See section 6.
- `key`, `click(n, at, twice)`, `other` (right click), `wheel`, `paste`: change state, give back a `Reply`:
  `Say::Tell` a note, `Web` a page in a window, `Shell(name, command)`, `Copy`, `Set(path, value)` a setting.
- `tick`: twice a second. Collects what the threads brought; `true` only if something looks different.
- `news`: after `tick`, a `Say` nobody clicked for.
- `since`: when the last movement with an end began. It is redrawn until that is over.
- `loops` / `dances`: it moves on and on. `loops` rests when no hand is near, `dances` does not. Only while it is true.
- `drag`: the hand goes on after a click. `name`: the title. `media`, `steer`, `plays`: something that sounds shows up in
  the control center and is steered from there.
- `least`: the smallest size. It must still work there, and without pixels (`p.c.plain()`).

What can be clicked: `p.touch(rect, id, n)`, then `click(n, ..)` is called; `p.over(id, n)` is true under the pointer,
`p.push(id, n)` goes from 1 to 0 after a click. Everything that can be clicked can also be reached with keys.

## 4. The kit: use it before writing your own

- `page::Page` of `Block`s (`Head Title Text Keys Row Who Code Pic Covers Garden Rule Gap`): scrolling, keys, choice,
  entrance, and only what is seen is drawn. `renew()` puts new content in without a jump. `page::marks()` reads Markdown.
- `kit::Later` one answer from a thread, `kit::run` a program with its error as a sentence, `kit::cache`, `kit::keep`.
- `kit::Pics` pictures by address, loaded beside everything, small and in the look's dots while they come.
- `kit::Roll` smooth scrolling, `kit::ago`, `kit::count`, `kit::bare` (the font has no emoji), `kit::lines`.
- Movement for free, all keyed by something that can be hashed, as `(id, "row")`: `p.glide(key, to, ms)` a number on its way,
  `p.slab(key, rect, fill, edge)` the field under the chosen row, which glides to the next, `p.news(key, what, ms)` 0 to 1
  since something changed, `p.part(since, ms, late)` an entrance. `p.icon_of` and `p.icon_film` draw icons of any size.
- `kit::have(name)` whether a program is there, cheap enough for `draw`.
- `draw::tools`, `tool`, `entry`, `short`, `mark` (signs); `music::{hands, dance, record}`; `sound::{Voice, cue}`.

## 5. Look, movement, sound

- Colours only by role: `GROUND` behind, `LIFT` raised, `QUIET` lines and secondary words, `TEXT`, `TOP` what matters,
  `SEL` chosen; from the pen `p.ground() soft() line() ink() quiet()`. Never a colour of your own: looks and hues change.
  Photos keep their colours.
- Everything is on the grid of dots, text is 6 wide and 8 high a letter, rows 12 to 16. Edges by `p.c.field(.., p.round)`.
  No gradients, no soft shadows, no half dots. One thing per screen is large.
- Words: short, plain, kind, no exclamation marks. Say what to do next: "Choose a song", "Nothing planned".
- Every app has **one animation that is only its own** and tells what it is: a record turns, a garden grows, two speech
  bubbles pop, paper tears. It belongs to waiting or to the main thing, not to decoration in a corner.
- Movement has a beginning and an end: 120 to 250 ms for an answer to the hand, up to 500 ms for an entrance; `motion::out`
  for what comes, `both` for what travels, a little spring for joy. Loops run in steps of 8 to 15 a second: it looks right
  for pixels and costs a quarter.
- `Animations` may be off (`d.lively()`): then the end state is there at once.
- Sounds: windows, buttons and menus have theirs already. Use `cue(Cue::On / Off / Drop / Paper / Note / Bell / Wrong)` or
  `Sent / Came / Pop / Copy / Slide / Tick`) once for something that was done. Never a sound for hovering, scrolling or anything that repeats. New ones are made in
  `sing()` out of tones, under 300 ms, quiet; no recordings.

## 6. Fast: rules without exceptions

1. `draw` never waits, reads a file, starts a program, locks something a thread holds for long, or sorts a large list. It
   draws what is there. Work is done in a thread, which then calls `wake()`.
2. Show what was there last time at once (from `cache()`), ask anew behind it, and put the new in without a jump.
3. A click shows its result at once and is corrected if the service says otherwise.
4. Nothing moves at rest: `tick` gives `false`, `loops` gives `false`, no thread wakes up by itself. Something that has to
   be asked again and again is asked at most every 4 s while it is seen or plays, every 15 min otherwise, and never twice
   at the same time.
5. Draw only what can be seen. Make expensive shapes once and keep them, by size and look.
6. Move few dots. What is sent is what changed, in tiles: a small thing that moves costs 1 to 3 KB, a whole window 100.
   Never let a background or a large photo move for ever.
7. Long lists: `take(n)`, or only the rows in view. Photos: no larger than they are shown.
8. Programs that were started are ended in `Drop`. One long-running helper is better than one start for every question.

Measured on a Raspberry Pi 5, release build:

| | at most |
|---|---|
| first picture of the app after the click | 100 ms, from the cache or with its animation |
| a key or click until it is seen | 30 ms |
| one picture of a moving window | 12 ms |
| at rest with the app open | 0 bytes sent, under 1 % of a core |
| while its loop runs | under 15 KB a second, under 10 % of a core |

The way there is measured too (`src/pace.rs`): never more is sent than goes through. What moves quickly is sent coarse and
made fine at rest, text never. Do not work around it; send less.

## 7. Try it

- `nix develop -c cargo test`: tests for everything that reads what others send. Feed it `Null`, empty lists, strange text.
- `test/eye.py` is a terminal in a script: `Eye(140, 46, (16, 32), ...)`, `.send`, `.click`, `.wait`, `.png`. Look at the
  pictures yourself: night and paper, the smallest size, without pixels, before the data is there, without a network, not
  signed in. `link=(600_000, .035)` puts a weak line in between.
- Measure the table above with it: `t.bytes` and `t.frames` before and after, and the processor time of the server.
- `test/hand.py` has to stay "all fine"; add what the app can do to it.
- Against a real account only read. Nothing is starred, sent, liked or deleted to try it out.
- Use own places for every try: `PAPERDESK_SOCKET`, `PAPERDESK_CONFIG`, `XDG_DATA_HOME`, `PAPERDESK_SOUND_TO=/dev/null`.

## 8. A website as an app

An app whose command is an address opens it without bars, in the desktop's clothes. Three layers, each only what the one
before cannot do:

1. `src/dress.css`, for all of them: the theme's colours as variables, the pixel font for words, corners, switches, bars,
   short transitions. Improve it here if every site gains.
2. `src/layer.js`, for all of them: entrances, clicks that answer and sound, photos that stay sharp, what plays tells the
   control center. Watchers are few and do their work once per picture, not once per change.
3. For one site: `~/.config/paperdesk/web/<host>.css` and `.js` (or in the program, as `src/chat.css` and `chat.js`,
   chosen in `clothes()` in `src/web.rs`).

For speed: no blur, no shadows, no transparency over moving things, `content-visibility: auto` for long lists, no
animation without an end. Style by role and `aria`, not by generated class names, which change. Never read messages,
names or keys out of the page, and never press its buttons by yourself.

Done means: it looks at home in both looks, has its own small joy, works with keys alone, keeps to the table on the Pi,
and says something helpful when the network, the program or the account is missing.

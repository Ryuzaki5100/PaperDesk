# PaperDesk

A small desktop that lives in a terminal. It runs on a Raspberry Pi (or any machine), you open it through SSH, and it
keeps running when you leave.

![night](pictures/night.png)
![paper](pictures/paper.png)

- Real shells in windows you can move, size, tile, hide and spread over four spaces
- Two looks, **night** and **paper**, each with its own color, wallpaper, corners, letters, buttons and shadows
- Menu bar, dock, search, control center, focus mode, web pages in the desktop's own colors
- A file window with places at the side, back and forward, icons or a list, the path below, and a trash
- Files can be copied, cut, pasted, renamed and carried to another folder, by key, by right click or by hand
- Calendar, notes, reminders that ring, weather, a picture viewer and a film player
- Widgets on the desktop: clock, weather, calendar, reminders, notes, music, a picture, GitHub, the machine and a pet.
  Hold one and carry it elsewhere, right click it for its settings, right click the desktop or press Alt+E for more
- **Books**: a shelf for EPUB files (in `~/Books`, or opened from Files), pages that turn, ribbons, marked words with notes,
  search, six page themes, a daily goal, and free books from Project Gutenberg or any other OPDS catalogue.
- **Music** from a folder, **Spotify**, **GitHub**, **WhatsApp**, **Claude** and **OpenCode**, all in the desktop's own look
- A **store** where each of these can be got and removed, and where any website becomes an app of its own
- A browser with tabs at the side, pinned tabs and spaces
- Stage manager: one window in the middle, the others small at the side
- Themes: nvim's and the base16 ones, and a window to make your own; icons follow the theme
- Sound where you sit: what plays on the machine is heard on the iPad or laptop you came from, in a small page that
  keeps playing in the background; small sounds for clicks and windows, with a volume of their own, or none
- Nvim in a shell wears the desktop's colors and changes with them
- Windows fly out of the dock and back into it, icons grow under the pointer, bars and menus are of frosted glass.
  Settings, Look, Glass and Settings, Windows, Animations turn that off
- Right click on an icon of the dock: its windows, its place, its settings. Hold it and carry it to another place, out of
  the dock, or from the search into it
- Everything can be done with keys, and everything can be done with the mouse or a finger

Terminals that know the Kitty graphics protocol (Ghostty, rootshell, Kitty, WezTerm) show the pixel pictures. All others
get a simpler view made of blocks.

## Start

```
ssh -t my-pi desk
```

`desk stop` closes it with everything in it, `desk --help` shows the rest.

## Keys

| | |
|---|---|
| Ctrl+Space | search: apps, windows, settings, commands |
| F10 | menus |
| Alt+Enter, Alt+W | new shell, close |
| Alt+Tab | next window |
| Alt+Shift+arrows | full, left half, right half, side by side |
| Alt+X, Alt+Z | tiles, focus: only this window |
| Alt+I, Alt+, | control center, settings |
| Alt+=, Alt+-, Alt+0 | everything in this window a tenth larger, a tenth smaller, as it was: text in a shell, a page, any app; also Ctrl and scroll |
| Alt+1 to 4 | spaces |
| Alt+Q | leave; it keeps running |

Alt+K shows all of them. Each can be changed there, and so can Alt itself.

## Sound

Through SSH a terminal carries no sound, so the desktop opens a small web page for it. Settings, Sound, "Where I sit", or
the ear in the control center, then open the link that is copied, in the browser of the device in your hands, and press the button once. Only
that device may open it, and the address has a key in it; if you came by a name such as `my-pi.local`, every device in
the same network that has the key. Small sounds lie ready in the page and are heard at once; music
and films come about half a second later (two seconds in Firefox), and films wait for their sound. It needs `ffmpeg`, and PipeWire on Linux for the
sound of web pages.

## The apps that need an account

- **GitHub** uses `gh`: press "Sign in" in the app, or run `gh auth login`.
- **Spotify** uses `spotify_player` and `librespot` (both come with the Nix package; without it the app fetches them through Nix when it is first opened) and needs a Premium account. Press
  "Sign in"; Spotify's own page opens twice, in a web window or, on a Mac, in its browser. What you hear comes from
  Spotify's own web player in a hidden Firefox (on a Raspberry Pi it needs the package `libwidevinecdm0`; `librespot` is
  only used where that is missing). It is laid out as you know it: your library at the left, Home and the search at the
  top (it searches while you type; the empty field shows kinds of music), song tables with covers, hearts and albums, and
  at the bottom the player with shuffle, repeat, lyrics, queue, devices and volume. Click a song to play it from there
  on; right click it for the queue, your playlists, Liked Songs, its radio, artist, album and link. Narrow windows keep
  the library as a strip of covers.
- **WhatsApp** shows a code that your phone reads, as on a computer.

The desktop sees and keeps none of your passwords.

- **Claude** and **OpenCode** use the programs `claude` and `opencode`. Sign in there once; the app has a button for it.

## The store

Get puts an app into the dock and the search, Remove (or a right click in the dock) takes it out again. What it has kept
stays for the next time. Write the address of any website into the field above, and it becomes an app too, in the
desktop's colors. In the config each app has `on` and `dock`:

```toml
[apps.d8-spotify]
on = false
```

A website that needs more care gets its own files: `~/.config/paperdesk/web/<host>.css` and `.js` are laid over it.

## Your own app

`.claude/skills/paperdesk-app/SKILL.md` explains how an app for this desktop is made: the parts there are, how it should
look and move, and how it stays fast.

## Over a phone or a weak Wi-Fi

The desktop measures how much goes through and never sends more than that. On a narrow way pictures come coarse first and
are made fine when nothing else is to do; web pages move under your finger before the browser has drawn them. On a
Raspberry Pi turn off the power saving of the Wi-Fi (`wifi.powersave=2` in NetworkManager): it makes every key wait.

## Install with Nix

```nix
{
  inputs.paperdesk.url = "github:Ryuzaki5100/PaperDesk";

  # in home-manager:
  imports = [ inputs.paperdesk.homeManagerModules.default ];
  programs.paperdesk = {
    enable = true;
    browser = pkgs.firefox; # or none: the one that is installed
    settings.style = "night";
  };
}
```

How far everything scrolls for a turn of the wheel or a move of two fingers: Settings, Keys, "Scroll speed", from 10 to 400
percent (`settings.keys.scroll = 60;`). It holds in every window, and in the programs in a shell that listen to the wheel.

What you change inside the desktop is kept in `~/.config/paperdesk/settings.toml` on that machine and goes before what
Nix says. `desk export` writes it as Nix, to copy into your own configuration.

### Download instead of compile

GitHub builds every change on master for aarch64-linux (Raspberry Pi), x86_64-linux and aarch64-darwin and keeps the
last 40 versions in a binary cache. Tell Nix about it once, in `/etc/nix/nix.conf`:

```
extra-substituters = https://ryuzaki5100.github.io/PaperDesk
extra-trusted-public-keys = paperdesk-1:bXZqAhwYLoBNwX8YVoUgozvGBmewopa362NtiVvesJI=
```

or on NixOS and nix-darwin:

```nix
nix.settings = {
  extra-substituters = [ "https://ryuzaki5100.github.io/PaperDesk" ];
  extra-trusted-public-keys = [ "paperdesk-1:bXZqAhwYLoBNwX8YVoUgozvGBmewopa362NtiVvesJI=" ];
};
```

Do not set `inputs.paperdesk.inputs.nixpkgs.follows`: with another nixpkgs it is another program, and Nix compiles it.

## Files

Right click on a file, or on the empty place beside them, shows what can be done; with keys, Space does.
Ctrl+click chooses several. Things can be carried onto a folder, a place at the side, another window or the
trash; with Ctrl held they are copied. Nothing is ever written over: a second "a.txt" becomes "a 2.txt".

| | |
|---|---|
| Ctrl+C, Ctrl+X, Ctrl+V | copy, cut, paste |
| Ctrl+D, Ctrl+A, Ctrl+N | copy beside it, choose all, new folder |
| F2, Delete | rename, to the trash |
| letters | go to the name that begins so |

Pictures and films open in their own windows. Films need ffmpeg, which the Nix package brings along. Their
sound comes as all sound does, see above.

## Calendar, notes, reminders, weather

Type `14:30 Lunch` in the calendar, `Call Mia tomorrow 9:00` in the reminders. All of it is kept in
`~/.local/share/paperdesk`: notes as plain text files, the rest in `diary.json`.

The weather asks for a town once. Only the name of that town is sent, to [Open-Meteo](https://open-meteo.com),
whose data is free to use under CC BY 4.0. As long as no town is set, nothing is asked. Widgets are switched in
Settings, Bar, or in the config:

```toml
[widgets]
show = true
machine = true
place = "Lisbon"
unit = "c"
```

## Web pages

The web windows are a real browser without a screen of its own: the Firefox of the machine, or a Chromium or Chrome where
there is no Firefox. It keeps its own profile in `~/.local/share/paperdesk`, apart from your usual one. Without either,
pages come as text.

Pages wear the design of the desktop: letters that lie exactly on the dots of the screen, so nothing is blurred, headings
in the desktop's own letters, square buttons and fields, and its colors. Photos stay as they are. Settings, Web, Design
has two other ways: "Only the colors" and "Normal", a page as it was made. WhatsApp is its real page too, drawn like the
apps of the desktop.

Firefox takes extensions. Write their names, as they stand in the address at addons.mozilla.org, in Settings, Web,
Extensions, or in the config, and open the next web window after all others are closed:

```toml
[web]
extensions = "ublock-origin sponsorblock" # also paths of .xpi files, or of folders with some
```

Those that work by themselves are fine. A button or a little window of an extension cannot be shown here.

### Tabs

| | |
|---|---|
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | new tab, close, bring the last one back |
| Ctrl+Tab, Ctrl+PgUp, Ctrl+PgDn | another tab; with Shift the tab moves |
| Ctrl+1 to 9 | that tab |
| Ctrl+D | pin it |
| Ctrl+E | next space |
| Ctrl+B | the bar stays, or comes when the pointer is at the edge |
| Ctrl+Shift+C | copy the address |

Right click on a tab shows the rest. Settings, Web has the side, the width, what comes back after closing, and after how
long a tab that nobody looks at rests.

## Windows side by side, and the stage

Settings, Windows, Stage manager (Alt+Shift+Z) keeps one window or group in the middle and the others small at the side: click
one to change places, carry it into the middle to have both. The control center shows a button for it after a right
click, Add. "Tiling" in the search opens a window in which one tries out and sets how tiles are cut, where a new one
goes, and how wide the gaps are; in the config this is `[tiles]`. Windows that are not tiles open in the middle.

## Files, keys

In the file window Alt+left and Alt+right go back and forward, Alt+up goes out of a folder, and Tab changes between icons
and the list.

## Your own theme and wallpaper

```toml
[themes.sea]
name = "Deep sea"
core = "#d8fff4" # the brightest dots
glow = "#1fb6a0" # the light round them

[night]
color = "sea"
wallpaper = "picture"
picture = "~/pictures/sea.jpg"
```

One color is enough too. "Colors" in the search opens a window with all themes, and a picker to make one. Icons take the
theme's colors; Settings, Look, Icons has them colorful or simple.

## Work on it

```
nix develop -c cargo test
nix develop .#test -c python3 test/hand.py target/debug/desk
```

`test/hand.py` uses the desktop as a person would; `test/eye.py` is the terminal it does that in, and can take pictures.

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
- Widgets on the desktop: weather, calendar, reminders and the machine; a click opens the app
- Windows fly out of the dock and back into it, icons grow under the pointer, bars and menus are of frosted glass.
  Settings, Look, Glass and Settings, Windows, Animations turn that off
- Right click or long press on an icon of the dock: its windows, its place, its settings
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
| Alt+=, Alt+-, Alt+0 | text in a shell (or a page) larger, smaller, as it was; also Ctrl and scroll |
| Alt+1 to 4 | spaces |
| Alt+Q | leave; it keeps running |

Alt+K shows all of them. Each can be changed there, and so can Alt itself.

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

Pictures and films open in their own windows. Films need ffmpeg, which the Nix package brings along. They have
no sound: a terminal cannot carry any.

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

Firefox takes extensions. Write their names, as they stand in the address at addons.mozilla.org, in Settings, Web,
Extensions, or in the config, and open the next web window after all others are closed:

```toml
[web]
extensions = "ublock-origin sponsorblock" # also paths of .xpi files, or of folders with some
```

Those that work by themselves are fine. A button or a little window of an extension cannot be shown here.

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

One color is enough too: Settings, Look, Color, "My own".

## Work on it

```
nix develop -c cargo test
nix develop .#test -c python3 test/hand.py target/debug/desk
```

`test/hand.py` uses the desktop as a person would; `test/eye.py` is the terminal it does that in, and can take pictures.

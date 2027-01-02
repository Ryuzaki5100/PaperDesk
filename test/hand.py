"""Uses the desktop as a person would, by hand and by keys, and checks what is there afterwards. argv: the program."""
import json, os, re, subprocess, sys, time
from eye import Eye

DESK = sys.argv[1] if len(sys.argv) > 1 else "target/debug/desk"
HOME = f"/tmp/eye-{os.getpid()}"
ENV = {**os.environ, "PAPERDESK_SOCKET": HOME + "/s", "PAPERDESK_CONFIG": HOME + "/config"}
SET = HOME + "/config/settings.toml"
bad = 0


def check(what, ok):
    global bad
    bad += not ok
    print("ok  " if ok else "BAD ", what)

def saved(): return open(SET).read() if os.path.exists(SET) else ""
def desk(*a): return subprocess.run([DESK, *a], env=ENV, capture_output=True, text=True)

# with characters instead of pixels everything can be read from the screen
t = Eye(120, 40, home=HOME, pixels=False, cell=(8, 16), desk=DESK, env={"SHELL": "/bin/sh"})
def has(w, wait=3): return t.wait(wait, lambda t: w in t.text())
def gone(w, wait=3): return t.wait(wait, lambda t: w not in t.text())
def at(w, n=0):
    for y, l in enumerate(t.text().split("\n")):
        if w in l:
            if n == 0: return l.index(w) + .5, y + .5
            n -= 1
    raise SystemExit(f"not on the screen: {w}\n{t.text()}")
def key(k, wait=.15): t.send(k); t.wait(wait)

check("a shell is open at the start", has("Shell"))
key("echo $((40+2))x\r"); check("the shell answers", has("42x"))
check("the config is written nowhere without a change", not saved())

x, y = at("Shell"); t.move(x, y); t.down(x, y)
for i in range(1, 21): t.move(x + i, y + i / 4, True)
t.wait(.2); t.up(x + 20, y + 5); t.wait(.3)
check("a window follows the hand", at("Shell") == (x + 20, y + 5))
t.click(*at("Shell")); t.click(*at("Shell")); t.wait(.4)
check("two clicks on the bar: large, with bar and dock", at("42x")[1] < 7 and has("Desk"))
t.click(*at("Shell")); t.click(*at("Shell")); t.wait(.4)
check("and back", at("Shell") == (x + 20, y + 5))

key("PS1='" + "p" * 80 + "$ '\r", .3); key("echo $((50+3))y\r"); has("53y")
t.click(*at("Shell")); t.click(*at("Shell")); t.wait(.6)
check("a prompt of two rows takes nothing with it", has("53y") and has("42x"))
t.click(*at("Shell")); t.click(*at("Shell")); t.wait(.4); key("PS1='$ '\r", .3)

key("\x1b\r", .5); key("echo second\r", .4)
key("\x1bx", .4)
check("tiles: both can be seen whole", has("42x") and has("second"))
check("tiles are saved", 'layout = "tiles"' in saved())
key("\x1bx", .3); check("a setting as before is not saved", "layout" not in saved())
key("\x1bz", .4); check("focus: only the window", "Desk" not in t.text() and has("second"))
key("\x1bz", .4); check("and everything again", has("Desk"))

key("\x1bi", .3); check("control center by key", has("Hear it here"))
key("\x1b[C\x1b[C\x1b[C\r", .4); check("changes the wallpaper", "wallpaper" in saved())
key("\x1b", .3); check("Esc closes it", gone("Hear it"))
t.click(*at("Look")); t.wait(.3); check("a menu by click", has("Periwinkle"))
t.click(*at("Paper")); t.wait(.4); check("the other look", 'style = "paper"' in saved())

key("\0", .2); key("settings\r", .5); check("search opens the settings", has("Wallpaper"))
key("\t", .3); check("next page", has("At the edge", .2) or has("Always"))
key("\x1b[C", .3); check("arrows change a value", 'show = "edge"' in saved())
key("\x1bw", .3); check("closed by key", gone("Tab page"))
key("\x1bk", .4); t.wait(.2); key("\x1b[D", .3); check("the wheel has a speed", "scroll = 90" in saved()); key("\x1b[C", .2); key("\x1b[B\x1b[B\r", .2); check("waits for new keys", has("press keys"))
key("\x1bj", .3); check("the search has new keys", 'search = "alt+j"' in saved())
key("\x1bw", .2); key("\x1bj", .3); key("date", .3); check("and they work", has("Run date")); key("\x1b", .3)

key("\x1b3", .3); check("an empty space", gone("second"))
key("\x1b1", .3); check("and back in the first", has("second"))
for b in (b"\x1b[<0;", b"\x1b[200~"): t.send(b); t.wait(.1)  # broken pieces
t.send(b"\x1b[201~\x03"); t.wait(.3); key("echo alive\r", .4); check("broken input does no harm", has("alive"))
was = [l for l in t.text().split("\n")[1:] if " x  -  +" in l]
t.size(70, 24); t.wait(.8); check("smaller screen", has("Desk")); t.size(20, 8); t.wait(.5); t.size(120, 40); t.wait(.8)
check("a small screen for a moment changes no window", was == [l for l in t.text().split("\n")[1:] if " x  -  +" in l] and has("alive"))

key("\x1bo", .3); key("\x1b[C\x1b[A", .3); check("an icon says what it can do", has("Take out of the dock") and has("New window"))
key("\x1b[B" * 9, .1); key("\x1b\x1b", .3); key("\x1b", .3); check("Esc closes that", gone("Take out"))
key("\x1bo", .3); key("\x1b[A", .3)
for i in range(9):  # the first icon, to the right
    if "Move right" in t.text(): break
t.click(*at("Move right")); t.wait(.4); check("icons change places", 'order = ["b-shell", "a-files"' in saved().replace("\n", "").replace("[    ", "["))
key("\x1b", .3); key("\x1b", .3)

f = open(HOME + "/config/nix.toml", "w"); f.write('[bar]\ndate = false\n'); f.close()
time.sleep(2.2); t.wait(.8); check("a change by Nix is taken while it runs", not re.search(r"\d [A-Z][a-z][a-z] ", t.text().split("\n")[0]))

key("\x1b4", .4); key("\x1b\r", .6); key("clear; seq 1000 1400\r", .6)
def first(): return min(int(n) for n in re.findall(r"\b1[0-4]\d\d\b", t.text()))
far = {}
for v in (100, 300, 10):
    f = open(HOME + "/config/nix.toml", "w"); f.write(f'[bar]\ndate = false\n[keys]\nscroll = {v}\n'); f.close()
    time.sleep(2.2); t.wait(.3); n = first()
    for i in range(10): t.down(60, 20, 64)
    t.wait(.4); far[v] = n - first()
check(f"a turn of the wheel goes as far as one likes {far}", far == {100: 30, 300: 90, 10: 3})
key("\x04", .5); key("\x1b1", .4)

key("\x1bq", .6); check("leaving gives the terminal back", t.over)
check("and it runs on", desk("status").stdout == "running\n")
u = Eye(120, 40, home=HOME, desk=DESK, env={"SHELL": "/bin/sh"}); check("coming back: everything is there", u.wait(3, lambda t: "alive" in t.text()))
p = re.search(r"/\S+", desk("export").stdout); check("written as Nix", p and "paper" in open(p[0]).read())
v = Eye(100, 30, home=HOME, desk=DESK); v.wait(1.5); check("a second terminal takes over", u.over or u.wait(1) or u.over)
desk("stop"); v.wait(1); check("stopped", v.over and desk("status").stdout == "not running\n")
log = open(HOME + "/s.log").read(); check("no complaints", not log); print(log[-2000:], end="")

# the file window, in a home of its own
H = HOME + "f"; os.makedirs(H + "/home/Documents/old/deep", exist_ok=True); open(H + "/home/Documents/paper 2.txt", "w").write("x" * 1500)
t = Eye(120, 40, home=H, pixels=False, cell=(8, 16), desk=DESK, env={"SHELL": "/bin/sh", "HOME": H + "/home"}); t.wait(1)
key("\0", .3); key("files\r", .5); check("the file window shows its places", has("Places") and has("Trash"))
t.click(*at("Documents")); check("a place opens with a click", has("paper 2") and has("2 things"))
key("\t", .4); check("as a list, with sizes", has("1.5 KB") and has("Folder"))
t.click(*at("old")); t.click(*at("old")); check("two clicks go into a folder", has("deep") and gone("paper 2"))
back = at("1 thing"); t.click(back[0] - 9, back[1]); check("the back button", has("paper 2"))
t.click(back[0] - 6, back[1]); check("the forward button", has("deep") and gone("paper 2"))
key("\x1b[1;3D", .3); check("back by key", has("paper 2")); key("\x1b[1;3C", .3); check("forward by key", has("deep"))
n = max(y for y, l in enumerate(t.text().split("\n")) if "Home" in l); t.click(t.text().split("\n")[n].index("Home") + .5, n + .5); check("the path below leads out again", has("Documents") and gone("deep"))

key("\x14", .8); key("pwd\r"); check("a shell in the folder that is open", has(H + "/home")); key("\x1bw", .4)

# the other button, copies, names, things carried
D = H + "/home/Documents/"; isf = os.path.isfile
def until(f): return t.wait(3, lambda _: f())
t.wait(.3); key("\r"); has("paper 2"); key("\t", .5); t.click(*at("paper 2"), b=2); check("the other button says what can be done", has("Rename") and has("To the trash"))
t.click(*at("Copy")); t.wait(.3); key("\x16"); check("copied beside it, nothing written over", until(lambda: isf(D + "paper 2 2.txt")) and isf(D + "paper 2.txt"))
has("paper 2 2"); t.click(*at("paper 2 2")); key("\x1bOQ", .2); key("\x15new.txt\r", .4); check("a new name", until(lambda: isf(D + "new.txt")) and has("new.txt"))
x, y = at("new.txt"); to = at("old"); t.move(x, y); t.down(x, y)
for i in range(1, 6): t.move(x + (to[0] + 3 - x) * i / 5, y + (to[1] - y) * i / 5, True)
t.wait(.2); t.up(to[0] + 3, to[1]); check("carried into a folder", until(lambda: isf(D + "old/new.txt") and not isf(D + "new.txt")))
t.wait(.5); t.click(*at("paper 2")); key("\x18", .2); key("old\r"); has("deep"); key("\x16"); check("cut, and pasted elsewhere", until(lambda: isf(D + "old/paper 2.txt") and not isf(D + "paper 2.txt")))
key("\x0e", .5); key("\x15mine\r", .4); check("a new folder with a name", until(lambda: os.path.isdir(D + "old/mine")))
key("\x1bw", .3)

# the small programs
DATA = H + "/home/.local/share/paperdesk/"
def app(n, sign): key("\0", .3); key(n + "\r", .5); return has(sign)
ok = app("calendar", "Today"); key("14:30 Lunch\r", .4); check("the calendar takes an event", ok and has("Lunch") and "14:30" in open(DATA + "diary.json").read()); key("\x1bw", .3)
ok = app("reminders", "to do"); key("Milk tomorrow 9:00\r", .4); key("Bread\r", .4); ok &= has("Tomorrow 09:00") and has("2 to do")
t.click(at("Bread")[0] - 4, at("Bread")[1]); check("reminders are written down and ticked", ok and has("1 to do")); key("\x1bw", .3)
ok = app("notes", "1 note"); key("Garden\rtomatoes", .3); key("\x1bw", .4); n = os.listdir(DATA + "notes"); check("a note is kept", ok and len(n) == 1 and open(DATA + "notes/" + n[0]).read() == "Garden\ntomatoes\n")
check("the machine says how it is", app("machine", "Processor") and has("Memory") and has("Disk") and has("Running for") and has("Network in", 5)); key("\x1bw", .3)
json.dump({"tasks": [{"text": "Tea is ready", "day": "2020-01-01"}]}, open(DATA + "diary.json", "w"))
subprocess.run([DESK, "stop"], env={**ENV, "PAPERDESK_SOCKET": H + "/s"}); t.wait(.5)
t = Eye(120, 40, home=H, pixels=False, cell=(8, 16), desk=DESK, env={"SHELL": "/bin/sh", "HOME": H + "/home"}); check("a reminder that is due rings", has("Tea is ready", 5) and has("In 10 minutes"))
subprocess.run([DESK, "stop"], env={**ENV, "PAPERDESK_SOCKET": H + "/s"}); t.wait(.5)

# with pixels: whatever moves comes to rest, and then nothing more is sent
os.makedirs(HOME + "p/config", exist_ok=True); f = open(HOME + "p/config/settings.toml", "w"); f.write('[bar]\nclock = "off"\n'); f.close()
w = Eye(130, 44, (16, 32), home=HOME + "p", desk=DESK, env={"SHELL": "/bin/sh"}); w.wait(2.2)
def quiet():
    w.wait(1); n = w.bytes; w.wait(.9); return w.bytes - n < 400
for i in range(6):  # a shell may take its time
    if quiet(): break
rest = w.image().tobytes()
for name, on, off in [("control center", "\x1bi", "\x1b"), ("search", "\0", "\x1b"), ("hide and show", "\x1bm", "\x1bo\x1b[C\r")]:
    w.send(on); q = quiet(); there = w.image().tobytes() != rest; w.send(off); q &= quiet()
    check(f"{name}: comes, goes, and all is as it was", q and there and w.image().tobytes() == rest)
f = HOME + "p/size"; say = lambda: (w.send(f"stty size > {f}\r"), w.wait(.4), open(f).read())[2].split()
was = say(); w.send("\x1b=\x1b=\x1b="); w.wait(.5); large = say(); w.send("\x1b-" * 6); w.wait(.5); small = say(); w.send("\x1b0"); w.wait(.3)
check("larger and smaller text", int(small[1]) > int(was[1]) > int(large[1]) and say() == was); w.send("clear\r"); w.wait(4.5); quiet(); rest = w.image().tobytes()
w.move(40, 42); w.wait(.6); grown = w.image().tobytes() != rest; w.move(40, 30); check("the dock grows under the pointer and shrinks", grown and quiet() and w.image().tobytes() == rest)
ps = lambda: open(HOME + "p/config/settings.toml").read()
w.down(40, 42, 2); w.up(40, 42, 2); there = quiet() and w.image().tobytes() != rest; w.send("\x1b"); w.wait(.2); w.send("\x1b"); w.move(40, 30)
check("the other button opens the icon's menu", there and quiet() and w.image().tobytes() == rest)
w.send("\x1be"); w.wait(1); there = w.image()  # the small ones in it move
there = there.tobytes() != rest; w.send("\x1b"); check("the widgets to choose from come and go", there and quiet() and w.image().tobytes() == rest)
w.down(115, 9, 2); w.up(115, 9, 2); there = quiet() and w.image().tobytes() != rest; w.send("\x1b"); w.move(40, 30); check("a widget has a menu", there and quiet() and w.image().tobytes() == rest)
def carry(a, b):
    w.move(*a); w.down(*a); w.wait(.7); was = w.image().tobytes()
    for k in range(1, 13): w.move(a[0] + (b[0] - a[0]) * k / 12, a[1] + (b[1] - a[1]) * k / 12, True); w.wait(.02)
    w.wait(.2); w.up(*b); w.move(70, 30); quiet()
carry((40, 42), (62, 42)); check("held and carried: an icon has a new place", "order" in ps())
n = ps().count("b-shell"); carry((115, 9), (80, 20)); check("a widget too, and nothing else has changed", "widgets" in ps() and w.image().tobytes() != rest)
# a book: opened, a page turned, and the place is known the next time
import zipfile
os.makedirs(HOME + "k/h/Books", exist_ok=True)
with zipfile.ZipFile(HOME + "k/h/Books/a.epub", "w") as z:
    z.writestr("META-INF/container.xml", '<rootfile full-path="c.opf"/>'); z.writestr("a.xhtml", "<h1>One</h1>" + "<p>Some words that fill a line or two of a page.</p>" * 200)
    z.writestr("c.opf", '<package><metadata><dc:title>Quiet Hills</dc:title></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>')
open(HOME + "k/h/Books/b.epub", "w").write("no book")
k = Eye(130, 44, (16, 32), home=HOME + "k", desk=DESK, env={"SHELL": "/bin/sh", "HOME": HOME + "k/h", "XDG_DATA_HOME": HOME + "k/d"}); k.wait(1.5)
def state():
    import json
    try: return {b["title"]: b for b in json.load(open(HOME + "k/d/paperdesk/books.json"))["books"]}
    except OSError: return {}
k.send("\0"); k.wait(.3); k.send("books\r"); k.wait(1.5); k.send("quiet\r"); k.wait(1.5); one = k.image().tobytes(); k.send("\x1b[C"); k.wait(1); two = k.image().tobytes(); k.send("b"); k.wait(.6); k.send("\x1b"); k.wait(1)
b = state().get("Quiet Hills", {}); check("a book: a page turned, a ribbon, and the place is kept", one != two and b.get("from", 0) > 0 and len(b.get("marks", [])) == 1)
subprocess.run([DESK, "stop"], env={**ENV, "PAPERDESK_SOCKET": HOME + "k/s"}); log = open(HOME + "k/s.log").read(); check("no complaints with books", not log); print(log[-2000:], end="")
subprocess.run([DESK, "stop"], env={**ENV, "PAPERDESK_SOCKET": HOME + "p/s"}); log = open(HOME + "p/s.log").read(); check("no complaints with pixels", not log); print(log[-2000:], end="")
print("all fine" if not bad else f"{bad} bad"); sys.exit(bool(bad))

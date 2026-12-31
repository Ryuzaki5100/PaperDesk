#!/usr/bin/env python3
"""Can this terminal show the Pi desktop? Run it on the Pi, through rootshell on the iPad:

    python3 screen-test.py

Takes about a minute. It needs nothing but Python, changes nothing on the Pi, sends nothing anywhere, and writes
what it found to screen-test-result.txt in your home folder. Q or Esc leaves at any time.
"""
import base64, math, os, re, select, signal, statistics, sys, termios, time, tty, zlib

ESC = "\x1b"
IN, OUT = 0, 1
AUTO = "--auto" in sys.argv
HOLD = float(os.environ.get("HOLD", 2))  # no hands: for trying the test itself
GROUND, LIFT, QUIET, TEXT, TOP = (12, 11, 26), (38, 33, 84), (124, 112, 214), (158, 146, 244), (238, 234, 255)
COVERED = -1073741825  # a picture this low lies under everything that has a colour of its own


def send(s):
    b = s.encode()
    while b:
        b = b[os.write(OUT, b):]


def fg(c): return f"{ESC}[38;2;{c[0]};{c[1]};{c[2]}m"
def bg(c): return f"{ESC}[48;2;{c[0]};{c[1]};{c[2]}m"
def at(x, y): return f"{ESC}[{y};{x}H"


# What comes in ------------------------------------------------------------------------------------------------
PIECE = re.compile(
    rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])"          # mouse
    rb"|\x1b\[([\d;:?>]*)([ $]?[A-Za-z~])"      # keys and answers
    rb"|\x1b([_P].*?)\x1b\\"                    # answers about pictures and the name
    rb"|\x1bO([A-Z])|\x1b([^\[_PO\x1b])", re.S)
buffer = b""


def pieces(wait):
    """Everything that has arrived, as a list of (kind, value)."""
    global buffer
    got = []
    if select.select([IN], [], [], max(wait, 0))[0]:
        data = os.read(IN, 65536)
        if not data:
            raise KeyboardInterrupt
        buffer += data
    while buffer:
        if buffer[0] != 27:
            n = 1
            while n < 4 and n < len(buffer) and buffer[n] & 0xC0 == 0x80:
                n += 1
            got.append(("key", buffer[:n].decode("utf8", "replace")))
            buffer = buffer[n:]
            continue
        m = PIECE.match(buffer)
        if not m:
            if len(buffer) == 1:
                if not select.select([IN], [], [], 0.04)[0]:
                    got.append(("key", ESC))
                    buffer = b""
                    continue
                buffer += os.read(IN, 65536)
                continue
            if len(buffer) > 4096:
                buffer = b""
            break
        buffer = buffer[m.end():]
        if m[1] is not None:
            got.append(("mouse", (int(m[1]), int(m[2]), int(m[3]), m[4] == b"M")))
        elif m[6] is not None:
            got.append(("csi", (m[5].decode(), m[6].decode())))
        elif m[7] is not None:
            got.append(("answer", m[7].decode("utf8", "replace")))
        elif m[8] is not None:
            got.append(("csi", ("", m[8].decode())))
        else:
            got.append(("key", "Alt+" + m[9].decode("utf8", "replace")))
    return got


def until(test, wait):
    """Collects what arrives until `test` finds what it looks for. (found, everything)"""
    end, everything = time.monotonic() + wait, []
    while time.monotonic() < end:
        found = None
        for p in pieces(end - time.monotonic()):
            everything.append(p)
            if test(p):
                found = p
        if found:
            return found, everything
    return None, everything


# Pictures: sent once, then only told where to be --------------------------------------------------------------
def picture(id_, w, h, rgba):
    data = base64.standard_b64encode(zlib.compress(rgba)).decode()
    parts = [data[i:i + 4096] for i in range(0, len(data), 4096)]
    out = []
    for n, p in enumerate(parts):
        head = f"a=t,q=2,f=32,o=z,s={w},v={h},i={id_}," if n == 0 else "q=2,"
        out.append(f"{ESC}_G{head}m={int(n < len(parts) - 1)};{p}{ESC}\\")
    send("".join(out))


def place(id_, x, y, z=1): return f"{at(x, y)}{ESC}_Ga=p,q=2,i={id_},p=1,C=1,z={z}{ESC}\\"
def unplace(id_): return f"{ESC}_Ga=d,d=i,q=2,i={id_}{ESC}\\"


def pixels(k, light):
    """32 x 32 square pixels, each k x k on the screen; `light(x, y)` is a colour or None."""
    rows = []
    for y in range(32):
        row = b""
        for x in range(32):
            c = light(x, y)
            row += (bytes((*c, 255)) if c else bytes(4)) * k
        rows.append(row * k)
    return 32 * k, 32 * k, b"".join(rows)


def monitor(step):
    def light(x, y):
        if 1 <= x < 31 and 3 <= y < 25:
            if not (3 <= x < 29 and 5 <= y < 23): return TOP
            a, b = x - 6, y - 8
            if 0 <= b < 7 and 0 <= a - min(b, 6 - b) < 2: return TOP
            if 14 <= x < 14 + step * 3 and 15 <= y < 17: return TEXT
            return GROUND
        if 12 <= x < 20 and 25 <= y < 28: return QUIET
        if 7 <= x < 25 and 28 <= y < 30: return TEXT
    return light


def moon(x, y):
    if math.hypot(x - 15.5, y - 15.5) > 15.5: return None
    for a, b, r in ((9, 11, 3.5), (21, 20, 4.5), (19, 7, 2), (9, 23, 2)):
        if math.hypot(x - a, y - b) <= r: return TEXT
    return TOP


# The test -----------------------------------------------------------------------------------------------------
class Test:
    def __init__(s):
        s.found, s.did, s.last = {}, set(), "nothing yet"
        s.lag, s.drags, s.old, s.shown = [], 0, None, None
        s.size()

    def size(s):
        s.cols, s.rows = os.get_terminal_size(OUT)

    def ask_terminal(s):
        send(f"{ESC}[>q{ESC}[16t{ESC}[?2026$p{ESC}[?u{ESC}_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA{ESC}\\{ESC}[c")
        _, first = until(lambda p: p[0] == "csi" and p[1][1] == "c", 4)
        _, late = until(lambda p: False, 0.3)
        f = s.found
        f["name"], f["cell"], f["whole pictures"], f["all keys"], f["pixels"] = "does not say", None, False, False, False
        for kind, v in first + late:
            if kind == "answer" and v.startswith("P>|"): f["name"] = v[3:]
            elif kind == "answer" and v.startswith("_G") and "i=31" in v: f["pixels"] = v.endswith(";OK")
            elif kind == "csi" and v[1] == "t" and v[0].startswith("6;"):
                h, w = map(int, v[0].split(";")[1:3])
                if w and h: f["cell"] = (w, h)
            elif kind == "csi" and v[1] == "$y": f["whole pictures"] = v[0].split(";")[-1] in ("1", "2", "3")
            elif kind == "csi" and v[1] == "u": f["all keys"] = v[0].startswith("?")

    def there_and_back(s, what="", wait=5):
        t = time.monotonic()
        send(what + f"{ESC}[6n")
        p, _ = until(lambda p: p[0] == "csi" and p[1][1] == "R", wait)
        return (time.monotonic() - t) * 1000 if p else None

    def speed(s):
        t = []
        for _ in range(12):
            ms = s.there_and_back(wait=2)
            if ms is None: break
            t.append(ms)
        s.found["answer ms"] = round(statistics.median(t), 1) if len(t) > 5 else None
        if len(t) < 6: return
        # the worst case: every character of the screen in a new colour
        frames = []  # drawn before the clock starts, so that only the way to the iPad and back is measured
        for n in range(4):
            out = [f"{ESC}[?2026h{ESC}[H"]
            for y in range(s.rows):
                out.append(at(1, y + 1))
                for x in range(s.cols):
                    v = (math.sin(x / 9 + n / 3) + math.sin(y / 5 - n / 4)) / 4 + .5
                    out.append(fg([int(a + (b - a) * v) for a, b in zip(GROUND, TEXT)]) + "▄")
            out.append(f"{ESC}[?2026l")
            frames.append("".join(out))
        n, start = 0, time.monotonic()
        while n < 40 and time.monotonic() - start < 4:
            if s.there_and_back(frames[n % 4]) is None: break
            n += 1
        s.found["full pictures a second"] = round(n / (time.monotonic() - start), 1)
        s.found["full picture kB"] = len(frames[0].encode()) // 1000

    # the page with the window
    TODO = [("tap", "tap anywhere"), ("drag", "drag the window by its bar"), ("over", "put it over the moon"),
            ("wheel", "scroll with two fingers"), ("hover", "move the pointer, no press*"),
            ("right", "right click, or two-finger tap*"), ("key", "press an arrow key*"),
            ("ctrl", "press Ctrl + Space*"), ("cmd", "press Cmd + K*")]

    def picture_setup(s):
        w, h = s.found["cell"] or (8, 16)
        k = max(1, min(10 * w, 5 * h) // 32)
        s.icon = (math.ceil(32 * k / w), math.ceil(32 * k / h))
        s.big = (math.ceil(64 * k / w), math.ceil(64 * k / h))
        if s.found["pixels"]:
            s.films = [(10 + i, *pixels(k, monitor(i + 1))) for i in range(4)] + [(20, *pixels(k * 2, moon))]
        s.w, s.h = max(28, s.icon[0] + 6), s.icon[1] + 5
        if not s.found["pixels"]: s.TODO = [t for t in s.TODO if t[0] != "over"]
        s.moon = (max(2, s.cols - s.big[0] - 3), 4)
        s.x, s.y = max(2, s.cols // 2 - 4), max(3, s.rows - s.h - 2)

    def draw(s, whole=False):
        out = [f"{ESC}[?2026h"]
        if whole:
            # clearing the screen throws the pictures away as well: first clear, then send them
            send(f"{ESC}[0m{ESC}[2J")
            s.shown = None
            if s.found["pixels"]:
                for p in s.films: picture(*p)
                out.append(place(20, *s.moon, COVERED))
        # what the window has left gets the terminal's own ground back, so that the moon shows through again
        if s.old and s.old != (s.x, s.y):
            for j in range(s.h): out.append(f"{ESC}[0m{at(s.old[0], s.old[1] + j)}{' ' * s.w}")
        s.old = (s.x, s.y)
        out.append(f"{ESC}[0m{at(2, 1)}{fg(TOP)}SCREEN TEST{fg(TEXT)}   ENTER next   Q leave")
        for j, (id_, t) in enumerate(s.TODO):
            on = id_ in s.did
            out.append(f"{at(2, 3 + j)}{fg(TOP if on else QUIET)}{'■' if on else '□'} {fg(TEXT if on else TOP)}{t}")
        n = 4 + len(s.TODO)
        out.append(f"{at(2, n)}{fg(QUIET)}* may not work, or needs a keyboard: go on")
        out.append(f"{at(2, n + 1)}{fg(QUIET)}last: {fg(TOP)}{s.last[:26]:<26}")
        x, y, w = s.x, s.y, s.w
        out.append(f"{at(x, y)}{bg(LIFT)}{fg(TOP)} ● {fg(TEXT)}● {fg(QUIET)}● {fg(TOP)}{'drag me'.center(w - 14)}{' ' * 7}")
        for j in range(1, s.h): out.append(f"{at(x, y + j)}{bg((16, 17, 22))}{' ' * w}")
        now = int(time.monotonic() * 5) % 4
        if s.found["pixels"]:
            if s.shown is not None and s.shown != now: out.append(unplace(10 + s.shown))
            out.append(place(10 + now, x + (w - s.icon[0]) // 2, y + 2))
            s.shown = now
        else:
            out.append(f"{at(x + 2, y + 2)}{fg(TOP)}no pixel pictures here")
        out.append(f"{at(x + 2, y + s.h - 1)}{fg((143, 209, 138))}normal text {fg((214, 217, 222))}in a window")
        out.append(f"{ESC}[0m{ESC}[?2026l")
        send("".join(out))

    MODS = ((8, "Cmd"), (4, "Ctrl"), (2, "Alt"), (1, "Shift"))
    NAMES = {"A": "Up", "B": "Down", "C": "Right", "D": "Left", "H": "Home", "F": "End"}

    def key(s, kind, v):
        if kind == "key":
            if v == "\0": return "Ctrl+Space"
            if v in ("\r", "\n"): return "Enter"
            if v == ESC: return "Esc"
            if len(v) == 1 and ord(v) < 32 and v != "\t": return "Ctrl+" + chr(ord(v) + 64)
            return {"\t": "Tab", " ": "Space", "\x7f": "Backspace"}.get(v, v)
        a, end = v
        p, mod = a.split(";"), 0
        if len(p) > 1 and p[1].split(":")[0].isdigit(): mod = int(p[1].split(":")[0]) - 1
        name = "".join(n + "+" for b, n in s.MODS if mod & b)
        if end == "u":
            c = p[0].split(":")[0]
            c = int(c) if c.isdigit() else 0
            plain = {13: "Enter", 27: "Esc", 32: "Space", 9: "Tab", 127: "Backspace"}
            return name + plain.get(c, chr(c) if 32 < c < 0x110000 else "?")
        return name + s.NAMES.get(end, a + end)

    def move(s, x, y):
        s.x = min(max(1, x), max(1, s.cols - s.w + 1))
        s.y = min(max(2, y), max(2, s.rows - s.h + 1))

    def play(s):
        s.picture_setup()
        send(f"{ESC}[?1003h{ESC}[?1006h" + (f"{ESC}[>1u" if s.found["all keys"] else ""))
        s.draw(True)
        held, begin, size, tick = None, time.monotonic(), (s.cols, s.rows), 0
        while True:
            got, moved = pieces(0.1), False
            # everything that has piled up counts, only the newest is drawn
            for kind, v in got:
                if kind == "mouse":
                    b, x, y, down = v
                    if b & 64:
                        s.did.add("wheel"); s.last = "scroll " + ("down" if b & 1 else "up")
                    elif b & 32:
                        if b & 3 == 3:
                            s.did.add("hover"); s.last = f"pointer at {x}, {y}"
                        elif held:
                            s.move(x - held[0], y - held[1])
                            s.did.add("drag"); s.drags += 1; moved = True; s.last = f"window to {s.x}, {s.y}"
                            mx, my = s.moon
                            if s.x < mx + s.big[0] and s.x + s.w > mx and s.y < my + s.big[1] and s.y + s.h > my:
                                s.did.add("over")
                    elif down:
                        if b & 3 == 2:
                            s.did.add("right"); s.last = "right click"
                        else:
                            s.did.add("tap"); s.last = f"tap at {x}, {y}"
                            if y == s.y and s.x <= x < s.x + s.w: held = (x - s.x, y - s.y)
                    else:
                        held = None
                elif kind == "key" or (kind == "csi" and v[1] in "ABCDHFu~"):
                    k = s.key(kind, v)
                    s.last = "key " + k
                    if k in ("q", "Q", "Esc", "Ctrl+C", "Ctrl+c"): return False
                    if k == "Enter": return True
                    if k in ("Up", "Down", "Left", "Right"): s.did.add("key")
                    if k == "Ctrl+Space": s.did.add("ctrl")
                    if k.startswith("Cmd+"): s.did.add("cmd")
            s.size()
            if (s.cols, s.rows) != size:
                size, s.old = (s.cols, s.rows), None
                s.moon = (max(2, s.cols - s.big[0] - 3), 4)
                s.move(s.x, s.y)
                s.draw(True)
            if got or int(time.monotonic() * 5) != tick:
                tick = int(time.monotonic() * 5)
                s.draw()
                if moved:  # the next picture waits until this one has arrived
                    t = s.arrived()
                    if t is not None: s.lag.append(t)
            if AUTO and int((time.monotonic() - begin) * 10) % 2:  # a hand that takes it over the moon
                s.move(s.moon[0] - s.w // 2 + int((time.monotonic() - begin) * 10) % 9 - 4, s.moon[1] + 4)
            if AUTO and time.monotonic() - begin > HOLD: return True

    def arrived(s):
        """as there_and_back, but keeps what the hand does meanwhile"""
        global buffer
        t = time.monotonic()
        send(f"{ESC}[6n")
        while time.monotonic() - t < 1:
            m = re.search(rb"\x1b\[\d+;\d+R", buffer)
            if m:
                buffer = buffer[:m.start()] + buffer[m.end():]
                return (time.monotonic() - t) * 1000
            if select.select([IN], [], [], 0.05)[0]: buffer += os.read(IN, 65536)
        return None

    def questions(s):
        ask = [("sharp", "Was the small monitor made of sharp, square pixels?"),
               ("covers", "Was the window in front of the moon, and did the moon come back?"),
               ("flicker", "Did anything flicker or leave traces?"),
               ("smooth", "Did the window follow your finger well enough?")]
        if not s.found["pixels"]: ask = ask[2:]
        send(f"{ESC}_Ga=d,d=A,q=2{ESC}\\{ESC}[?1003l{ESC}[?1006l")
        for i, (id_, t) in enumerate(ask):
            send(f"{ESC}[0m{ESC}[2J{at(2, 2)}{fg(QUIET)}{i + 1} of {len(ask)}{at(2, 4)}{fg(TOP)}{t}"
                 f"{at(2, 6)}{fg(TEXT)}Y yes    N no")
            while not AUTO:
                k = [s.key(a, b).lower() for a, b in pieces(1) if a == "key" or (a == "csi" and b[1] == "u")]
                if "esc" in k or "q" in k: return
                if "y" in k or "n" in k:
                    s.found[id_] = "y" in k
                    break

    def report(s):
        def yes(v): return "not answered" if v is None else "yes" if v else "no"
        f, ms = s.found, s.found.get("answer ms")
        out = ["SCREEN TEST", "",
               f"terminal               {f['name']}",
               f"characters             {s.cols} x {s.rows}",
               f"one character          {'%d x %d pixels' % f['cell'] if f['cell'] else 'does not say'}",
               f"inside tmux            {yes('TMUX' in os.environ)}",
               f"pixel pictures         {yes(f['pixels'])}",
               f"whole pictures at once {yes(f['whole pictures'])}",
               f"all keys told apart    {yes(f['all keys'])}",
               f"there and back         {str(ms) + ' ms' if ms is not None else 'no answer'}",
               f"full pictures          {f.get('full pictures a second', '-')} a second, {f.get('full picture kB', '-')} kB each"]
        if s.lag: out.append(f"while dragging         {statistics.median(s.lag):.0f} ms a picture, {s.drags} moves")
        out.append("")
        out += [f"{t.rstrip('*'):<32} {yes(id_ in s.did)}" for id_, t in s.TODO]
        out.append("")
        out += [f"{t:<32} {yes(f.get(i))}" for i, t in (
            ("sharp", "sharp square pixels"), ("covers", "window covers the picture"),
            ("flicker", "flicker or traces"), ("smooth", "follows the finger"))]
        return "\n".join(out) + "\n"


def main():
    if not (os.isatty(IN) and os.isatty(OUT)):
        sys.exit("Run this in a terminal.")
    before, test = termios.tcgetattr(IN), Test()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    try:
        tty.setraw(IN)
        send(f"{ESC}[?1049h{ESC}[?25l{ESC}[2J{at(2, 2)}asking the terminal ...")
        test.ask_terminal()
        test.speed()
        if test.play(): test.questions()
    except KeyboardInterrupt:
        pass
    finally:
        try:
            send(f"{ESC}[?2026l{ESC}_Ga=d,d=A,q=2{ESC}\\{ESC}[?1003l{ESC}[?1006l"
                 + (f"{ESC}[<u" if test.found.get("all keys") else "") + f"{ESC}[0m{ESC}[?25h{ESC}[?1049l")
        finally:
            termios.tcsetattr(IN, termios.TCSAFLUSH, before)
    if "pixels" in test.found:
        path, text = os.path.expanduser("~/screen-test-result.txt"), test.report()
        with open(path, "w") as f: f.write(text)
        print(text + f"\nSaved as {path}")


if __name__ == "__main__":
    main()

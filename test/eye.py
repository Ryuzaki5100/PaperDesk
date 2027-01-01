"""A terminal that only exists in a script: runs the desktop, plays a hand, and keeps what a real one would show.
Needs pillow and numpy. Use:  t = Eye(cols, rows, cell=(16,32), pixels=True); t.click(..); t.wait(.5); t.png("a.png")"""
import base64, fcntl, io, os, pty, re, select, struct, sys, termios, time, unicodedata, zlib
import numpy as np
from PIL import Image, ImageDraw, ImageFont

FONT = next((f for f in (os.environ.get("EYE_FONT", ""), "/System/Library/Fonts/Menlo.ttc",
             "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf") if os.path.exists(f)), None)
TOKEN = re.compile(rb"\x1b_G(.*?)\x1b\\|\x1b\](.*?)(?:\x1b\\|\x07)|\x1b\[([?><=]?)([\d;]*)([ $]?)([a-zA-Z])|([^\x1b]+)", re.S)

QUAD = dict(zip("▘▝▀▖▌▞▛", range(1, 8)))


class Eye:
    def __init__(self, cols=140, rows=46, cell=(16, 32), pixels=True, desk="target/debug/desk", home="/tmp/eye", args=(), env={}, link=None):
        self.cols, self.rows, self.cell, self.pixels = cols, rows, cell, pixels
        self.grid = [[(" ", None, None, 0)] * cols for _ in range(rows)]
        self.x = self.y = 0; self.fg = self.bg = None; self.how = 0
        self.data = {}; self.img = {}; self.placed = {}; self.cur = None; self.show = False; self.shape = 0
        self.ground = (0, 0, 0); self.pend = b""; self.part = None; self.over = False
        self.bytes = self.frames = 0; self.said = []; self.acks = True; self.out = b""; self.delay = 0; self.due = []
        env = {"PAPERDESK_SOUND_TO": "/dev/null", **env}  # quiet, unless a test wants to hear
        os.makedirs(home, exist_ok=True)
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ.update(PAPERDESK_CONFIG=home + "/config", PAPERDESK_SOCKET=home + "/s", TERM="xterm-256color", **env)
            os.environ.pop("PAPERDESK", None)
            time.sleep(.15)
            os.execv(desk, [desk, *args])
        self.tty = self.line = self.fd; self.size(cols, rows)
        self.line, self.links = self.fd, link
        if link: self._far(*link)

    def _far(self, rate, lag, room=2 << 20):
        """Between here and there lies a line: so many bytes a second, `lag` seconds one way, and `room` for what waits in it."""
        import threading
        (r1, w1), (r2, w2) = os.pipe(), os.pipe(); pty_, due, lock = self.fd, [], threading.Lock(); held = [0]
        def come():  # from the program: one after the other, as fast as the line is
            free = time.time()
            while True:
                while held[0] > room: time.sleep(.002)
                try: d = os.read(pty_, 4096)
                except OSError: d = b""
                free = max(free, time.time()) + len(d) / rate
                with lock: due.append((free + lag, d)); held[0] += len(d)
                if not d: return
        def give():
            while True:
                if not due: time.sleep(.001); continue
                at, d = due[0]; time.sleep(max(0, at - time.time()))
                with lock: due.pop(0); held[0] -= len(d)
                if not d: os.close(w1); return
                while d: d = d[os.write(w1, d):]
        def go():  # to the program
            q = []
            while True:
                if select.select([r2], [], [], max(0, q[0][0] - time.time()) if q else .05)[0]: q.append((time.time() + lag, os.read(r2, 1 << 16)))
                while q and q[0][0] <= time.time():
                    try: os.write(pty_, q.pop(0)[1])
                    except OSError: return
        for f in (come, give, go): threading.Thread(target=f, daemon=True).start()
        self.fd, self.line = r1, w2

    def size(self, cols, rows):
        self.cols, self.rows = cols, rows
        fcntl.ioctl(getattr(self, "tty", self.fd), termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, cols * self.cell[0], rows * self.cell[1]))
        self.grid = [(r + [(" ", None, None, 0)] * cols)[:cols] for r in (self.grid + [[] for _ in range(rows)])[:rows]]

    def send(self, s):
        os.write(self.line, s if isinstance(s, bytes) else s.encode())

    def wait(self, t=.3, until=None):
        end = time.time() + t
        while time.time() < end and not self.over:
            while self.due and self.due[0][0] <= time.time(): self.send(self.due.pop(0)[1])
            if until and until(self): return True
            if not select.select([self.fd], [], [], .002)[0]: continue
            try: d = os.read(self.fd, 1 << 20)
            except OSError: d = b""
            if not d: self.over = True; break
            self.bytes += len(d); self.pend += d; self._eat()
        return bool(until and until(self))

    def _eat(self):
        i = 0
        while m := TOKEN.match(self.pend, i):
            if m.end() == len(self.pend) and m[7] is not None and len(m[7]) < 4 and m[7][-1] > 127: break
            i = m.end(); self._one(m)
        self.pend = self.pend[i:]

    def _say(self, b):
        if self.delay: self.due.append((time.time() + self.delay, b))
        else: self.send(b)

    def _one(self, m):
        if m[1] is not None: return self._picture(m[1])
        if m[2] is not None:
            if g := re.match(rb"11;rgb:(..)/(..)/(..)", m[2]): self.ground = tuple(int(v, 16) for v in g.groups())
            else: self.said.append(m[2])
            return
        if m[7] is not None: return self._text(m[7].decode("utf8", "replace"))
        pre, num, mid, cmd = m[3], m[4], m[5], m[6]
        n = [int(v or 0) for v in num.split(b";")]
        if cmd == b"H": self.y, self.x = max(n[0], 1) - 1, (n[1] if len(n) > 1 else 1) - 1
        elif cmd == b"m": self._sgr(n)
        elif cmd == b"J": self.grid = [[(" ", None, None, 0)] * self.cols for _ in range(self.rows)]; self.placed = {}
        elif cmd == b"n" and n == [5]:
            self.frames += 1
            if self.acks: self._say(b"\x1b[0n")
        elif cmd == b"t" and n == [16] and self.pixels: self.send(b"\x1b[6;%d;%dt" % (self.cell[1], self.cell[0]))
        elif cmd == b"p" and pre == b"?" and self.pixels: self.send(b"\x1b[?1016;2$y")
        elif cmd == b"c": self.send(b"\x1b[?62;22c")
        elif cmd == b"q": self.shape = n[0]
        elif cmd in b"hl" and pre == b"?" and n == [25]:
            self.show = cmd == b"h"
            if self.show: self.cur = (self.x, self.y)

    def _sgr(self, n):
        i = 0
        while i < len(n):
            v = n[i]
            if v == 0: self.fg = self.bg = None; self.how = 0
            elif v in (1, 2, 3, 4, 9): self.how |= 1 << v
            elif v == 39: self.fg = None
            elif v == 49: self.bg = None
            elif v in (38, 48) and n[i + 1:i + 2] == [2]:
                c = tuple(n[i + 2:i + 5]); i += 4
                if v == 38: self.fg = c
                else: self.bg = c
            i += 1

    def _text(self, t):
        for c in t:
            if c < " ": continue
            if unicodedata.combining(c): continue
            if 0 <= self.y < self.rows and 0 <= self.x < self.cols: self.grid[self.y][self.x] = (c, self.fg, self.bg, self.how)
            self.x += 2 if unicodedata.east_asian_width(c) in "WF" else 1

    def _picture(self, b):
        head, _, data = b.partition(b";")
        k = dict(p.split(b"=", 1) for p in head.split(b",") if b"=" in p)
        a = k.get(b"a", b"")
        if a == b"q":
            if self.pixels: self.send(b"\x1b_Gi=" + k[b"i"] + b";OK\x1b\\")
        elif a == b"t" or (not a and self.part):
            if a: self.part = [k, []]
            self.part[1].append(data)
            if k.get(b"m") != b"1":
                h, d = self.part; self.part = None
                if h[b"f"] == b"100":
                    self.img[int(h[b"i"])] = np.asarray(Image.open(io.BytesIO(base64.b64decode(b"".join(d)))).convert("RGB")); return
                w, hh = int(h[b"s"]), int(h[b"v"])
                self.img[int(h[b"i"])] = np.frombuffer(zlib.decompress(base64.b64decode(b"".join(d))), np.uint8).reshape(hh, w, 3)
        elif a == b"p":
            i = int(k[b"i"]); assert i in self.img, "a picture that was never sent"
            self.placed[(i, int(k[b"p"]))] = (self.x, self.y, int(k.get(b"c", 0)), int(k.get(b"r", 0)))
        elif a == b"d":
            if k[b"d"] == b"A": self.placed = {}; self.img = {}
            elif k[b"d"] == b"i": self.placed.pop((int(k[b"i"]), int(k[b"p"])), None)
            elif k[b"d"] == b"I":
                i = int(k[b"i"]); assert not any(q[0] == i for q in self.placed), "a picture in use thrown away"
                self.img.pop(i, None)

    # the hand: places in characters, may be parts of one
    def _m(self, b, x, y, end="M"):
        x, y = (int(x * self.cell[0]) + 1, int(y * self.cell[1]) + 1) if self.pixels else (int(x) + 1, int(y) + 1)
        self.send(f"\x1b[<{b};{x};{y}{end}")
    def move(self, x, y, held=False): self._m(32 if held else 35, x, y)
    def down(self, x, y, b=0): self._m(b, x, y)
    def up(self, x, y, b=0): self._m(b, x, y, "m")
    def click(self, x, y, b=0): self.move(x, y); self.down(x, y, b); self.up(x, y, b)

    def text(self): return "\n".join("".join(c[0] for c in r).rstrip() for r in self.grid)

    def image(self):
        cw, ch = self.cell
        im = np.zeros((self.rows * ch, self.cols * cw, 3), np.uint8); im[:] = self.ground
        for (i, _), (x, y, c, r) in self.placed.items():
            p = self.img[i]
            if c: p = np.asarray(Image.fromarray(p).resize((c * cw, r * ch), Image.BILINEAR))
            h, w = p.shape[:2]
            part = im[y * ch:y * ch + h, x * cw:x * cw + w]; part[:] = p[:part.shape[0], :part.shape[1]]
        for y, r in enumerate(self.grid):
            for x, c in enumerate(r):
                if c[2]: im[y * ch:y * ch + ch, x * cw:x * cw + cw] = c[2]
        im = Image.fromarray(im); d = ImageDraw.Draw(im)
        f = ImageFont.truetype(FONT, int(ch * .8))
        for y, r in enumerate(self.grid):
            for x, (c, fg, bg, how) in enumerate(r):
                fg = fg or (230, 230, 230)
                if c in QUAD:
                    for k in range(4):
                        if QUAD[c] >> k & 1:
                            a, b = x * cw + k % 2 * cw // 2, y * ch + k // 2 * ch // 2
                            d.rectangle([a, b, a + cw // 2 - 1, b + ch // 2 - 1], fill=fg)
                elif c == "█": d.rectangle([x * cw, y * ch, x * cw + cw - 1, y * ch + ch - 1], fill=fg)
                elif c != " ": d.text((x * cw, y * ch), c, fg, font=f)
        if self.show and self.cur:
            x, y = self.cur; x *= cw; y *= ch
            d.rectangle([x, y, x + (2 if self.shape in (5, 6) else cw - 1), y + ch - 1], outline=(255, 120, 60), width=2)
        return im
    def png(self, to, scale=1):
        im = self.image()
        if scale != 1: im = im.resize((int(im.width * scale), int(im.height * scale)), Image.LANCZOS)
        im.save(to)

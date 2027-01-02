//! A window's own terminal: a program on a pty and what it has written, kept by alacritty's terminal.

use crate::{
    config,
    keys::{self, Code},
    letters::Sheet,
    screen::Cursor,
    theme::{self, Rgb},
};
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{cell::Flags, viewport_to_point, Config, Term, TermMode},
    vte::ansi::{Color, CursorShape, CursorStyle, NamedColor, Processor, Rgb as Vte},
};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use ratatui_core::{
    buffer::Buffer,
    style::{Color as Ink, Modifier},
};
use std::{cell::RefCell, io::Read, io::Write, rc::Rc, sync::mpsc, time::Instant};

#[derive(Clone, Default)]
struct Ear(Rc<RefCell<Vec<Event>>>);
impl EventListener for Ear {
    fn send_event(&self, e: Event) {
        self.0.borrow_mut().push(e);
    }
}
struct Size(i32, i32);
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1 as usize
    }
    fn screen_lines(&self) -> usize {
        self.1 as usize
    }
    fn columns(&self) -> usize {
        self.0 as usize
    }
}

/// What a shell wants from the desktop.
pub enum Wish {
    Title(String),
    Clipboard(String),
    Bell,
}

pub struct Shell {
    term: Term<Ear>,
    ear: Ear,
    parser: Processor,
    write: mpsc::Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    pub cols: i32,
    pub rows: i32,
    /// percent of the terminal's own letters
    pub size: i64,
    /// the letters, where they are drawn by us
    pub sheet: RefCell<Sheet>,
    selecting: bool,
    begun: std::time::Instant,
    /// a program of its own, no shell; and whether it has ended with a fault
    one: bool,
    pub over: bool,
}

fn options(c: &config::Shell) -> Config {
    let shape = match c.cursor.as_str() {
        "line" => CursorShape::Beam,
        "low" => CursorShape::Underline,
        _ => CursorShape::Block,
    };
    Config {
        scrolling_history: c.history.clamp(0, 200_000) as usize,
        default_cursor_style: CursorStyle {
            shape,
            blinking: true,
        },
        ..Config::default()
    }
}

fn ours() -> std::path::PathBuf {
    crate::apps::home().join("shell")
}
/// Writes the colours down for the programs in shells; those that run see that the file is new.
pub fn colors(s: &theme::Shell, pal: &theme::Palette, paper: bool, whole: Option<theme::Scheme>) {
    let hex = |c: theme::Rgb| format!("\"#{:02x}{:02x}{:02x}\"", c[0], c[1], c[2]);
    let mut t = format!("return {{ paper = {paper}, bg = {}, fg = {}", hex(s.bg), hex(s.fg));
    for (n, l) in [("quiet", theme::QUIET), ("text", theme::TEXT), ("top", theme::TOP), ("lift", theme::LIFT), ("deep", theme::DEEP), ("sel", theme::SEL), ("ground", theme::GROUND)] {
        t += &format!(", {n} = {}", hex(pal[l as usize]));
    }
    if let Some(w) = whole {
        t += &format!(", whole = true, orange = {}", hex(w.base[9]));
    }
    t += ", ansi = { ";
    t += &s.ansi.iter().map(|c| hex(*c)).collect::<Vec<_>>().join(", ");
    t += " } }\n";
    let to = ours().join("colors.lua");
    if std::fs::read_to_string(&to).is_ok_and(|o| o == t) {
        return;
    }
    crate::kit::keep(&ours().join("nvim/plugin/paperdesk.lua"), include_bytes!("nvim_plugin.lua"));
    crate::kit::keep(&ours().join("nvim/colors/paperdesk.lua"), include_bytes!("nvim.lua"));
    crate::kit::keep(&to, t.as_bytes());
}

impl Shell {
    pub fn start(
        command: &str,
        dir: Option<&std::path::Path>,
        c: &config::Shell,
        (cols, rows): (i32, i32),
        heard: impl Fn(Option<Vec<u8>>) -> bool + Send + 'static,
    ) -> Result<Shell, String> {
        let (cols, rows) = (cols.max(2), rows.max(1));
        let say = |e: &dyn std::fmt::Display| e.to_string();
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: rows as u16,
                cols: cols as u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| say(&e))?;
        let user = if c.program.is_empty() {
            std::env::var("SHELL").unwrap_or("/bin/sh".into())
        } else {
            c.program.clone()
        };
        let mut cmd;
        if command.is_empty() {
            cmd = CommandBuilder::new(&user);
            cmd.arg("-l");
        } else {
            // sh reads the line, because "${EDITOR:-vi}" is not for every shell
            cmd = CommandBuilder::new("/bin/sh");
            cmd.args(["-c", command]);
        }
        if let Some(h) = dir.map(|d| d.as_os_str().to_owned()).or_else(|| std::env::var_os("HOME")) {
            cmd.cwd(h);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("PAPERDESK", "1");
        if c.nvim {
            // a folder of ours among those where nvim looks for what belongs to it
            let old = std::env::var("XDG_CONFIG_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or("/etc/xdg".into());
            cmd.env("XDG_CONFIG_DIRS", format!("{}:{old}", ours().display()));
            cmd.env("PAPERDESK_COLORS", ours().join("colors.lua"));
        }
        for k in [
            "TMUX",
            "TERM_PROGRAM",
            "TERM_PROGRAM_VERSION",
            "GHOSTTY_RESOURCES_DIR",
            "LINES",
            "COLUMNS",
        ] {
            cmd.env_remove(k);
        }
        let child = pty.slave.spawn_command(cmd).map_err(|e| say(&e))?;
        drop(pty.slave);
        let mut from = pty.master.try_clone_reader().map_err(|e| say(&e))?;
        let mut to = pty.master.take_writer().map_err(|e| say(&e))?;
        std::thread::spawn(move || {
            let mut b = vec![0; 65536];
            while let Ok(n @ 1..) = from.read(&mut b) {
                if !heard(Some(b[..n].to_vec())) {
                    return;
                }
            }
            heard(None);
        });
        // a program that does not read must not hold the desktop up
        let (write, lines) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for b in lines {
                if to.write_all(&b).and_then(|_| to.flush()).is_err() {
                    return;
                }
            }
        });
        let ear = Ear::default();
        let term = Term::new(options(c), &Size(cols, rows), ear.clone());
        Ok(Shell {
            term,
            ear,
            parser: Processor::new(),
            write,
            master: pty.master,
            child,
            cols,
            rows,
            size: c.size,
            sheet: Default::default(),
            selecting: false,
            begun: std::time::Instant::now(),
            one: !command.is_empty(),
            over: false,
        })
    }
    /// It is at its end. A program that failed right after its start says so, and its window stays until a key is pressed.
    pub fn failed(&mut self, colors: &theme::Shell) -> bool {
        if !self.one || self.over || self.begun.elapsed().as_secs() >= 5 {
            return false;
        }
        let good = (0..20).find_map(|_| {
            let s = self.child.try_wait().ok().flatten();
            if s.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            s
        });
        self.over = good.is_some_and(|s| !s.success());
        if self.over {
            self.heard(b"\r\n\x1b[0m\r\nThis program ended right away. Any key closes the window.\r\n", colors);
        }
        self.over
    }

    pub fn setup(&mut self, c: &config::Shell) {
        self.term.set_options(options(c));
    }
    pub fn resize(&mut self, cols: i32, rows: i32) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) != (self.cols, self.rows) {
            (self.cols, self.rows) = (cols, rows);
            let before = self.wrapped();
            self.term.resize(Size(cols, rows));
            // A shell goes up as many rows as its prompt had before and clears from there. If the
            // prompt has fewer rows now, that would take what is above it, so the cursor goes down first.
            for _ in self.wrapped()..before {
                self.parser.advance(&mut self.term, b"\n");
            }
            let _ = self.master.resize(PtySize {
                rows: rows as u16,
                cols: cols as u16,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }
    /// How many rows above the cursor belong to the same line.
    fn wrapped(&self) -> usize {
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            return 0;
        }
        let grid = self.term.grid();
        let (last, top) = (grid.last_column(), grid.topmost_line());
        let mut l = grid.cursor.point.line;
        let mut n = 0;
        while l > top && grid[Line(l.0 - 1)][last].flags.contains(Flags::WRAPLINE) {
            l -= 1;
            n += 1;
        }
        n
    }
    pub fn send(&self, b: Vec<u8>) {
        let _ = self.write.send(b);
    }

    pub fn heard(&mut self, b: &[u8], colors: &theme::Shell) -> Vec<Wish> {
        self.parser.advance(&mut self.term, b);
        self.events(colors)
    }
    /// A picture a program has begun and not finished is shown after a while all the same.
    pub fn overdue(&mut self) -> bool {
        let late = self
            .parser
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|t| t <= Instant::now());
        if late {
            self.parser.stop_sync(&mut self.term);
        }
        late
    }
    pub fn holding(&self) -> bool {
        self.parser.sync_timeout().sync_timeout().is_some()
    }

    fn events(&mut self, colors: &theme::Shell) -> Vec<Wish> {
        let all: Vec<Event> = self.ear.0.borrow_mut().drain(..).collect();
        let mut out = vec![];
        for e in all {
            match e {
                Event::PtyWrite(s) => self.send(s.into_bytes()),
                Event::Title(t) => out.push(Wish::Title(t)),
                Event::ResetTitle => out.push(Wish::Title(String::new())),
                Event::ClipboardStore(_, s) => out.push(Wish::Clipboard(s)),
                Event::Bell => out.push(Wish::Bell),
                Event::ColorRequest(n, f) => {
                    let [r, g, b] = index(n, colors);
                    self.send(f(Vte { r, g, b }).into_bytes());
                }
                Event::TextAreaSizeRequest(f) => self.send(
                    f(WindowSize {
                        num_lines: self.rows as u16,
                        num_cols: self.cols as u16,
                        cell_width: 8,
                        cell_height: 16,
                    })
                    .into_bytes(),
                ),
                _ => {}
            }
        }
        out
    }

    pub fn key(&mut self, code: Code, mods: u8) {
        if mods == keys::SHIFT && matches!(code, Code::PageUp | Code::PageDown) {
            self.term.scroll_display(if code == Code::PageUp {
                Scroll::PageUp
            } else {
                Scroll::PageDown
            });
            return;
        }
        self.term.scroll_display(Scroll::Bottom);
        self.term.selection = None;
        self.send(keys::for_shell(
            code,
            mods,
            self.term.mode().contains(TermMode::APP_CURSOR),
        ));
    }
    pub fn paste(&mut self, b: &[u8]) {
        self.term.scroll_display(Scroll::Bottom);
        if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            // what is pasted cannot end the paste by itself
            let clean: Vec<u8> = b.iter().copied().filter(|c| *c != 27).collect();
            self.send([b"\x1b[200~".as_slice(), &clean, b"\x1b[201~"].concat());
        } else {
            self.send(
                String::from_utf8_lossy(b)
                    .replace("\r\n", "\r")
                    .replace('\n', "\r")
                    .into_bytes(),
            );
        }
    }

    /// Does the program in it want to hear of the wheel itself?
    pub fn rolls(&self, b: u32) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE) && b & 4 == 0 && !self.selecting
    }
    /// The mouse at a character of this window. Says what was chosen, when a choice is done.
    pub fn mouse(&mut self, b: u32, x: i32, y: i32, down: bool, wheel: i64) -> Option<String> {
        let mode = *self.term.mode();
        let (x, y) = (x.clamp(0, self.cols - 1), y.clamp(0, self.rows - 1));
        let (moves, roll, shift) = (b & 32 != 0, b & 64 != 0, b & 4 != 0);
        let wants = if moves {
            mode.contains(TermMode::MOUSE_MOTION)
                || mode.contains(TermMode::MOUSE_DRAG) && b & 3 != 3
        } else {
            mode.intersects(TermMode::MOUSE_MODE)
        };
        if wants && !shift && !self.selecting {
            if mode.contains(TermMode::SGR_MOUSE) {
                self.send(
                    format!(
                        "\x1b[<{b};{};{}{}",
                        x + 1,
                        y + 1,
                        if down { 'M' } else { 'm' }
                    )
                    .into_bytes(),
                );
            } else if x < 223 && y < 223 {
                let b = if down { b } else { b & !3 | 3 };
                self.send(vec![
                    27,
                    b'[',
                    b'M',
                    b as u8 + 32,
                    x as u8 + 33,
                    y as u8 + 33,
                ]);
            }
            return None;
        }
        if roll {
            if b & 2 != 0 {
                return None; // sideways
            }
            let n = if b & 1 == 0 { wheel } else { -wheel } as i32;
            if mode.contains(TermMode::ALT_SCREEN) {
                let k = keys::for_shell(
                    if n > 0 { Code::Up } else { Code::Down },
                    0,
                    mode.contains(TermMode::APP_CURSOR),
                );
                self.send(k.repeat(n.unsigned_abs() as usize));
            } else {
                self.term.scroll_display(Scroll::Delta(n));
            }
            return None;
        }
        if b & 3 != 0 {
            return None;
        }
        let p = viewport_to_point(
            self.term.grid().display_offset(),
            Point::new(y as usize, Column(x as usize)),
        );
        if down && !moves {
            self.term.selection = Some(Selection::new(SelectionType::Simple, p, Side::Left));
            self.selecting = true;
        } else if self.selecting && moves {
            if let Some(s) = &mut self.term.selection {
                s.update(p, Side::Right);
            }
        } else if !down && self.selecting {
            self.selecting = false;
            let t = self
                .term
                .selection_to_string()
                .filter(|t| !t.trim().is_empty());
            if t.is_none() {
                self.term.selection = None;
            }
            return t;
        }
        None
    }
    pub fn selecting(&self) -> bool {
        self.selecting
    }

    pub fn draw(
        &self,
        buf: &mut Buffer,
        x0: i32,
        y0: i32,
        cols: i32,
        rows: i32,
        s: &theme::Shell,
    ) -> Option<Cursor> {
        let r = self.term.renderable_content();
        let area = *buf.area();
        let over = r.colors;
        let paint = |c: Color, bold: bool| -> Rgb {
            let n = match c {
                Color::Spec(v) => return [v.r, v.g, v.b],
                Color::Indexed(n) => n as usize,
                Color::Named(n) => match n {
                    n if (n as usize) < 8 && bold => n as usize + 8,
                    NamedColor::BrightForeground => 256,
                    n => n as usize,
                },
            };
            match over[n] {
                Some(v) => [v.r, v.g, v.b],
                None => index(n, s),
            }
        };
        let ink = |c: Rgb| Ink::Rgb(c[0], c[1], c[2]);
        for i in r.display_iter {
            let (x, y) = (
                i.point.column.0 as i32,
                i.point.line.0 + r.display_offset as i32,
            );
            let (sx, sy) = (x0 + x, y0 + y);
            if x >= cols
                || y >= rows
                || y < 0
                || sx < 0
                || sy < 0
                || sx >= area.width as i32
                || sy >= area.height as i32
            {
                continue;
            }
            let f = i.cell.flags;
            let cell = &mut buf[(sx as u16, sy as u16)];
            let (mut fg, mut bg) = (
                paint(i.cell.fg, f.contains(Flags::BOLD)),
                paint(i.cell.bg, false),
            );
            if f.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if r.selection.is_some_and(|s| s.contains(i.point)) {
                bg = s.select;
            }
            if f.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let mut m = Modifier::empty();
            for (a, b) in [
                (Flags::BOLD, Modifier::BOLD),
                (Flags::DIM, Modifier::DIM),
                (Flags::ITALIC, Modifier::ITALIC),
                (Flags::STRIKEOUT, Modifier::CROSSED_OUT),
            ] {
                if f.contains(a) {
                    m |= b;
                }
            }
            if f.intersects(Flags::ALL_UNDERLINES) {
                m |= Modifier::UNDERLINED;
            }
            cell.modifier = m;
            cell.set_fg(ink(fg)).set_bg(ink(bg));
            let c = i.cell.c;
            // a wide sign whose second half lies outside would run over the window's edge
            if f.contains(Flags::WIDE_CHAR_SPACER)
                || c.is_control()
                || (f.contains(Flags::WIDE_CHAR) && x + 1 >= cols)
            {
                cell.set_char(' ');
            } else if let Some(more) = i.cell.zerowidth() {
                cell.set_symbol(
                    &std::iter::once(c)
                        .chain(more.iter().copied())
                        .collect::<String>(),
                );
            } else {
                cell.set_char(c);
            }
        }
        let k = r.cursor;
        let (x, y) = (
            k.point.column.0 as i32,
            k.point.line.0 + r.display_offset as i32,
        );
        let style = self.term.cursor_style();
        let shape = match k.shape {
            CursorShape::Hidden => return None,
            CursorShape::Beam => 5,
            CursorShape::Underline => 3,
            _ => 1,
        } + !style.blinking as u8;
        (x < cols && y < rows).then_some(Cursor {
            x: x0 + x,
            y: y0 + y,
            shape,
        })
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let mut child = std::mem::replace(&mut self.child, Box::new(Gone));
        std::thread::spawn(move || child.wait());
    }
}
#[derive(Debug)]
struct Gone;
impl portable_pty::ChildKiller for Gone {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
        Box::new(Gone)
    }
}
impl Child for Gone {
    fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
        Ok(None)
    }
    fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
        Ok(portable_pty::ExitStatus::with_exit_code(0))
    }
    fn process_id(&self) -> Option<u32> {
        None
    }
}

fn index(n: usize, s: &theme::Shell) -> Rgb {
    match n {
        0..=15 => s.ansi[n],
        16..=231 => {
            let n = n - 16;
            [n / 36, n / 6 % 6, n % 6].map(|v| if v == 0 { 0 } else { (55 + v * 40) as u8 })
        }
        232..=255 => [(8 + (n - 232) * 10) as u8; 3],
        257 => s.bg,
        n if n == NamedColor::DimForeground as usize => s.fg.map(|v| (v as u16 * 2 / 3) as u8),
        n if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&n) => {
            s.ansi[n - NamedColor::DimBlack as usize].map(|v| (v as u16 * 2 / 3) as u8)
        }
        _ => s.fg,
    }
}

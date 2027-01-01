//! One hue for everything the desktop draws, in steps that each mean something. The steps are worked out from the hue
//! and held to a contrast, so that every colour is as readable as the next, on the dark look and on the light one.

pub type Rgb = [u8; 3];

pub const GROUND: u8 = 0; // inside windows and bars
pub const QUIET: u8 = 1; // hints and quiet frames
pub const TEXT: u8 = 2;
pub const TOP: u8 = 3; // titles, values
pub const LIFT: u8 = 4; // a head, a group
pub const DEEP: u8 = 5; // the title of the window in front, hills
pub const TERM: u8 = 6; // behind a shell
pub const SEL: u8 = 7; // what is chosen; its letters are GROUND
pub const SHADE: u8 = 8; // shadows
pub const MIST: u8 = 9; // for wallpapers: nearly the ground
pub type Palette = [Rgb; 10];

pub struct Hue {
    pub id: &'static str,
    pub name: &'static str,
    core: Rgb,
    glow: Rgb,
}
pub const HUES: [Hue; 8] = [
    Hue {
        id: "periwinkle",
        name: "PERIWINKLE",
        core: [198, 190, 255],
        glow: [104, 84, 255],
    },
    Hue {
        id: "green",
        name: "GREEN",
        core: [150, 255, 170],
        glow: [20, 235, 80],
    },
    Hue {
        id: "amber",
        name: "AMBER",
        core: [255, 196, 84],
        glow: [255, 130, 0],
    },
    Hue {
        id: "white",
        name: "PAPER WHITE",
        core: [236, 240, 232],
        glow: [150, 156, 150],
    },
    Hue {
        id: "blue",
        name: "ICE BLUE",
        core: [170, 226, 255],
        glow: [30, 130, 255],
    },
    Hue {
        id: "rose",
        name: "ROSE",
        core: [255, 190, 214],
        glow: [240, 70, 140],
    },
    Hue {
        id: "teal",
        name: "TEAL",
        core: [170, 246, 236],
        glow: [0, 190, 180],
    },
    Hue {
        id: "red",
        name: "EVIL RED",
        core: [255, 150, 140],
        glow: [255, 40, 24],
    },
];

/// The two colours a palette is worked out from: a lit dot and the light round it.
pub type Pair = (Rgb, Rgb);
pub fn hue(id: &str) -> Pair {
    let h = HUES.iter().find(|h| h.id == id).unwrap_or(&HUES[0]);
    (h.core, h.glow)
}
/// "#ff8800" or "f80"
pub fn hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some(x(v)),
        3 => Some([
            (v >> 8 & 15) as u8 * 17,
            (v >> 4 & 15) as u8 * 17,
            (v & 15) as u8 * 17,
        ]),
        _ => None,
    }
}
/// From one colour of one's own.
pub fn own(c: Rgb) -> Pair {
    (mix(c, [255, 255, 255], 0.5), c)
}
pub fn light(c: Rgb) -> f32 {
    (0.3 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32) / 255.
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t)
            .round()
            .clamp(0., 255.) as u8
    })
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let l = |c: Rgb| {
        let f = |v: u8| {
            let v = v as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    };
    let (a, b) = (l(a), l(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The first colour on the way from `a` to `b` that stands out from `ground` so much.
fn reach(a: Rgb, b: Rgb, ground: Rgb, want: f32) -> Rgb {
    (0..=50)
        .map(|i| mix(a, b, i as f32 / 50.))
        .find(|c| contrast(*c, ground) >= want)
        .unwrap_or(b)
}

pub fn palette(paper: bool, (core, glow): Pair) -> Palette {
    // the two that were drawn by hand
    let exact = |v: [u32; 10]| v.map(x);
    if !paper && (core, glow) == hue("periwinkle") {
        return exact([
            0x0c0b1a, 0x7f74dc, 0x9e92f4, 0xeeeaff, 0x1a1738, 0x322b70, 0x101116, 0x9e92f4, 0x05050b, 0x131129,
        ]);
    }
    if paper && (core, glow) == hue("white") {
        return exact([
            0xecede6, 0x696c66, 0x4a4d48, 0x181918, 0xbec0b8, 0x80837d, 0xf4f4ee, 0x181918, 0x181918, 0xd5d6cf,
        ]);
    }
    if paper {
        let ground = mix([240, 240, 235], core, 0.10);
        let ink = mix([20, 21, 21], glow, 0.08);
        let lift = mix(ground, mix(glow, [120, 122, 118], 0.55), 0.30);
        let deep = mix(ground, mix(glow, [70, 72, 70], 0.55), 0.62);
        let quiet = reach(deep, ink, ground, 4.6);
        [
            ground,
            quiet,
            reach(quiet, ink, ground, 7.5),
            ink,
            lift,
            deep,
            ground,
            ink,
            ink,
            mix(ground, lift, 0.5),
        ]
    } else {
        let ground = mix([5, 5, 9], glow, 0.06);
        let lift = mix([7, 7, 10], glow, 0.17);
        let deep = mix([7, 7, 10], glow, 0.42);
        let quiet = reach(deep, core, lift, 4.6);
        let top = mix(core, [255, 255, 255], 0.75);
        let text = reach(mix(quiet, core, 0.55), top, lift, 7.);
        [
            ground,
            quiet,
            text,
            top,
            lift,
            deep,
            ground,
            text,
            mix(ground, [0, 0, 0], 0.6),
            mix(ground, lift, 0.5),
        ]
    }
}

/// A whole theme: sixteen colours in the order of base16, and the one that leads.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scheme {
    pub base: [Rgb; 16],
    pub lead: Rgb,
}
impl Scheme {
    /// "1d2021...": sixteen colours one after the other, and the leading one if it is not the blue of them
    pub fn read(t: &str) -> Option<Scheme> {
        let t: String = t.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        let v: Vec<Rgb> = (0..t.len() / 6).filter_map(|i| hex(&t[i * 6..i * 6 + 6])).collect();
        (v.len() >= 16).then(|| Scheme { base: std::array::from_fn(|i| v[i]), lead: v.get(16).copied().unwrap_or(v[13]) })
    }
    pub fn write(&self) -> String {
        self.base.iter().chain([&self.lead]).map(|c| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect::<Vec<_>>().join(" ")
    }
    pub fn paper(&self) -> bool {
        light(self.base[0]) > light(self.base[5])
    }
    /// The same said of a desktop that was worked out from one hue.
    pub fn of(p: &Palette, s: &Shell) -> Scheme {
        let (c, a) = (|i: u8| p[i as usize], &s.ansi);
        let dark = light(c(GROUND)) < 0.5;
        Scheme {
            base: [c(GROUND), c(LIFT), c(DEEP), c(QUIET), mix(c(QUIET), c(TOP), 0.5), mix(c(QUIET), c(TOP), 0.85), c(TOP), if dark { [255; 3] } else { [0; 3] }, a[1], mix(a[1], a[3], 0.5), a[3], a[2], a[6], a[4], a[5], a[13]],
            lead: c(TEXT),
        }
    }
}
/// All that are brought along: id, name, colours.
pub fn schemes() -> &'static [(&'static str, &'static str, Scheme)] {
    static ALL: std::sync::OnceLock<Vec<(&str, &str, Scheme)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("themes.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
            let mut v = l.split('|');
            Some((v.next()?, v.next()?, Scheme::read(v.next()?)?))
        }).collect()
    })
}
/// The theme's own colours where they can be read, and a little stronger where not.
pub fn worn(s: &Scheme) -> Palette {
    let b = &s.base;
    let paper = s.paper();
    let end = if paper { [0; 3] } else { [255; 3] };
    let ground = b[0];
    // some have the same colour twice
    let fits = |c: Rgb, from: Rgb, most: f32| (1.06..most).contains(&contrast(c, from));
    let lift = if fits(b[1], ground, 1.9) { b[1] } else { mix(ground, b[5], 0.09) };
    let deep = if fits(b[2], lift, 2.6) { b[2] } else { mix(lift, s.lead, 0.22) };
    let low = if contrast(lift, end) < contrast(ground, end) { lift } else { ground };
    let quiet = reach(reach(b[3], b[5], low, 4.5), end, low, 4.5);
    let text = reach(s.lead, end, low, 5.5);
    let top = reach(if contrast(b[6], ground) > contrast(b[5], ground) { b[6] } else { b[5] }, end, low, 9.);
    [ground, quiet, text, top, lift, deep, ground, reach(s.lead, end, ground, 6.), if paper { mix(b[5], end, 0.5) } else { mix(ground, [0; 3], 0.6) }, mix(ground, lift, 0.5)]
}
pub fn inside(s: &Scheme) -> Shell {
    let b = &s.base;
    let n = [0, 8, 11, 10, 13, 14, 12, 5, 3, 8, 11, 10, 13, 14, 12, 7];
    Shell { fg: b[5], bg: b[0], ansi: n.map(|i| b[i]), select: b[2] }
}

/// What a shell writes in: its sixteen colours, its letters and its ground.
#[derive(Clone, PartialEq)]
pub struct Shell {
    pub fg: Rgb,
    pub bg: Rgb,
    pub ansi: [Rgb; 16],
    pub select: Rgb,
}
const fn x(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}
pub fn shell(kind: &str, paper: bool, p: &Palette) -> Shell {
    let light = kind == "light" || (kind == "look" && paper) || (kind == "desk" && paper);
    let mut s = if light {
        Shell {
            fg: x(0x22252a),
            bg: x(0xf6f6f1),
            ansi: [
                x(0x22252a),
                x(0xb02a22),
                x(0x23702f),
                x(0x8a5a00),
                x(0x1f55a8),
                x(0x7a359e),
                x(0x0f6d78),
                x(0x8f938c),
                x(0x6d716c),
                x(0xc43a30),
                x(0x2d7f3a),
                x(0x9a6700),
                x(0x2b66c4),
                x(0x8d44b4),
                x(0x16808d),
                x(0x4a4e4a),
            ],
            select: x(0xcfd6e6),
        }
    } else {
        Shell {
            fg: x(0xd6d9de),
            bg: x(0x101116),
            ansi: [
                x(0x3b4149),
                x(0xee8a83),
                x(0x8fd18a),
                x(0xe8c778),
                x(0x7fb2f0),
                x(0xc9a0ee),
                x(0x78cfd0),
                x(0xd6d9de),
                x(0x7f8792),
                x(0xff9f98),
                x(0xa5e3a0),
                x(0xf5d88e),
                x(0x9ac4fb),
                x(0xdab8fa),
                x(0x92e2e3),
                x(0xffffff),
            ],
            select: x(0x34405a),
        }
    };
    if kind == "desk" {
        s.bg = p[GROUND as usize];
        s.fg = p[TOP as usize];
        s.select = p[LIFT as usize];
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whole_themes() {
        assert!(schemes().len() > 300);
        for (id, _, s) in schemes() {
            let p = worn(s);
            let c = |a: u8, b: u8| contrast(p[a as usize], p[b as usize]);
            // one or two have a ground in the middle, on which nothing reaches more
            let most = contrast(p[0], [0; 3]).max(contrast(p[0], [255; 3]));
            assert!(c(QUIET, GROUND) >= 4.4_f32.min(most * 0.8), "{id} quiet {}", c(QUIET, GROUND));
            assert!(c(TEXT, GROUND) >= 5.4_f32.min(most * 0.8), "{id} text {}", c(TEXT, GROUND));
            assert!(c(TOP, GROUND) >= 8.9_f32.min(most * 0.8), "{id} top {}", c(TOP, GROUND));
            assert!(c(GROUND, SEL) >= 5.9_f32.min(most * 0.8), "{id} chosen {}", c(GROUND, SEL));
            assert_eq!(Scheme::read(&s.write()), Some(*s));
        }
    }
    #[test]
    fn own_colours_are_readable_too() {
        for c in [
            "#000000", "#ffffff", "0000ff", "#ff0", "#123456", "#00ff00", "#7a3",
        ] {
            for paper in [false, true] {
                let p = palette(paper, own(hex(c).unwrap()));
                assert!(
                    contrast(p[QUIET as usize], p[GROUND as usize]) >= 4.5,
                    "{c} {paper}"
                );
                assert!(
                    contrast(p[TOP as usize], p[GROUND as usize]) >= 9.,
                    "{c} {paper}"
                );
                assert!(
                    contrast(p[GROUND as usize], p[SEL as usize]) >= 6.,
                    "{c} {paper}"
                );
            }
        }
        assert_eq!(hex("nothing"), None);
    }
    #[test]
    fn every_colour_is_readable() {
        for paper in [false, true] {
            for h in &HUES {
                let p = palette(paper, hue(h.id));
                let c = |a: u8, b: u8| contrast(p[a as usize], p[b as usize]);
                assert!(
                    c(QUIET, GROUND) >= 4.5,
                    "{} {paper} quiet {}",
                    h.id,
                    c(QUIET, GROUND)
                );
                assert!(
                    c(TEXT, GROUND) >= 6.5,
                    "{} {paper} text {}",
                    h.id,
                    c(TEXT, GROUND)
                );
                assert!(
                    c(TOP, GROUND) >= 11.,
                    "{} {paper} top {}",
                    h.id,
                    c(TOP, GROUND)
                );
                assert!(
                    c(GROUND, SEL) >= 6.5,
                    "{} {paper} chosen {}",
                    h.id,
                    c(GROUND, SEL)
                );
                assert!(c(TOP, LIFT) >= 7., "{} {paper} head {}", h.id, c(TOP, LIFT));
            }
        }
    }
}

//! Random notes, lists heavy: several styles, and some that are odd.
pub struct Rng(pub u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) ^ 0x5851F42D4C957F2D);
        r.next();
        r.next();
        r
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn chance(&mut self, p: usize) -> bool {
        self.below(100) < p
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

pub struct Style {
    pub eol: u8,
    bullet: &'static str,
    delim: &'static str,
    indent: u8,
    messy: bool,
    loose: bool,
    pub bom: bool,
    pub no_final: bool,
    odd: usize,
    marked: bool,
}

struct G {
    r: Rng,
    s: Style,
    n: u32,
}

impl G {
    fn w(&mut self) -> String {
        self.n += 1;
        format!("w{}", self.n)
    }
    fn inline(&mut self) -> String {
        let mut out = vec![];
        for _ in 0..1 + self.r.below(3) {
            let w = self.w();
            if self.s.marked && self.r.chance(35) {
                out.push(self.marked(&w));
                continue;
            }
            let odd = self.r.chance(self.s.odd);
            out.push(if !odd {
                w
            } else {
                match self.r.below(14) {
                    0 => format!("**{w}**"),
                    1 => format!("*{w}*"),
                    2 => format!("`{w}`"),
                    3 => format!("[{w}](https://e.example/{w})"),
                    4 => format!("[[{w}]]"),
                    5 => format!("${w}$"),
                    6 => format!("~~{w}~~"),
                    7 => format!("》{w}"),
                    8 => format!("＞ {w}"),
                    9 => format!("中{w}文"),
                    10 => format!("__{w}__"),
                    11 => format!("_{w}_"),
                    12 => format!("#{w}"),
                    _ => format!("{w}?"),
                }
            });
        }
        let mut s = out.join(" ");
        if self.r.chance(self.s.odd / 6) {
            s = format!("{} {s}", self.r.pick(&["》", "＞", "1\\.", "#", "\\-"]));
        }
        s
    }
    /// A word with characters that are words to Delupad, or that the writer escapes.
    fn marked(&mut self, w: &str) -> String {
        match self.r.below(16) {
            0 => format!("<https://e.example/{w}>"),
            1 => format!("<{w}@e.example>"),
            2 => format!("[{w}]"),
            3 => format!("[{w}][ref]"),
            4 => format!("snake_{w}_case"),
            5 => format!("~{w}~"),
            6 => format!("2 * {w} * 3"),
            7 => format!("C:\\{w}\\x"),
            8 => format!("\\*{w}\\*"),
            9 => format!("\\<b>{w}"),
            10 => format!("__{w}__"),
            11 => format!("[{w}](tel:1)"),
            12 => format!("{w} &amp; co"),
            13 => format!("<u>{w}</u>"),
            14 => format!("{w} | `x`"),
            _ => format!("# {w}"),
        }
    }
    fn child_indent(&mut self, width: usize) -> String {
        let k = if self.s.messy && self.r.chance(30) {
            self.r.below(5) as u8
        } else {
            self.s.indent
        };
        // (mostly far enough in for CommonMark too; now and then not, and then it is left out)
        let short = self.s.messy && self.r.chance(8);
        let at_least = |n: usize| " ".repeat(if short { n } else { n.max(width) });
        match k {
            0 => " ".repeat(width),
            1 => at_least(2),
            2 => at_least(3),
            3 => at_least(4),
            _ => "\t".into(),
        }
    }
    fn list(&mut self, depth: usize) -> Vec<String> {
        let ordered = self.r.chance(35);
        let todo = self.r.chance(15);
        let mut num: u64 = if self.r.chance(70) {
            1
        } else {
            *self.r.pick(&[0, 2, 7, 9, 10, 98, 99, 100, 999, 12345])
        };
        let lazy_num = self.r.chance(8);
        let mut out = vec![];
        let count = 1 + self.r.below(if depth == 0 { 5 } else { 3 });
        for i in 0..count {
            if i > 0 && (self.s.loose || self.r.chance(3)) {
                out.push(String::new());
            }
            let marker = if ordered {
                let d = if self.s.messy && self.r.chance(15) {
                    *self.r.pick(&[".", ")"])
                } else {
                    self.s.delim
                };
                let m = format!("{num}{d}");
                if !lazy_num {
                    num += 1;
                }
                m
            } else if self.s.messy && self.r.chance(15) {
                self.r.pick(&["-", "*", "+"]).to_string()
            } else {
                self.s.bullet.to_string()
            };
            let spaces = if self.r.chance(self.s.odd / 4) {
                2 + self.r.below(3)
            } else {
                1
            };
            let width = marker.len() + spaces;
            let empty = i > 0 && self.r.chance(3);
            let mut line = marker.clone();
            if !empty {
                line.push_str(&" ".repeat(spaces));
                if !ordered && (todo || self.r.chance(3)) {
                    line.push_str(self.r.pick(&["[ ] ", "[x] ", "[ ] ", "[X] "]));
                }
                line.push_str(&self.inline());
                if self.r.chance(self.s.odd / 6) {
                    let w = self.w();
                    line.push_str(&format!(" ^{w}"));
                }
                if self.r.chance(self.s.odd / 8) {
                    line.push_str(self.r.pick(&["  ", "\\", "<br>"]));
                    let t = self.inline();
                    out.push(line);
                    line = format!("{}{t}", " ".repeat(width));
                }
            }
            out.push(line);
            let ci = self.child_indent(width);
            if !empty && self.r.chance(self.s.odd / 4) {
                // lazy line
                let t = self.inline();
                out.push(t);
            }
            if !empty && self.r.chance(14) {
                let held: Vec<String> = match self.r.below(8) {
                    0 | 1 => vec![String::new(), self.inline()],
                    2 => {
                        let w = self.w();
                        let v = self.w();
                        vec!["```".into(), w, format!("  {v}"), "```".into()]
                    }
                    3 => vec![
                        format!("> {}", self.inline()),
                        format!("> - {}", self.inline()),
                        format!("> - {}", self.inline()),
                    ],
                    4 => {
                        let (a, b, c, d) = (self.w(), self.w(), self.w(), self.w());
                        vec![
                            String::new(),
                            format!("| {a} | {b} |"),
                            "|---|---|".into(),
                            format!("| {c} | {d} |"),
                        ]
                    }
                    5 => {
                        let w = self.w();
                        vec![format!("![{w}]({w}.png)")]
                    }
                    6 => vec![self.inline()],
                    _ => vec![
                        format!("> [!note] {}", self.inline()),
                        format!("> {}", self.inline()),
                    ],
                };
                for h in held {
                    out.push(if h.is_empty() { h } else { format!("{ci}{h}") });
                }
            }
            if depth < 3 && !empty && self.r.chance(if depth == 0 { 45 } else { 28 }) {
                let sub = self.list(depth + 1);
                // (only a list from 1 can follow an item's words without a gap)
                if sub.first().is_some_and(|l| {
                    l.starts_with(|c: char| c.is_ascii_digit())
                        && !l.starts_with("1.")
                        && !l.starts_with("1)")
                }) {
                    out.push(String::new());
                }
                out.extend(
                    sub.into_iter()
                        .map(|l| if l.is_empty() { l } else { format!("{ci}{l}") }),
                );
            }
        }
        out
    }
    fn quoted(&mut self, lines: Vec<String>) -> Vec<String> {
        let mark = if self.s.messy {
            *self.r.pick(&["> ", "> ", ">"])
        } else {
            "> "
        };
        let lazy = self.s.odd;
        lines
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                if l.is_empty() {
                    ">".to_string()
                } else if i > 0
                    && !l.starts_with([' ', '-', '*', '+', '>', '`', '|'])
                    && !l.starts_with(|c: char| c.is_ascii_digit())
                    && self.r.chance(lazy / 2)
                {
                    l
                } else {
                    format!("{mark}{l}")
                }
            })
            .collect()
    }
    fn body(&mut self) -> Vec<String> {
        match self.r.below(6) {
            0 => vec![self.inline()],
            1 => {
                let mut v = vec![self.inline()];
                v.push(String::new());
                v.extend(self.list(0));
                v
            }
            _ => self.list(0),
        }
    }
    fn block(&mut self) -> Vec<String> {
        match self.r.below(20) {
            0 | 1 => vec![self.inline()],
            2 => vec![format!(
                "{} {}",
                self.r.pick(&["#", "##", "###"]),
                self.inline()
            )],
            3 => {
                let l = self.body();
                self.quoted(l)
            }
            4 => {
                let kind = *self
                    .r
                    .pick(&["note", "tip", "warning", "note-", "note+", "TIP"]);
                let (k, fold) = kind.split_at(kind.len() - usize::from(kind.ends_with(['-', '+'])));
                let title = if self.r.chance(70) {
                    format!(" {}", self.inline())
                } else {
                    String::new()
                };
                let l = self.body();
                let mut v = vec![format!("> [!{k}]{fold}{title}")];
                v.extend(self.quoted(l));
                v
            }
            5 => {
                let mut v = vec!["> [!columns]".to_string()];
                for c in 0..2 {
                    if c == 1 {
                        v.push(">".into());
                    }
                    v.push("> > [!column]".into());
                    let l = self.body();
                    let q = self.quoted(l);
                    v.extend(q.into_iter().map(|l| format!("> {l}")));
                }
                v
            }
            6 => {
                let e = *self.r.pick(&["💡", "✅"]);
                let mut v = vec![format!("> {e} {}", self.inline())];
                if self.r.chance(60) {
                    let l = self.list(0);
                    v.extend(self.quoted(l));
                }
                v
            }
            7 => {
                let w = self.w();
                let v = self.w();
                vec!["```rust".into(), w, v, "```".into()]
            }
            8 => {
                let (a, b, c, d) = (self.w(), self.w(), self.w(), self.w());
                vec![
                    format!("| {a} | {b} |"),
                    "|---|---|".into(),
                    format!("| {c} | {d} |"),
                ]
            }
            9 if self.r.chance(self.s.odd) => match self.r.below(4) {
                0 => vec![format!("<!-- {} -->", self.w())],
                1 => {
                    let w = self.w();
                    vec![format!("[{w}]: https://e.example/{w}")]
                }
                2 => vec!["---".into()],
                _ => {
                    let w = self.w();
                    vec![format!("${w} + x$")]
                }
            },
            _ => self.list(0),
        }
    }
}

/// A note, and whether it is a "common" one (one style, nothing odd).
pub fn note(seed: u64) -> (String, bool, u32) {
    written(seed, false)
}

/// A note whose words hold characters that other apps read as markup.
pub fn marked(seed: u64) -> String {
    let (text, _, _) = written(seed, true);
    format!("{}\n\n[ref]: https://e.example/ref\n", text.trim_end())
}

fn written(seed: u64, marked: bool) -> (String, bool, u32) {
    let mut r = Rng::new(seed);
    let common = r.chance(45);
    let s = Style {
        eol: if common {
            u8::from(r.chance(20))
        } else {
            r.below(4) as u8
        },
        bullet: r.pick(&["-", "-", "*", "+"]),
        delim: if r.chance(80) { "." } else { ")" },
        indent: if common {
            *r.pick(&[0, 1, 3, 4])
        } else {
            r.below(5) as u8
        },
        messy: !common && r.chance(50),
        loose: r.chance(if common { 8 } else { 20 }),
        bom: !common && r.chance(12),
        no_final: r.chance(15),
        odd: if common { 4 } else { 30 },
        marked,
    };
    let mut g = G { r, s, n: 0 };
    let mut lines = vec![];
    if g.r.chance(12) {
        let w = g.w();
        lines.extend(["---".to_string(), format!("tags: [{w}]"), "---".to_string()]);
        if g.r.chance(50) {
            lines.push(String::new());
        }
    }
    let count = 1 + g.r.below(4);
    for i in 0..count {
        if i > 0 && (common || g.r.chance(85)) {
            lines.push(String::new());
        }
        let mut b = g.block();
        if g.r.chance(g.s.odd / 8) {
            let w = g.w();
            b.push(String::new());
            b.push(format!("^{w}"));
        }
        lines.extend(b);
    }
    let mut out = String::new();
    if g.s.bom {
        out.push('\u{feff}');
    }
    let last = lines.len().saturating_sub(1);
    for (i, l) in lines.iter().enumerate() {
        out.push_str(l);
        if i == last && g.s.no_final {
            break;
        }
        out.push_str(match g.s.eol {
            0 => "\n",
            1 => "\r\n",
            2 => "\r",
            _ => g.r.pick(&["\n", "\r\n", "\n"]),
        });
    }
    (out, common, g.n)
}

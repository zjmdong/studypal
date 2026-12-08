//! Spoken forms of written maths, physics and chemistry, in Chinese and English.
//!
//! Text-to-speech engines skip or garble LaTeX and most maths symbols, so every
//! formula is turned into the words a teacher would say before it is voiced.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}
use Lang::{En, Zh};

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Cmd(String),
    Ch(char),
    Open,
    Close,
    Sup,
    Sub,
    Amp,
    Break,
    Space,
}

fn superscript(c: char) -> Option<char> {
    Some(match c {
        '⁰' => '0',
        '¹' => '1',
        '²' => '2',
        '³' => '3',
        '⁴' => '4',
        '⁵' => '5',
        '⁶' => '6',
        '⁷' => '7',
        '⁸' => '8',
        '⁹' => '9',
        '⁺' => '+',
        '⁻' => '-',
        'ⁿ' => 'n',
        'ᵀ' => 'T',
        _ => return None,
    })
}
fn subscript(c: char) -> Option<char> {
    Some(match c {
        '₀'..='₉' => char::from(b'0' + (c as u32 - '₀' as u32) as u8),
        '₊' => '+',
        '₋' => '-',
        'ₙ' => 'n',
        'ᵢ' => 'i',
        'ₓ' => 'x',
        _ => return None,
    })
}

fn tokenize(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.peek().copied() {
                Some(n) if n.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while let Some(&n) = it.peek() {
                        if !n.is_ascii_alphabetic() {
                            break;
                        }
                        name.push(n);
                        it.next();
                    }
                    out.push(Tok::Cmd(name));
                }
                Some('\\') => {
                    it.next();
                    out.push(Tok::Break);
                }
                Some(n) => {
                    it.next();
                    out.push(Tok::Cmd(n.to_string()));
                }
                None => {}
            },
            '{' => out.push(Tok::Open),
            '}' => out.push(Tok::Close),
            '/' if it.peek() == Some(&'/') => {
                // AB // CD: parallel.
                it.next();
                out.push(Tok::Ch('∥'));
            }
            '^' => out.push(Tok::Sup),
            '_' => out.push(Tok::Sub),
            '&' => out.push(Tok::Amp),
            c if c.is_whitespace() => {
                if out.last() != Some(&Tok::Space) {
                    out.push(Tok::Space)
                }
            }
            c => {
                for (map, mark) in [
                    (superscript as fn(char) -> Option<char>, Tok::Sup),
                    (subscript, Tok::Sub),
                ] {
                    if let Some(v) = map(c) {
                        out.extend([mark, Tok::Open, Tok::Ch(v)]);
                        while let Some(v) = it.peek().copied().and_then(map) {
                            out.push(Tok::Ch(v));
                            it.next();
                        }
                        out.push(Tok::Close);
                        break;
                    }
                }
                if superscript(c).is_none() && subscript(c).is_none() {
                    out.push(Tok::Ch(c))
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Delim {
    Brace,
    Paren,
    Bracket,
    Abs,
    Norm,
    Floor,
    Ceil,
    Angle,
    Set,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Accent {
    Vector,
    Hat,
    Bar,
    Tilde,
    Dot,
    DoubleDot,
    Arc,
    Plain,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Big {
    Sum,
    Prod,
    Int,
    Int2,
    Int3,
    Oint,
    Lim,
    Union,
    Intersection,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Env {
    Matrix,
    Determinant,
    Cases,
    Lines,
}

#[derive(Clone, Debug)]
enum Atom {
    Num(String),
    Letter(String),
    Word(String),
    Text(String),
    Raw(String),
    Op(&'static str),
    Func(String),
    Group(Delim, Vec<Item>),
    Frac(Vec<Item>, Vec<Item>),
    Root(Option<Vec<Item>>, Vec<Item>),
    Accent(Accent, Vec<Item>),
    Big(Big),
    Binom(Vec<Item>, Vec<Item>),
    Rows(Env, Vec<Vec<Vec<Item>>>),
    Chem(String),
    Space,
}
#[derive(Clone, Debug)]
struct Item {
    atom: Atom,
    sub: Option<Vec<Item>>,
    sup: Option<Vec<Item>>,
    primes: u8,
}
impl Item {
    fn new(atom: Atom) -> Self {
        Self {
            atom,
            sub: None,
            sup: None,
            primes: 0,
        }
    }
    fn op(&self) -> Option<&'static str> {
        match self.atom {
            Atom::Op(k) => Some(k),
            _ => None,
        }
    }
    fn plain(&self) -> bool {
        self.sub.is_none() && self.sup.is_none() && self.primes == 0
    }
}

#[derive(Clone, PartialEq)]
enum Stop {
    End,
    Close,
    Char(char),
    Cmd(&'static str),
    Right,
    Cell,
}
#[derive(PartialEq)]
enum Ended {
    Stop,
    End,
    Amp,
    Break,
}

const FUNCS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "arccot", "sinh",
    "cosh", "tanh", "coth", "log", "ln", "lg", "exp", "max", "min", "sup", "inf", "gcd", "lcm",
    "det", "dim", "ker", "deg", "arg", "Pr", "Re", "Im", "sgn", "mod", "rank", "tr",
];

// Relations, operators and symbols, by LaTeX command or character.
fn symbol(name: &str) -> Option<Atom> {
    let op = |k: &'static str| Some(Atom::Op(k));
    match name {
        "+" => op("plus"),
        "-" | "−" | "–" => op("minus"),
        "pm" | "±" => op("pm"),
        "mp" | "∓" => op("mp"),
        "times" | "×" | "*" | "ast" | "∗" => op("times"),
        "cdot" | "·" | "⋅" | "•" | "bullet" => op("cdot"),
        "div" | "÷" => op("div"),
        "/" | "∕" | "⁄" => op("slash"),
        "=" => op("eq"),
        "ne" | "neq" | "≠" => op("ne"),
        "<" | "lt" => op("lt"),
        ">" | "gt" => op("gt"),
        "le" | "leq" | "leqslant" | "≤" | "⩽" => op("le"),
        "ge" | "geq" | "geqslant" | "≥" | "⩾" => op("ge"),
        "ll" | "≪" => op("ll"),
        "gg" | "≫" => op("gg"),
        "approx" | "≈" | "simeq" | "≃" | "fallingdotseq" | "≒" => op("approx"),
        "equiv" | "≡" => op("equiv"),
        "propto" | "∝" => op("propto"),
        "sim" | "∼" | "∽" => op("sim"),
        "~" | "～" => op("tilde"),
        "cong" | "≅" => op("cong"),
        "coloneqq" | "≔" => op("define"),
        "to" | "rightarrow" | "→" | "longrightarrow" | "⟶" => op("to"),
        "Rightarrow" | "implies" | "⇒" | "Longrightarrow" | "⟹" => op("implies"),
        "Leftarrow" | "impliedby" | "⇐" => op("impliedby"),
        "Leftrightarrow" | "iff" | "⇔" | "Longleftrightarrow" | "⟺" => op("iff"),
        "leftrightarrow" | "↔" => op("both"),
        "leftarrow" | "gets" | "←" => op("from"),
        "mapsto" | "↦" => op("mapsto"),
        "uparrow" | "↑" => op("up"),
        "downarrow" | "↓" => op("down"),
        "rightleftharpoons" | "⇌" => op("equilibrium"),
        "in" | "∈" => op("in"),
        "notin" | "∉" => op("notin"),
        "ni" | "∋" => op("ni"),
        "subset" | "⊂" | "subsetneq" | "⊊" => op("subset"),
        "subseteq" | "⊆" => op("subseteq"),
        "supset" | "⊃" | "supsetneq" | "⊋" => op("supset"),
        "supseteq" | "⊇" => op("supseteq"),
        "cup" | "∪" => op("cup"),
        "cap" | "∩" => op("cap"),
        "setminus" | "∖" => op("setminus"),
        "complement" | "∁" => op("complement"),
        "emptyset" | "varnothing" | "∅" => op("empty"),
        "forall" | "∀" => op("forall"),
        "exists" | "∃" => op("exists"),
        "nexists" | "∄" => op("nexists"),
        "neg" | "lnot" | "¬" => op("not"),
        "land" | "wedge" | "∧" => op("and"),
        "lor" | "vee" | "∨" => op("or"),
        "therefore" | "∴" => op("therefore"),
        "because" | "∵" => op("because"),
        "infty" | "∞" => op("infty"),
        "angle" | "∠" | "measuredangle" | "∡" => op("angle"),
        "triangle" | "△" | "bigtriangleup" | "vartriangle" => op("triangle"),
        "odot" | "⊙" => op("circle"),
        "square" | "□" | "Box" => op("square"),
        "parallel" | "∥" | "//" => op("parallel"),
        "perp" | "⊥" | "bot" => op("perp"),
        "circ" | "°" | "degree" => op("degree"),
        "℃" => op("celsius"),
        "℉" => op("fahrenheit"),
        "%" => op("percent"),
        "‰" => op("permille"),
        "partial" | "∂" => op("partial"),
        "nabla" | "∇" => op("nabla"),
        "mid" | "vert" => op("mid"),
        "colon" | ":" | "：" => op("colon"),
        "," | "，" => op("comma"),
        ";" | "；" => op("semicolon"),
        "ldots" | "cdots" | "dots" | "dotsc" | "dotsb" | "…" | "⋯" | "vdots" | "ddots" => {
            op("dots")
        }
        "!" => op("fact"),
        "oplus" | "⊕" => op("oplus"),
        "otimes" | "⊗" => op("otimes"),
        "star" | "⋆" | "★" => op("star"),
        "dagger" | "†" => op("dagger"),
        "hbar" | "ħ" => Some(Atom::Letter("hbar".into())),
        "ell" | "ℓ" => Some(Atom::Letter("l".into())),
        "imath" => Some(Atom::Letter("i".into())),
        "N" | "ℕ" => op("naturals"),
        "Z" | "ℤ" => op("integers"),
        "Q" | "ℚ" => op("rationals"),
        "R" | "ℝ" => op("reals"),
        "C" | "ℂ" => op("complexes"),
        _ => greek(name).map(|g| Atom::Letter(g.into())),
    }
}

fn greek(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" | "α" => "alpha",
        "beta" | "β" => "beta",
        "gamma" | "γ" | "Gamma" | "Γ" => "gamma",
        "delta" | "δ" | "Delta" | "Δ" => "delta",
        "epsilon" | "varepsilon" | "ε" | "ϵ" => "epsilon",
        "zeta" | "ζ" => "zeta",
        "eta" | "η" => "eta",
        "theta" | "vartheta" | "θ" | "ϑ" | "Theta" | "Θ" => "theta",
        "iota" | "ι" => "iota",
        "kappa" | "κ" => "kappa",
        "lambda" | "λ" | "Lambda" | "Λ" => "lambda",
        "mu" | "μ" | "µ" => "mu",
        "nu" | "ν" => "nu",
        "xi" | "ξ" | "Xi" | "Ξ" => "xi",
        "omicron" | "ο" => "omicron",
        "pi" | "π" | "Pi" | "Π" | "varpi" => "pi",
        "rho" | "ρ" | "varrho" => "rho",
        "sigma" | "σ" | "varsigma" | "ς" | "Sigma" => "sigma",
        "tau" | "τ" => "tau",
        "upsilon" | "υ" | "Upsilon" => "upsilon",
        "phi" | "varphi" | "φ" | "ϕ" | "Phi" | "Φ" => "phi",
        "chi" | "χ" => "chi",
        "psi" | "ψ" | "Psi" | "Ψ" => "psi",
        "omega" | "ω" => "omega",
        // Capital omega is also the ohm.
        "Omega" | "Ω" => "Omega",
        _ => return None,
    })
}

fn greek_word(name: &str, lang: Lang) -> Option<&'static str> {
    let zh = match name {
        "alpha" => "阿尔法",
        "beta" => "贝塔",
        "gamma" => "伽马",
        "delta" => "德尔塔",
        "epsilon" => "艾普西隆",
        "zeta" => "泽塔",
        "eta" => "伊塔",
        "theta" => "西塔",
        "iota" => "约塔",
        "kappa" => "卡帕",
        "lambda" => "兰姆达",
        "mu" => "缪",
        "nu" => "纽",
        "xi" => "克西",
        "omicron" => "奥米克戎",
        "pi" => "派",
        "rho" => "柔",
        "sigma" => "西格玛",
        "tau" => "陶",
        "upsilon" => "宇普西隆",
        "phi" => "斐",
        "chi" => "卡伊",
        "psi" => "普西",
        "omega" | "Omega" => "欧米伽",
        "hbar" => "h拔",
        _ => return None,
    };
    Some(match lang {
        Zh => zh,
        En if name == "hbar" => "h bar",
        En if name == "Omega" => "omega",
        En => greek(name)?,
    })
}

fn op_word(key: &str, lang: Lang) -> &'static str {
    let (zh, en) = match key {
        "plus" => ("加", "plus"),
        "minus" => ("减", "minus"),
        "neg" => ("负", "negative"),
        "pm" => ("正负", "plus or minus"),
        "mp" => ("负正", "minus or plus"),
        "times" | "cdot" => ("乘", "times"),
        "div" | "slash" => ("除以", "divided by"),
        "eq" => ("等于", "equals"),
        "ne" => ("不等于", "is not equal to"),
        "lt" => ("小于", "is less than"),
        "gt" => ("大于", "is greater than"),
        "le" => ("小于等于", "is less than or equal to"),
        "ge" => ("大于等于", "is greater than or equal to"),
        "ll" => ("远小于", "is much less than"),
        "gg" => ("远大于", "is much greater than"),
        "approx" => ("约等于", "is approximately equal to"),
        "equiv" => ("恒等于", "is equivalent to"),
        "propto" => ("正比于", "is proportional to"),
        "sim" => ("相似于", "is similar to"),
        "follows" => ("服从", "follows"),
        "tilde" => ("到", "to"),
        "cong" => ("全等于", "is congruent to"),
        "define" => ("定义为", "is defined as"),
        "to" => ("到", "to"),
        "tends" => ("趋近于", "approaches"),
        "implies" => ("推出", "implies"),
        "impliedby" => ("由右边推出", "is implied by"),
        "iff" => ("等价于", "if and only if"),
        "both" => ("双向箭头", "both ways"),
        "from" => ("左箭头", "from"),
        "mapsto" => ("映射到", "maps to"),
        "up" => ("向上", "up"),
        "down" => ("向下", "down"),
        "equilibrium" => ("可逆", "is in equilibrium with"),
        "in" => ("属于", "is in"),
        "notin" => ("不属于", "is not in"),
        "ni" => ("包含元素", "contains"),
        "subset" => ("真包含于", "is a proper subset of"),
        "subseteq" => ("包含于", "is a subset of"),
        "supset" => ("真包含", "is a proper superset of"),
        "supseteq" => ("包含", "is a superset of"),
        "cup" => ("并", "union"),
        "cap" => ("交", "intersect"),
        "setminus" => ("差", "minus"),
        "complement" => ("补集", "the complement of"),
        "empty" => ("空集", "the empty set"),
        "forall" => ("任意", "for all"),
        "exists" => ("存在", "there exists"),
        "nexists" => ("不存在", "there does not exist"),
        "not" => ("非", "not"),
        "and" => ("且", "and"),
        "or" => ("或", "or"),
        "therefore" => ("所以", "therefore"),
        "because" => ("因为", "because"),
        "infty" => ("无穷大", "infinity"),
        "angle" => ("角", "angle"),
        "triangle" => ("三角形", "triangle"),
        "circle" => ("圆", "circle"),
        "square" => ("正方形", "square"),
        "parallel" => ("平行于", "is parallel to"),
        "perp" => ("垂直于", "is perpendicular to"),
        "degree" => ("度", "degrees"),
        "celsius" => ("摄氏度", "degrees Celsius"),
        "fahrenheit" => ("华氏度", "degrees Fahrenheit"),
        "percent" => ("百分号", "percent"),
        "permille" => ("千分号", "per mille"),
        "partial" => ("偏", "partial"),
        "nabla" => ("nabla", "del"),
        "mid" => ("满足", "such that"),
        "given" => ("在下列条件下", "given"),
        "colon" => ("：", ":"),
        "comma" => ("，", ","),
        "semicolon" => ("；", ";"),
        "dots" => ("，一直到，", ", and so on up to,"),
        "oplus" => ("直和", "direct sum"),
        "otimes" => ("张量积", "tensor product"),
        "star" => ("星", "star"),
        "dagger" => ("的共轭转置", "dagger"),
        "naturals" => ("自然数集", "the natural numbers"),
        "integers" => ("整数集", "the integers"),
        "rationals" => ("有理数集", "the rational numbers"),
        "reals" => ("实数集", "the real numbers"),
        "complexes" => ("复数集", "the complex numbers"),
        "fact" => ("的阶乘", "factorial"),
        _ => ("", ""),
    };
    if lang == Zh {
        zh
    } else {
        en
    }
}

fn relation(key: &str) -> bool {
    matches!(
        key,
        "eq" | "ne"
            | "lt"
            | "gt"
            | "le"
            | "ge"
            | "ll"
            | "gg"
            | "approx"
            | "equiv"
            | "propto"
            | "sim"
            | "cong"
            | "define"
            | "implies"
            | "impliedby"
            | "iff"
            | "in"
            | "notin"
            | "subset"
            | "subseteq"
            | "supset"
            | "supseteq"
            | "comma"
            | "semicolon"
            | "colon"
            | "therefore"
            | "because"
    )
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    plain: bool,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }
    fn skip_space(&mut self) {
        while self.peek() == Some(&Tok::Space) {
            self.pos += 1;
        }
    }
    fn at_stop(&self, stop: &Stop) -> bool {
        match (stop, self.peek()) {
            (Stop::Close, Some(Tok::Close)) => true,
            (Stop::Char(c), Some(Tok::Ch(d))) => c == d,
            (Stop::Cmd(n), Some(Tok::Cmd(m))) => n == m,
            (Stop::Right, Some(Tok::Cmd(m))) => m == "right",
            (Stop::Cell, Some(Tok::Cmd(m))) => m == "end",
            _ => false,
        }
    }
    /// Whether `target` comes before the current group closes.
    fn ahead(&self, target: char, stop: &Stop) -> bool {
        let mut depth = 0i32;
        for t in &self.toks[self.pos..] {
            match t {
                Tok::Open => depth += 1,
                Tok::Close if depth == 0 => return false,
                Tok::Close => depth -= 1,
                Tok::Ch(c) if depth == 0 && *c == target => return true,
                Tok::Ch(c) if depth == 0 && matches!(stop, Stop::Char(s) if s == c) => {
                    return false
                }
                _ => {}
            }
        }
        false
    }

    fn seq(&mut self, stop: Stop) -> (Vec<Item>, Ended) {
        let mut items: Vec<Item> = Vec::new();
        loop {
            let Some(tok) = self.peek().cloned() else {
                return (items, Ended::End);
            };
            if self.at_stop(&stop) {
                self.pos += 1;
                if stop == Stop::Right {
                    self.delimiter();
                }
                if stop == Stop::Cell {
                    self.text_arg();
                }
                return (items, Ended::Stop);
            }
            match tok {
                Tok::Amp if stop == Stop::Cell => {
                    self.pos += 1;
                    return (items, Ended::Amp);
                }
                Tok::Break if stop == Stop::Cell => {
                    self.pos += 1;
                    return (items, Ended::Break);
                }
                Tok::Close | Tok::Amp | Tok::Break => {
                    self.pos += 1;
                    if tok == Tok::Close && self.depth > 0 && stop == Stop::Close {
                        return (items, Ended::Stop);
                    }
                    if tok == Tok::Break {
                        items.push(Item::new(Atom::Op("semicolon")));
                    }
                    continue;
                }
                Tok::Space => {
                    self.pos += 1;
                    if !matches!(items.last().map(|i| &i.atom), Some(Atom::Space) | None) {
                        items.push(Item::new(Atom::Space));
                    }
                    continue;
                }
                Tok::Ch('|') if stop != Stop::Char('|') => {
                    self.pos += 1;
                    if self.ahead('|', &stop) {
                        let (inner, _) = self.nested(Stop::Char('|'));
                        self.push(&mut items, Atom::Group(Delim::Abs, inner));
                    } else {
                        items.push(Item::new(Atom::Op("mid")));
                    }
                    continue;
                }
                _ => {}
            }
            match self.atom() {
                // Spacing never takes scripts: in `100\,^\circ` the degree has no base.
                Some(Atom::Space) => items.push(Item::new(Atom::Space)),
                Some(atom) => self.push(&mut items, atom),
                None => {}
            }
        }
    }

    fn nested(&mut self, stop: Stop) -> (Vec<Item>, Ended) {
        self.depth += 1;
        let r = self.seq(stop);
        self.depth -= 1;
        r
    }

    fn push(&mut self, items: &mut Vec<Item>, atom: Atom) {
        let mut item = Item::new(atom);
        loop {
            match self.peek() {
                Some(Tok::Sup) => {
                    self.pos += 1;
                    let arg = self.script();
                    if arg.len() == 1 && matches!(arg[0].op(), Some("degree")) {
                        item.sup = Some(arg);
                    } else if arg
                        .iter()
                        .all(|i| matches!(i.atom, Atom::Letter(ref l) if l == "prime"))
                    {
                        item.primes += arg.len() as u8;
                    } else {
                        item.sup = Some(arg);
                    }
                }
                Some(Tok::Sub) => {
                    self.pos += 1;
                    item.sub = Some(self.script());
                }
                Some(Tok::Ch('\'')) | Some(Tok::Ch('′')) => {
                    // An apostrophe inside an English word is not a prime.
                    if self.plain
                        && matches!(self.toks.get(self.pos + 1), Some(Tok::Ch(c)) if c.is_alphabetic())
                    {
                        break;
                    }
                    self.pos += 1;
                    item.primes += 1;
                }
                Some(Tok::Ch('″')) => {
                    self.pos += 1;
                    item.primes += 2;
                }
                Some(Tok::Cmd(c)) if c == "prime" => {
                    self.pos += 1;
                    item.primes += 1;
                }
                _ => break,
            }
        }
        items.push(item);
    }

    /// The argument of ^ or _: a group, or one token. In plain text a whole
    /// number, a signed number or a bracket counts as one argument.
    fn script(&mut self) -> Vec<Item> {
        self.skip_space();
        match self.peek().cloned() {
            Some(Tok::Open) => {
                self.pos += 1;
                self.nested(Stop::Close).0
            }
            Some(Tok::Ch('(')) if self.plain => {
                self.pos += 1;
                self.nested(Stop::Char(')')).0
            }
            Some(Tok::Ch(c)) if self.plain && (c == '-' || c == '−' || c.is_ascii_digit()) => {
                let mut items = Vec::new();
                if !c.is_ascii_digit() {
                    self.pos += 1;
                    items.push(Item::new(Atom::Op("minus")));
                }
                if let Some(atom) = self.atom() {
                    items.push(Item::new(atom));
                }
                items
            }
            Some(Tok::Ch(c)) if c.is_ascii_digit() => {
                self.pos += 1;
                vec![Item::new(Atom::Num(c.to_string()))]
            }
            Some(Tok::Ch('\'')) | Some(Tok::Ch('′')) => {
                self.pos += 1;
                vec![Item::new(Atom::Letter("prime".into()))]
            }
            Some(Tok::Cmd(c)) if c == "prime" => {
                self.pos += 1;
                vec![Item::new(Atom::Letter("prime".into()))]
            }
            Some(_) => self.atom().map(Item::new).into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// One required argument: a braced group or a single token.
    fn arg(&mut self) -> Vec<Item> {
        self.skip_space();
        match self.peek() {
            Some(Tok::Open) => {
                self.pos += 1;
                self.nested(Stop::Close).0
            }
            Some(Tok::Ch(c)) if c.is_ascii_digit() => {
                let c = *c;
                self.pos += 1;
                vec![Item::new(Atom::Num(c.to_string()))]
            }
            Some(_) => {
                let mut items = Vec::new();
                if let Some(atom) = self.atom() {
                    self.push(&mut items, atom);
                }
                items
            }
            None => Vec::new(),
        }
    }

    fn text_arg(&mut self) -> String {
        self.skip_space();
        if self.peek() != Some(&Tok::Open) {
            return match self.next() {
                Some(Tok::Ch(c)) => c.to_string(),
                _ => String::new(),
            };
        }
        self.pos += 1;
        let mut depth = 0;
        let mut text = String::new();
        while let Some(t) = self.next() {
            match t {
                Tok::Open => depth += 1,
                Tok::Close if depth == 0 => break,
                Tok::Close => depth -= 1,
                Tok::Ch(c) => text.push(c),
                Tok::Space => text.push(' '),
                Tok::Sup => text.push('^'),
                Tok::Sub => text.push('_'),
                Tok::Cmd(c) if c.len() == 1 && !c.chars().all(|c| c.is_ascii_alphabetic()) => text
                    .push_str(if matches!(c.as_str(), "," | ";" | ":" | "!" | " ") {
                        " "
                    } else {
                        &c
                    }),
                Tok::Cmd(c) => {
                    text.push('\\');
                    text.push_str(&c);
                    text.push(' ');
                }
                Tok::Amp | Tok::Break => text.push(' '),
            }
        }
        text
    }

    fn delimiter(&mut self) -> Option<Delim> {
        self.skip_space();
        let d = match self.next()? {
            Tok::Ch('(') | Tok::Ch(')') => Delim::Paren,
            Tok::Ch('[') | Tok::Ch(']') => Delim::Bracket,
            Tok::Ch('|') => Delim::Abs,
            Tok::Ch('.') => Delim::Brace,
            Tok::Cmd(c) => match c.as_str() {
                "{" | "}" | "lbrace" | "rbrace" => Delim::Set,
                "|" | "Vert" | "lVert" | "rVert" => Delim::Norm,
                "vert" | "lvert" | "rvert" => Delim::Abs,
                "langle" | "rangle" => Delim::Angle,
                "lfloor" | "rfloor" => Delim::Floor,
                "lceil" | "rceil" => Delim::Ceil,
                _ => Delim::Paren,
            },
            _ => Delim::Paren,
        };
        Some(d)
    }

    fn atom(&mut self) -> Option<Atom> {
        let tok = self.next()?;
        match tok {
            Tok::Open => Some(Atom::Group(Delim::Brace, self.nested(Stop::Close).0)),
            Tok::Ch(c) => self.char_atom(c),
            Tok::Cmd(name) => self.command(&name),
            Tok::Sup | Tok::Sub => {
                // A script with no base, such as ^{14}C.
                let arg = self.script();
                if matches!(arg.as_slice(), [x] if x.op() == Some("degree")) {
                    return Some(Atom::Op("degree"));
                }
                Some(Atom::Group(Delim::Brace, arg))
            }
            _ => None,
        }
    }

    fn char_atom(&mut self, c: char) -> Option<Atom> {
        if c.is_ascii_digit()
            || (c == '.' && matches!(self.peek(), Some(Tok::Ch(d)) if d.is_ascii_digit()))
        {
            let mut n = c.to_string();
            while let Some(Tok::Ch(d)) = self.peek() {
                let d = *d;
                let digit_follows =
                    matches!(self.toks.get(self.pos + 1), Some(Tok::Ch(e)) if e.is_ascii_digit());
                if d.is_ascii_digit() || (d == '.' && digit_follows) {
                    n.push(d);
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return Some(Atom::Num(n));
        }
        if c.is_ascii_alphabetic() {
            let word_mode = self.plain && self.depth == 0;
            let mut word = c.to_string();
            while let Some(Tok::Ch(d)) = self.peek() {
                let d = *d;
                // isn't, it's: an apostrophe inside an English word.
                if word_mode
                    && d == '\''
                    && matches!(self.toks.get(self.pos + 1), Some(Tok::Ch(e)) if e.is_ascii_alphabetic())
                {
                    word.push(d);
                    self.pos += 1;
                    continue;
                }
                if !d.is_ascii_alphabetic() {
                    break;
                }
                if !word_mode && !FUNCS.iter().any(|f| f.starts_with(&format!("{word}{d}"))) {
                    break;
                }
                word.push(d);
                self.pos += 1;
            }
            if !word_mode && word.len() > 1 && !FUNCS.contains(&word.as_str()) {
                // Letters in maths are separate variables.
                self.pos -= word.len() - 1;
                word.truncate(1);
            }
            return Some(if word.len() == 1 {
                Atom::Letter(word)
            } else if FUNCS.contains(&word.as_str()) {
                Atom::Func(word)
            } else {
                Atom::Word(word)
            });
        }
        match c {
            '(' => Some(Atom::Group(Delim::Paren, self.nested(Stop::Char(')')).0)),
            '[' => Some(Atom::Group(Delim::Bracket, self.nested(Stop::Char(']')).0)),
            '‖' => Some(Atom::Group(Delim::Norm, self.nested(Stop::Char('‖')).0)),
            '⌊' => Some(Atom::Group(Delim::Floor, self.nested(Stop::Char('⌋')).0)),
            '⌈' => Some(Atom::Group(Delim::Ceil, self.nested(Stop::Char('⌉')).0)),
            '⟨' => Some(Atom::Group(Delim::Angle, self.nested(Stop::Char('⟩')).0)),
            ')' | ']' | '⌋' | '⌉' | '⟩' => None,
            '√' | '∛' | '∜' => {
                let index = match c {
                    '∛' => Some(vec![Item::new(Atom::Num("3".into()))]),
                    '∜' => Some(vec![Item::new(Atom::Num("4".into()))]),
                    _ => None,
                };
                self.skip_space();
                let body = match self.peek() {
                    Some(Tok::Ch('(')) => {
                        self.pos += 1;
                        self.nested(Stop::Char(')')).0
                    }
                    _ => self.arg(),
                };
                Some(Atom::Root(index, body))
            }
            '∑' => Some(Atom::Big(Big::Sum)),
            '∏' => Some(Atom::Big(Big::Prod)),
            '∫' => Some(Atom::Big(Big::Int)),
            '∬' => Some(Atom::Big(Big::Int2)),
            '∭' => Some(Atom::Big(Big::Int3)),
            '∮' => Some(Atom::Big(Big::Oint)),
            '⌒' => Some(Atom::Op("arc")),
            '-' if self.plain
                && matches!(self.toks.get(self.pos.wrapping_sub(2)), Some(Tok::Ch(a)) if a.is_alphabetic())
                && matches!(self.peek(), Some(Tok::Ch(b)) if b.is_alphabetic()) =>
            {
                // A hyphen inside a word.
                Some(Atom::Raw("-".into()))
            }
            '.' | '?' | '!' | '"' | '“' | '”' | '。' | '？' | '！' | '、'
                if c != '!' || !self.factorial_context() =>
            {
                Some(Atom::Raw(c.to_string()))
            }
            _ => symbol(&c.to_string()).or_else(|| {
                let mut run = c.to_string();
                while let Some(Tok::Ch(d)) = self.peek() {
                    if d.is_ascii()
                        || symbol(&d.to_string()).is_some()
                        || superscript(*d).is_some()
                        || subscript(*d).is_some()
                        || "‖⌊⌈⟨√∛∜∑∏∫∬∭∮⌒".contains(*d)
                    {
                        break;
                    }
                    run.push(*d);
                    self.pos += 1;
                }
                Some(Atom::Raw(run))
            }),
        }
    }

    fn factorial_context(&self) -> bool {
        // `!` right after a number, a letter or a bracket, not followed by a letter.
        let before = self.toks.get(self.pos.wrapping_sub(2));
        let after = self.peek();
        matches!(before, Some(Tok::Ch(c)) if c.is_ascii_alphanumeric() || *c == ')')
            && !matches!(after, Some(Tok::Ch(c)) if c.is_alphabetic())
    }

    fn command(&mut self, name: &str) -> Option<Atom> {
        Some(match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let n = self.arg();
                let d = self.arg();
                Atom::Frac(n, d)
            }
            "sqrt" => {
                self.skip_space();
                let index = if self.peek() == Some(&Tok::Ch('[')) {
                    self.pos += 1;
                    Some(self.nested(Stop::Char(']')).0)
                } else {
                    None
                };
                Atom::Root(index, self.arg())
            }
            "binom" | "dbinom" | "tbinom" | "choose" => {
                let n = self.arg();
                let k = self.arg();
                Atom::Binom(n, k)
            }
            "text" | "textrm" | "textbf" | "textit" | "textnormal" | "textsf" | "texttt"
            | "textup" | "mbox" | "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt"
            | "operatorname" | "rm" => {
                let text = self.text_arg();
                let text = text.trim().to_owned();
                if FUNCS.contains(&text.as_str()) {
                    Atom::Func(text)
                } else {
                    Atom::Text(text)
                }
            }
            "boldsymbol" | "bm" | "mathcal" | "mathscr" | "mathfrak" | "pmb" => {
                Atom::Group(Delim::Brace, self.arg())
            }
            "mathbb" => {
                let t = self.text_arg();
                symbol(t.trim()).unwrap_or(Atom::Letter(t))
            }
            "ce" | "pu" => {
                let t = self.text_arg();
                if name == "pu" {
                    Atom::Text(t)
                } else {
                    Atom::Chem(t)
                }
            }
            "vec" | "overrightarrow" | "overleftrightarrow" => {
                Atom::Accent(Accent::Vector, self.arg())
            }
            "hat" | "widehat" => Atom::Accent(Accent::Hat, self.arg()),
            "bar" | "overline" => Atom::Accent(Accent::Bar, self.arg()),
            "tilde" | "widetilde" => Atom::Accent(Accent::Tilde, self.arg()),
            "dot" => Atom::Accent(Accent::Dot, self.arg()),
            "ddot" => Atom::Accent(Accent::DoubleDot, self.arg()),
            "overarc" | "wideparen" | "overfrown" => Atom::Accent(Accent::Arc, self.arg()),
            "underline" | "boxed" | "cancel" | "bcancel" | "xcancel" | "phantom"
            | "displaystyle" | "textstyle" | "scriptstyle" | "color" | "textcolor" | "mathring"
            | "check" | "breve" | "acute" | "grave" => {
                if matches!(name, "color") {
                    self.text_arg();
                    return Some(Atom::Space);
                }
                if matches!(name, "textcolor") {
                    self.text_arg();
                }
                if matches!(name, "displaystyle" | "textstyle" | "scriptstyle") {
                    return Some(Atom::Space);
                }
                if name == "phantom" {
                    self.arg();
                    return Some(Atom::Space);
                }
                Atom::Accent(Accent::Plain, self.arg())
            }
            "overset" | "stackrel" | "underset" => {
                let over = self.arg();
                let base = self.arg();
                let arc = over.iter().any(|i| {
                    matches!(i.atom, Atom::Text(ref t) if t.contains("frown"))
                        || matches!(i.atom, Atom::Op("arc"))
                });
                if arc {
                    Atom::Accent(Accent::Arc, base)
                } else {
                    Atom::Group(Delim::Brace, base)
                }
            }
            "overbrace" | "underbrace" => Atom::Accent(Accent::Plain, self.arg()),
            "frown" => Atom::Op("arc"),
            "sum" => Atom::Big(Big::Sum),
            "prod" => Atom::Big(Big::Prod),
            "int" => Atom::Big(Big::Int),
            "iint" => Atom::Big(Big::Int2),
            "iiint" => Atom::Big(Big::Int3),
            "oint" => Atom::Big(Big::Oint),
            "lim" | "limsup" | "liminf" => Atom::Big(Big::Lim),
            "bigcup" => Atom::Big(Big::Union),
            "bigcap" => Atom::Big(Big::Intersection),
            "left" => {
                let d = self.delimiter().unwrap_or(Delim::Paren);
                Atom::Group(d, self.nested(Stop::Right).0)
            }
            "right" => {
                self.delimiter();
                Atom::Space
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" | "middle" | "limits" | "nolimits" | "quad" | "qquad"
            | "," | ";" | ":" | " " | "enspace" | "thinspace" | "medspace" | "thickspace"
            | "hspace" | "!" | "nonumber" | "notag" | "label" => {
                if matches!(name, "hspace" | "label") {
                    self.text_arg();
                }
                Atom::Space
            }
            "{" | "lbrace" => Atom::Group(Delim::Set, self.nested(Stop::Cmd("}")).0),
            "|" | "Vert" | "lVert" => {
                Atom::Group(Delim::Norm, self.nested(Stop::Cmd(name_static(name))).0)
            }
            "lvert" => Atom::Group(Delim::Abs, self.nested(Stop::Cmd("rvert")).0),
            "langle" => Atom::Group(Delim::Angle, self.nested(Stop::Cmd("rangle")).0),
            "lfloor" => Atom::Group(Delim::Floor, self.nested(Stop::Cmd("rfloor")).0),
            "lceil" => Atom::Group(Delim::Ceil, self.nested(Stop::Cmd("rceil")).0),
            "}" | "rbrace" | "rangle" | "rfloor" | "rceil" | "rvert" | "rVert" => Atom::Space,
            "%" => Atom::Op("percent"),
            "&" => Atom::Raw("&".into()),
            "#" | "$" | "_" => Atom::Raw(name.into()),
            "pmod" => {
                let m = self.arg();
                Atom::Group(Delim::Brace, {
                    let mut v = vec![Item::new(Atom::Func("mod".into()))];
                    v.extend(m);
                    v
                })
            }
            "bmod" => Atom::Func("mod".into()),
            "begin" => {
                let env = self.text_arg();
                if env.trim() == "array" {
                    self.text_arg();
                }
                let kind = match env.trim().trim_end_matches('*') {
                    "matrix" | "pmatrix" | "bmatrix" | "Bmatrix" | "smallmatrix" => Env::Matrix,
                    "vmatrix" | "Vmatrix" => Env::Determinant,
                    "cases" | "dcases" | "rcases" => Env::Cases,
                    _ => Env::Lines,
                };
                let mut rows = Vec::new();
                let mut row = Vec::new();
                loop {
                    let (cell, ended) = self.nested(Stop::Cell);
                    row.push(cell);
                    match ended {
                        Ended::Amp => {}
                        Ended::Break => rows.push(std::mem::take(&mut row)),
                        Ended::Stop | Ended::End => {
                            if row.iter().any(|c| !c.is_empty()) {
                                rows.push(row);
                            }
                            break;
                        }
                    }
                }
                Atom::Rows(kind, rows)
            }
            "end" => {
                self.text_arg();
                Atom::Space
            }
            n if FUNCS.contains(&n) => Atom::Func(n.into()),
            n => match symbol(n) {
                Some(atom) => atom,
                // Unknown commands are read by name rather than dropped.
                None => Atom::Text(n.into()),
            },
        })
    }
}

fn name_static(name: &str) -> &'static str {
    match name {
        "lVert" => "rVert",
        "Vert" => "Vert",
        _ => "|",
    }
}

#[derive(Clone, Copy)]
struct Cx {
    lang: Lang,
    lim: bool,
}

fn zh(cx: Cx) -> bool {
    cx.lang == Zh
}

/// Whether the items form one term (no operator at the top level).
fn simple(items: &[Item]) -> bool {
    let parts: Vec<_> = items
        .iter()
        .filter(|i| !matches!(i.atom, Atom::Space))
        .collect();
    parts.len() <= 1
        || (parts.len() == 2
            && matches!(parts[0].atom, Atom::Num(_))
            && matches!(parts[1].atom, Atom::Letter(_)))
        || parts
            .iter()
            .all(|i| matches!(i.atom, Atom::Letter(_) | Atom::Num(_)) && i.plain())
}

fn binary_ops(items: &[Item]) -> Vec<&'static str> {
    let mut ops = Vec::new();
    let mut seen_operand = false;
    for item in items.iter().filter(|i| !matches!(i.atom, Atom::Space)) {
        match item.op() {
            Some(op @ ("plus" | "minus" | "times" | "cdot" | "div" | "slash" | "pm"))
                if seen_operand =>
            {
                ops.push(op);
                seen_operand = false;
            }
            Some(_) => seen_operand = false,
            None => seen_operand = true,
        }
    }
    ops
}

fn number_is(items: &[Item], n: &str) -> bool {
    matches!(items, [Item { atom: Atom::Num(v), .. }] if v == n)
}

fn text_of(items: &[Item]) -> Option<String> {
    let mut s = String::new();
    for i in items {
        match &i.atom {
            Atom::Num(n) => s.push_str(n),
            Atom::Letter(l) if l.len() == 1 => s.push_str(l),
            Atom::Op("minus") => s.push('-'),
            Atom::Op("plus") => s.push('+'),
            _ => return None,
        }
        if !i.plain() {
            return None;
        }
    }
    Some(s)
}

fn speak_seq(items: &[Item], cx: Cx) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    let solid: Vec<usize> = (0..items.len())
        .filter(|&k| !matches!(items[k].atom, Atom::Space))
        .collect();
    let next_solid = |k: usize| solid.iter().copied().find(|&j| j > k);
    let prev_solid = |k: usize| solid.iter().copied().rev().find(|&j| j < k);
    while i < items.len() {
        let item = &items[i];
        match &item.atom {
            Atom::Space => {
                i += 1;
                continue;
            }
            Atom::Big(kind) => {
                let end = (i + 1..items.len())
                    .find(|&k| items[k].op().is_some_and(relation))
                    .unwrap_or(items.len());
                parts.push(big(*kind, item, &items[i + 1..end], cx));
                i = end;
                continue;
            }
            Atom::Func(name) => {
                if let Some(j) = next_solid(i) {
                    let arg = &items[j];
                    let starts_term = arg.op().is_none() || matches!(arg.op(), Some("minus"));
                    if starts_term {
                        let (text, used) = function(name, item, &items[j..], cx);
                        parts.push(text);
                        i = j + used;
                        continue;
                    }
                }
            }
            Atom::Letter(l)
                if l.len() == 1
                    && "fghFGHPEDVφψ".contains(l.as_str())
                    && matches!(
                        items.get(i + 1).map(|n| &n.atom),
                        Some(Atom::Group(Delim::Paren, _))
                    ) =>
            {
                let Atom::Group(_, inner) = &items[i + 1].atom else {
                    unreachable!()
                };
                parts.push(call(item, inner, cx));
                i += 2;
                continue;
            }
            Atom::Num(n) => {
                if let Some(j) = next_solid(i) {
                    match &items[j].atom {
                        Atom::Op("percent") => {
                            parts.push(if zh(cx) {
                                format!("百分之{n}")
                            } else {
                                format!("{n} percent")
                            });
                            i = j + 1;
                            continue;
                        }
                        Atom::Op("permille") => {
                            parts.push(if zh(cx) {
                                format!("千分之{n}")
                            } else {
                                format!("{n} per mille")
                            });
                            i = j + 1;
                            continue;
                        }
                        Atom::Text(t)
                            if matches!(t.as_str(), "C" | "F")
                                && item.sup.as_deref().is_some_and(
                                    |s| matches!(s, [x] if x.op() == Some("degree")),
                                ) =>
                        {
                            let scale = if t == "C" { "celsius" } else { "fahrenheit" };
                            parts.push(n.clone());
                            parts.push(op_word(scale, cx.lang).into());
                            i = j + 1;
                            continue;
                        }
                        Atom::Text(_) => {
                            // A unit may be split into pieces: \text{kW}\cdot\text{h}.
                            let mut unit = String::new();
                            let mut k = j;
                            let mut end = j;
                            while let Atom::Text(t) = &items[k].atom {
                                unit.push_str(t);
                                if let Some(sup) = items[k].sup.as_deref().and_then(text_of) {
                                    unit.push('^');
                                    unit.push_str(&sup);
                                }
                                end = k + 1;
                                match next_solid(k) {
                                    Some(c) if matches!(items[c].op(), Some("cdot" | "times")) => {
                                        match next_solid(c) {
                                            Some(t) if matches!(items[t].atom, Atom::Text(_)) => {
                                                unit.push('·');
                                                k = t;
                                            }
                                            _ => break,
                                        }
                                    }
                                    _ => break,
                                }
                            }
                            if let Some(spoken) = units(&unit, n == "1", cx.lang) {
                                parts.push(speak_item(item, cx));
                                parts.push(spoken);
                                i = end;
                                continue;
                            }
                        }
                        Atom::Letter(l) if l == "Omega" && item.plain() => {
                            parts.push(n.clone());
                            parts.push(if zh(cx) {
                                "欧".into()
                            } else if n == "1" {
                                "ohm".into()
                            } else {
                                "ohms".into()
                            });
                            i = j + 1;
                            continue;
                        }
                        Atom::Op("celsius") | Atom::Op("fahrenheit") | Atom::Op("degree")
                            if item.plain() =>
                        {
                            let mut word = items[j].op().unwrap();
                            let mut end = j + 1;
                            // 100 °C written as a degree sign and a letter.
                            if word == "degree" {
                                if let Some(k) = next_solid(j) {
                                    if let Atom::Text(t) | Atom::Letter(t) = &items[k].atom {
                                        if t == "C" || t == "F" {
                                            word = if t == "C" { "celsius" } else { "fahrenheit" };
                                            end = k + 1;
                                        }
                                    }
                                }
                            }
                            parts.push(n.clone());
                            parts.push(op_word(word, cx.lang).into());
                            i = end;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            Atom::Op(op) => {
                let prev = prev_solid(i).map(|k| &items[k]);
                let after_operand = prev.is_some_and(|p| {
                    p.op().is_none_or(|o| {
                        matches!(
                            o,
                            "fact"
                                | "percent"
                                | "degree"
                                | "infty"
                                | "empty"
                                | "naturals"
                                | "integers"
                                | "rationals"
                                | "reals"
                                | "complexes"
                                | "dots"
                        )
                    })
                });
                let word = match *op {
                    "minus" if !after_operand => "neg",
                    "plus" if !after_operand => {
                        // A leading plus sign, as in +∞.
                        if matches!(next_solid(i).map(|k| items[k].op()), Some(Some("infty"))) {
                            parts.push(if zh(cx) {
                                "正".into()
                            } else {
                                "positive".into()
                            });
                        }
                        i += 1;
                        continue;
                    }
                    "fact" => {
                        let word = op_word("fact", cx.lang);
                        match parts.last_mut() {
                            Some(last) if zh(cx) => last.push_str(word),
                            Some(last) => {
                                last.push(' ');
                                last.push_str(word);
                            }
                            None => parts.push(word.into()),
                        }
                        // k!(n-k)!
                        if items.get(i + 1).is_some_and(bracketed) {
                            parts.push(op_word("times", cx.lang).into());
                        }
                        i += 1;
                        continue;
                    }
                    "to" if cx.lim => "tends",
                    "tilde" => {
                        let between_numbers = prev.is_some_and(|p| matches!(p.atom, Atom::Num(_)))
                            && next_solid(i).is_some_and(|k| matches!(items[k].atom, Atom::Num(_)));
                        if between_numbers {
                            "tilde"
                        } else {
                            "sim"
                        }
                    }
                    "sim" => {
                        let distribution = next_solid(i).is_some_and(|k| matches!(&items[k].atom, Atom::Letter(l) if matches!(l.as_str(), "N" | "B" | "P" | "U" | "E" | "X" | "t")));
                        if distribution {
                            "follows"
                        } else {
                            "sim"
                        }
                    }
                    "mid" if cx.lim => "given",
                    "complement" => {
                        if let Some(sub) = &item.sub {
                            let set = speak_seq(sub, cx);
                            let rest = next_solid(i)
                                .map(|k| speak_item(&items[k], cx))
                                .unwrap_or_default();
                            parts.push(if zh(cx) {
                                format!("{rest}在{set}中的补集")
                            } else {
                                format!("the complement of {rest} in {set}")
                            });
                            i = next_solid(i).map_or(items.len(), |k| k + 1);
                            continue;
                        }
                        "complement"
                    }
                    other => other,
                };
                let mut text = op_word(word, cx.lang).to_owned();
                if let Some(sup) = &item.sup {
                    // ℕ*, ℝ⁺ and the like.
                    let s = speak_seq(sup, cx);
                    if word == "naturals"
                        && matches!(s.as_str(), "星" | "star" | "乘" | "times" | "加" | "plus")
                    {
                        text = if zh(cx) {
                            "正整数集".into()
                        } else {
                            "the positive integers".into()
                        };
                    } else if s == "加" || s == "plus" {
                        text = if zh(cx) {
                            format!("正{text}")
                        } else {
                            format!("the positive {}", text.trim_start_matches("the "))
                        };
                    } else {
                        text = speak_item(item, cx);
                    }
                }
                parts.push(text);
                i += 1;
                continue;
            }
            Atom::Group(Delim::Paren, inner) if item.plain() => {
                // x ∈ (0, +∞) is an open interval, not a point.
                let parts_in: Vec<_> = inner.split(|i| i.op() == Some("comma")).collect();
                let after_in =
                    prev_solid(i).is_some_and(|k| matches!(items[k].op(), Some("in" | "notin")));
                if after_in && parts_in.len() == 2 {
                    let (a, b) = (speak_seq(parts_in[0], cx), speak_seq(parts_in[1], cx));
                    parts.push(if zh(cx) {
                        format!("开区间{a}到{b}")
                    } else {
                        format!("the open interval from {a} to {b}")
                    });
                    i += 1;
                    continue;
                }
            }
            _ => {}
        }
        parts.push(speak_item(item, cx));
        if items
            .get(i + 1)
            .is_some_and(|next| implicit_times(item, next))
        {
            parts.push(op_word("times", cx.lang).into());
        }
        i += 1;
    }
    join(&parts, cx.lang)
}

fn bracketed(item: &Item) -> bool {
    matches!(&item.atom, Atom::Group(Delim::Paren | Delim::Bracket, inner)
        if !simple(inner) && !inner.iter().any(|i| i.op() == Some("comma")))
}
fn operand(item: &Item) -> bool {
    matches!(
        item.atom,
        Atom::Num(_)
            | Atom::Letter(_)
            | Atom::Group(..)
            | Atom::Frac(..)
            | Atom::Root(..)
            | Atom::Accent(..)
    )
}
/// Whether two neighbours are multiplied without a sign: 2(x+1), (n-1)d, (a+b)(a-b).
fn implicit_times(a: &Item, b: &Item) -> bool {
    // dx after an integrand is a differential, not a factor.
    let differential = matches!(&b.atom, Atom::Letter(l) if l == "d");
    operand(a) && operand(b) && (bracketed(a) || bracketed(b)) && !differential
}

fn join(parts: &[String], lang: Lang) -> String {
    let mut out = String::new();
    for p in parts.iter().filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            let punct = p.starts_with([',', '.', ';', ':', '?', '!']);
            // A coefficient and its variable stay together: 2x.
            let last_word = out.rsplit(' ').next().unwrap_or("");
            let coefficient = !last_word.is_empty()
                && last_word.chars().all(|c| c.is_ascii_digit() || c == '.')
                && p.chars().count() == 1
                && p.starts_with(|c: char| c.is_ascii_alphabetic());
            if !(lang == En && punct) && !coefficient {
                out.push(' ');
            }
        }
        out.push_str(p);
    }
    tidy_spaces(&out.replace(",,", ",").replace("，，", "，"))
}

fn cjk(c: char) -> bool {
    ('\u{2e80}'..='\u{9fff}').contains(&c)
        || ('\u{3000}'..='\u{303f}').contains(&c)
        || ('\u{ff00}'..='\u{ffef}').contains(&c)
}

/// Removes spaces next to Chinese text and collapses the rest.
fn tidy_spaces(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (k, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            let prev = out.chars().last();
            let next = chars[k + 1..].iter().copied().find(|c| !c.is_whitespace());
            let (Some(p), Some(n)) = (prev, next) else {
                continue;
            };
            if cjk(p) || cjk(n) || p.is_whitespace() {
                continue;
            }
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

fn speak_item(item: &Item, cx: Cx) -> String {
    let lang = cx.lang;
    // Textbook combinations and permutations: C_n^k, A_n^m.
    if let (Atom::Letter(l), Some(sub), Some(sup)) = (&item.atom, &item.sub, &item.sup) {
        if (l == "C" || l == "A") && simple(sub) && simple(sup) {
            let (n, k) = (speak_seq(sub, cx), speak_seq(sup, cx));
            return match (lang, l.as_str()) {
                (Zh, "C") => format!("从{n}个中取{k}个的组合数"),
                (Zh, _) => format!("从{n}个中取{k}个的排列数"),
                (En, "C") => format!("{n} choose {k}"),
                (En, _) => format!("the number of arrangements of {k} from {n}"),
            };
        }
    }
    let mut base = speak_atom(&item.atom, cx);
    let compound = match &item.atom {
        Atom::Group(Delim::Paren | Delim::Brace | Delim::Bracket, inner) => !simple(inner),
        Atom::Frac(..) => true,
        _ => false,
    };
    if item.primes > 0 {
        base = match (lang, item.primes) {
            (Zh, 1) => format!("{base}撇"),
            (Zh, 2) => format!("{base}两撇"),
            (Zh, n) => format!("{base}{n}撇"),
            (En, 1) => format!("{base} prime"),
            (En, 2) => format!("{base} double prime"),
            (En, n) => format!("{base} {n} primes"),
        };
    }
    if let Some(sub) = &item.sub {
        let s = speak_seq(sub, cx);
        let short = simple(sub) && !matches!(item.atom, Atom::Func(_));
        // H₂O, V₀: a capital with a number under it is read without "sub".
        let element = matches!(&item.atom, Atom::Letter(l) if l.chars().all(|c| c.is_ascii_uppercase()))
            && matches!(
                sub.as_slice(),
                [Item {
                    atom: Atom::Num(_),
                    ..
                }]
            );
        base = match lang {
            _ if element => format!("{base} {s}"),
            Zh if short => format!("{base} {s}"),
            Zh => format!("{base}下标{s}"),
            En if short => format!("{base} sub {s}"),
            En => format!("{base} sub {s},"),
        };
    }
    if let Some(sup) = &item.sup {
        base = power(&base, sup, compound, &item.atom, cx);
    }
    base
}

fn group_sum_word(inner: &[Item], lang: Lang) -> Option<&'static str> {
    let ops = binary_ops(inner);
    if ops.is_empty() {
        return None;
    }
    if ops.iter().all(|o| *o == "plus") {
        return Some(if lang == Zh { "的和" } else { "" });
    }
    if ops.iter().all(|o| *o == "minus") {
        return Some(if lang == Zh { "的差" } else { "" });
    }
    if ops.iter().all(|o| matches!(*o, "times" | "cdot")) {
        return Some(if lang == Zh { "的积" } else { "" });
    }
    None
}

fn power(base: &str, sup: &[Item], compound: bool, atom: &Atom, cx: Cx) -> String {
    let lang = cx.lang;
    let degree = sup.len() == 1 && matches!(sup[0].op(), Some("degree"));
    if degree {
        return format!("{base} {}", op_word("degree", lang));
    }
    let base = if compound {
        match (lang, atom) {
            (Zh, Atom::Group(_, inner)) => match group_sum_word(inner, Zh) {
                Some(w) => format!("{}{w}", speak_seq(inner, cx)),
                None => format!("括号{}括号", speak_seq(inner, cx)),
            },
            (Zh, _) => format!("括号{base}括号"),
            (En, Atom::Group(_, inner)) => format!("the quantity {},", speak_seq(inner, cx)),
            (En, _) => format!("the quantity {base},"),
        }
    } else {
        base.to_owned()
    };
    let transpose = matches!(sup, [Item { atom: Atom::Letter(l), .. }] if l == "T")
        && matches!(atom, Atom::Letter(b) if b.chars().all(|c| c.is_ascii_uppercase()));
    if transpose {
        return if lang == Zh {
            format!("{base}的转置")
        } else {
            format!("{base} transpose")
        };
    }
    if matches!(
        sup,
        [Item {
            atom: Atom::Op("star" | "times"),
            ..
        }]
    ) {
        return if lang == Zh {
            format!("{base}星")
        } else {
            format!("{base} star")
        };
    }
    if matches!(
        sup,
        [Item {
            atom: Atom::Op("plus"),
            ..
        }] | [Item {
            atom: Atom::Op("minus"),
            ..
        }]
    ) {
        let plus = matches!(sup[0].op(), Some("plus"));
        return match lang {
            Zh => format!("{base}{}", if plus { "正" } else { "负" }),
            En => format!("{base} {}", if plus { "plus" } else { "minus" }),
        };
    }
    if number_is(sup, "2") {
        return if lang == Zh {
            format!("{base}的平方")
        } else {
            format!("{base} squared")
        };
    }
    if number_is(sup, "3") {
        return if lang == Zh {
            format!("{base}的立方")
        } else {
            format!("{base} cubed")
        };
    }
    let s = speak_seq(sup, cx);
    match lang {
        Zh => format!("{base}的{s}次方"),
        En => format!("{base} to the power of {s}"),
    }
}

fn speak_atom(atom: &Atom, cx: Cx) -> String {
    let lang = cx.lang;
    match atom {
        Atom::Num(n) => n.clone(),
        Atom::Letter(l) => greek_word(l, lang).map(str::to_owned).unwrap_or_else(|| {
            if l == "prime" {
                if lang == Zh {
                    "撇".into()
                } else {
                    "prime".into()
                }
            } else {
                l.clone()
            }
        }),
        Atom::Word(w) | Atom::Raw(w) => w.clone(),
        Atom::Text(t) => {
            if let Some(u) = units(t, false, lang) {
                return u;
            }
            if t.starts_with('\\') {
                return speak_math(t, lang);
            }
            t.clone()
        }
        Atom::Op(k) => op_word(k, lang).into(),
        Atom::Func(f) => func_word(f, lang).into(),
        Atom::Space => String::new(),
        Atom::Group(d, inner) => {
            let s = speak_seq(inner, cx);
            match (d, lang) {
                (Delim::Brace, _) => s,
                // Points, tuples and argument lists: (0, 1).
                (Delim::Paren, _)
                    if simple(inner) || inner.iter().any(|i| i.op() == Some("comma")) =>
                {
                    s
                }
                (Delim::Paren, Zh) => match group_sum_word(inner, Zh) {
                    Some(w) if inner.len() > 2 => format!("{s}{w}"),
                    _ => format!("括号{s}括号"),
                },
                (Delim::Paren, En) => format!("the quantity {s},"),
                (Delim::Bracket, _) => {
                    let parts: Vec<_> = inner.split(|i| i.op() == Some("comma")).collect();
                    if parts.len() == 2 {
                        let (a, b) = (speak_seq(parts[0], cx), speak_seq(parts[1], cx));
                        if lang == Zh {
                            format!("闭区间{a}到{b}")
                        } else {
                            format!("the closed interval from {a} to {b}")
                        }
                    } else {
                        s
                    }
                }
                (Delim::Abs, Zh) => format!("{s}的绝对值"),
                (Delim::Abs, En) => format!("the absolute value of {s}"),
                (Delim::Norm, Zh) => format!("{s}的模"),
                (Delim::Norm, En) => format!("the norm of {s}"),
                (Delim::Floor, Zh) => format!("{s}向下取整"),
                (Delim::Floor, En) => format!("the floor of {s}"),
                (Delim::Ceil, Zh) => format!("{s}向上取整"),
                (Delim::Ceil, En) => format!("the ceiling of {s}"),
                (Delim::Angle, Zh) => format!("{s}的内积"),
                (Delim::Angle, En) => format!("the inner product of {s}"),
                (Delim::Set, _) => {
                    if let Some(at) = inner
                        .iter()
                        .position(|i| matches!(i.op(), Some("mid" | "colon")))
                    {
                        let (e, c) = (speak_seq(&inner[..at], cx), speak_seq(&inner[at + 1..], cx));
                        if lang == Zh {
                            format!("满足{c}的{e}组成的集合")
                        } else {
                            format!("the set of {e} such that {c}")
                        }
                    } else if lang == Zh {
                        format!("集合{s}")
                    } else {
                        format!("the set {s}")
                    }
                }
            }
        }
        Atom::Frac(n, d) => fraction(n, d, cx),
        Atom::Root(index, body) => {
            let b = speak_seq(body, cx);
            let wide = !simple(body);
            match (index, lang) {
                (None, Zh) if wide => format!("根号下{b}"),
                (None, Zh) => format!("根号{b}"),
                (None, En) => format!("the square root of {b}"),
                (Some(n), Zh) => format!(
                    "{}次根号{}{b}",
                    speak_seq(n, cx),
                    if wide { "下" } else { "" }
                ),
                (Some(n), En) if number_is(n, "3") => format!("the cube root of {b}"),
                (Some(n), En) => format!("the {} root of {b}", ordinal(&speak_seq(n, cx))),
            }
        }
        Atom::Accent(kind, body) => {
            let b = speak_seq(body, cx);
            let caps = body.len() > 1 && body.iter().all(|i| matches!(&i.atom, Atom::Letter(l) if l.chars().all(|c| c.is_ascii_uppercase())));
            match (kind, lang) {
                (Accent::Vector, Zh) => format!("向量{b}"),
                (Accent::Vector, En) => format!("vector {b}"),
                (Accent::Bar, Zh) if caps => format!("线段{b}"),
                (Accent::Bar, En) if caps => format!("segment {b}"),
                (Accent::Bar, Zh) => format!("{b}拔"),
                (Accent::Bar, En) => format!("{b} bar"),
                (Accent::Hat, Zh) => format!("{b}帽"),
                (Accent::Hat, En) => format!("{b} hat"),
                (Accent::Tilde, Zh) => format!("{b}波浪"),
                (Accent::Tilde, En) => format!("{b} tilde"),
                (Accent::Dot, Zh) => format!("{b}点"),
                (Accent::Dot, En) => format!("{b} dot"),
                (Accent::DoubleDot, Zh) => format!("{b}两点"),
                (Accent::DoubleDot, En) => format!("{b} double dot"),
                (Accent::Arc, Zh) => format!("弧{b}"),
                (Accent::Arc, En) => format!("arc {b}"),
                (Accent::Plain, _) => b,
            }
        }
        Atom::Big(kind) => big(*kind, &Item::new(Atom::Big(*kind)), &[], cx),
        Atom::Binom(n, k) => {
            let (n, k) = (speak_seq(n, cx), speak_seq(k, cx));
            if lang == Zh {
                format!("从{n}个中取{k}个的组合数")
            } else {
                format!("{n} choose {k}")
            }
        }
        Atom::Rows(kind, rows) => {
            let row_text: Vec<String> = rows
                .iter()
                .map(|cells| {
                    let cells: Vec<String> = cells
                        .iter()
                        .map(|c| {
                            speak_seq(c, cx)
                                .trim_end_matches(['，', ',', ' '])
                                .to_owned()
                        })
                        .filter(|c| !c.is_empty())
                        .collect();
                    match kind {
                        Env::Cases if cells.len() == 2 => {
                            let cond = cells[1]
                                .trim_start_matches("if ")
                                .trim_start_matches("当")
                                .trim_end_matches("时");
                            if lang == Zh {
                                format!("当{cond}时，{}", cells[0])
                            } else {
                                format!("{} when {cond}", cells[0])
                            }
                        }
                        Env::Lines => cells.join(" "),
                        _ => cells.join(if lang == Zh { "，" } else { ", " }),
                    }
                })
                .collect();
            let sep = if lang == Zh { "；" } else { "; " };
            match (kind, lang) {
                (Env::Matrix, Zh) => format!("矩阵，{}", numbered(&row_text, Zh)),
                (Env::Matrix, En) => format!("the matrix with rows {}", row_text.join(sep)),
                (Env::Determinant, Zh) => format!("行列式，{}", numbered(&row_text, Zh)),
                (Env::Determinant, En) => {
                    format!("the determinant with rows {}", row_text.join(sep))
                }
                (Env::Cases, Zh) => format!("分段：{}", row_text.join(sep)),
                (Env::Cases, En) => format!("in cases: {}", row_text.join(sep)),
                (Env::Lines, _) => row_text.join(sep),
            }
        }
        Atom::Chem(t) => chemistry(t, lang),
    }
}

fn numbered(rows: &[String], _lang: Lang) -> String {
    rows.iter()
        .enumerate()
        .map(|(k, r)| format!("第{}行{r}", k + 1))
        .collect::<Vec<_>>()
        .join("；")
}

fn ordinal(n: &str) -> String {
    match n {
        "1" => "first".into(),
        "2" => "second".into(),
        "3" => "third".into(),
        n if n.chars().all(|c| c.is_ascii_digit()) => format!("{n}th"),
        n => format!("{n}th"),
    }
}

fn func_word(f: &str, lang: Lang) -> &'static str {
    match (f, lang) {
        ("sin", _) => "sine",
        ("cos", _) => "cos",
        ("tan", _) => "tan",
        ("cot", _) => "cot",
        ("sec", _) => "sec",
        ("csc", _) => "csc",
        ("arcsin", Zh) => "arc sine",
        ("arccos", Zh) => "arc cos",
        ("arctan", Zh) => "arc tan",
        ("arcsin", En) => "arc sine",
        ("arccos", En) => "arc cosine",
        ("arctan", En) => "arc tangent",
        ("arccot", _) => "arc cot",
        ("sinh", _) => "hyperbolic sine",
        ("cosh", _) => "hyperbolic cos",
        ("tanh", _) => "hyperbolic tan",
        ("coth", _) => "hyperbolic cot",
        ("log", _) => "log",
        ("ln", _) => "ln",
        ("lg", _) => "lg",
        ("exp", Zh) => "e的指数",
        ("exp", En) => "exp",
        ("max", Zh) => "最大值",
        ("min", Zh) => "最小值",
        ("max", En) => "the maximum of",
        ("min", En) => "the minimum of",
        ("sup", Zh) => "上确界",
        ("inf", Zh) => "下确界",
        ("sup", En) => "the supremum of",
        ("inf", En) => "the infimum of",
        ("gcd", Zh) => "最大公约数",
        ("lcm", Zh) => "最小公倍数",
        ("gcd", En) => "the greatest common divisor of",
        ("lcm", En) => "the least common multiple of",
        ("det", Zh) => "行列式",
        ("det", En) => "the determinant of",
        ("dim", Zh) => "维数",
        ("dim", En) => "the dimension of",
        ("ker", Zh) => "核",
        ("ker", En) => "the kernel of",
        ("deg", Zh) => "次数",
        ("deg", En) => "the degree of",
        ("arg", Zh) => "辐角",
        ("arg", En) => "the argument of",
        ("Pr", _) => "P",
        ("Re", Zh) => "实部",
        ("Im", Zh) => "虚部",
        ("Re", En) => "the real part of",
        ("Im", En) => "the imaginary part of",
        ("sgn", Zh) => "符号函数",
        ("sgn", En) => "the sign of",
        ("mod", Zh) => "模",
        ("mod", En) => "mod",
        ("rank", Zh) => "秩",
        ("rank", En) => "the rank of",
        ("tr", Zh) => "迹",
        ("tr", En) => "the trace of",
        _ => "",
    }
}

/// A function and its argument. Returns the text and how many items it used.
fn function(name: &str, item: &Item, rest: &[Item], cx: Cx) -> (String, usize) {
    let lang = cx.lang;
    let arg_item = &rest[0];
    let (arg, used) = match &arg_item.atom {
        Atom::Group(Delim::Paren, inner) if arg_item.plain() => {
            // sin(x²) keeps its bracket so it is not heard as sin²x.
            if (simple(inner) && inner.iter().all(Item::plain))
                || inner.iter().any(|i| i.op() == Some("comma"))
            {
                (speak_seq(inner, cx), 1)
            } else if lang == Zh {
                (format!("括号{}", speak_seq(inner, cx)), 1)
            } else {
                (format!("of {}", speak_seq(inner, cx)), 1)
            }
        }
        _ => {
            // Without brackets the argument runs to the next operator: sin 2x.
            let end = rest
                .iter()
                .position(|i| {
                    i.op().is_some() && !matches!(i.op(), Some("minus"))
                        || matches!(i.atom, Atom::Func(_) | Atom::Big(_))
                })
                .unwrap_or(rest.len())
                .max(1);
            (speak_seq(&rest[..end], cx), end)
        }
    };
    let word = func_word(name, lang);
    let log_base = item.sub.as_ref().filter(|_| name == "log");
    let text = if let Some(sub) = log_base {
        let base = speak_seq(sub, cx);
        let arg = arg
            .trim_start_matches("括号")
            .trim_start_matches("of ")
            .to_owned();
        match lang {
            Zh => format!("以{base}为底{arg}的对数"),
            En => format!("log base {base} of {arg}"),
        }
    } else if let Some(sup) = &item.sup {
        if matches!(text_of(sup).as_deref(), Some("-1")) && name.len() == 3 {
            let inverse = func_word(&format!("arc{name}"), lang);
            format!("{inverse} {arg}")
        } else if number_is(sup, "2") && lang == Zh {
            format!("{word}方{arg}")
        } else {
            let p = speak_seq(sup, cx);
            match lang {
                Zh => format!("{word}的{p}次方{arg}"),
                En if p == "2" => format!("{word} squared {arg}"),
                En => format!("{word} to the power of {p}, {arg}"),
            }
        }
    } else if word.ends_with(" of") && lang == En {
        format!("{word} {}", arg.trim_start_matches("of "))
    } else {
        format!("{word} {arg}")
    };
    (text, used)
}

/// f(x), P(A|B) and the like.
fn call(item: &Item, inner: &[Item], cx: Cx) -> String {
    let lang = cx.lang;
    let name = speak_item(
        &Item {
            sup: None,
            ..item.clone()
        },
        cx,
    );
    if let (Atom::Letter(l), Some(at)) =
        (&item.atom, inner.iter().position(|i| i.op() == Some("mid")))
    {
        if l == "P" {
            let (a, b) = (speak_seq(&inner[..at], cx), speak_seq(&inner[at + 1..], cx));
            return match lang {
                Zh => format!("在{b}发生的条件下{a}发生的概率"),
                En => format!("the probability of {a} given {b}"),
            };
        }
    }
    let arg = speak_seq(inner, cx);
    let inverse = item.sup.as_deref().and_then(text_of).as_deref() == Some("-1");
    match (lang, inverse) {
        (Zh, true) => format!("{name}的反函数{arg}"),
        (En, true) => format!("{name} inverse of {arg}"),
        (Zh, false) => match &item.sup {
            Some(sup) => format!("{}{arg}", power(&name, sup, false, &item.atom, cx)),
            None => format!("{name} {arg}"),
        },
        (En, false) => match &item.sup {
            Some(sup) => format!("{} of {arg}", power(&name, sup, false, &item.atom, cx)),
            None => format!("{name} of {arg}"),
        },
    }
}

fn differential(items: &[Item]) -> Option<(String, String)> {
    // d, d², ∂ followed by a variable: dy, d^2y, ∂f.
    let solid: Vec<&Item> = items
        .iter()
        .filter(|i| !matches!(i.atom, Atom::Space))
        .collect();
    let (head, rest) = solid.split_first()?;
    let mark = match &head.atom {
        Atom::Letter(l) if l == "d" => "D",
        Atom::Text(t) if t == "d" => "D",
        Atom::Op("partial") => "偏",
        _ => return None,
    };
    let order = head.sup.as_deref().and_then(text_of).unwrap_or_default();
    let var = rest
        .iter()
        .map(|i| match &i.atom {
            Atom::Letter(l) => Some(
                match greek(l) {
                    Some(g) => g.to_owned(),
                    None => l.to_uppercase(),
                } + &i
                    .sup
                    .as_deref()
                    .and_then(text_of)
                    .map(|p| format!(" 方{p}"))
                    .unwrap_or_default(),
            ),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?
        .join(" ");
    let mark = if order.is_empty() {
        mark.to_owned()
    } else {
        format!("{mark} {order}")
    };
    Some((mark, var))
}

fn fraction(n: &[Item], d: &[Item], cx: Cx) -> String {
    let lang = cx.lang;
    if let (Some((a, x)), Some((b, y))) = (differential(n), differential(d)) {
        let english = |m: &str| m.replace('偏', "partial");
        let (a, b) = if lang == En {
            (english(&a), english(&b))
        } else {
            (a, b)
        };
        let x = x
            .replace(" 方", " squared ")
            .replace("squared 2", "squared");
        let y = y
            .replace(" 方2", " 方")
            .replace(" 方", if lang == Zh { " 方" } else { " squared" });
        return format!("{a} {x} over {b} {y}")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }
    if let (Some((a, _)), true) = (differential(n), n.len() == 1) {
        if let Some((b, y)) = differential(d) {
            return format!("{a} over {b} {y}");
        }
    }
    let (num, den) = (speak_seq(n, cx), speak_seq(d, cx));
    match lang {
        Zh => format!("{den}分之{num}"),
        En => {
            let small = |s: &str| s.parse::<u32>().ok();
            match (small(&num), small(&den)) {
                (Some(a), Some(b @ 2..=10)) => {
                    let word = [
                        "", "", "half", "third", "quarter", "fifth", "sixth", "seventh", "eighth",
                        "ninth", "tenth",
                    ][b as usize];
                    match (a, b) {
                        (1, _) => format!("one {word}"),
                        (_, 2) => format!("{a} halves"),
                        _ => format!("{a} {word}s"),
                    }
                }
                _ if simple(n) && simple(d) => format!("{num} over {den}"),
                _ => format!("the fraction {num}, over {den},"),
            }
        }
    }
}

fn big(kind: Big, item: &Item, body: &[Item], cx: Cx) -> String {
    let lang = cx.lang;
    let lim_cx = Cx { lim: true, ..cx };
    let sub = item.sub.as_deref();
    let sup = item.sup.as_deref();
    let body_text = speak_seq(body, cx);
    // "i=1" under a sum is read as "i from 1".
    let range = |sub: &[Item]| -> (String, Option<String>) {
        match sub.iter().position(|i| i.op() == Some("eq")) {
            Some(at) => (
                speak_seq(&sub[..at], cx),
                Some(speak_seq(&sub[at + 1..], cx)),
            ),
            None => (speak_seq(sub, lim_cx), None),
        }
    };
    match kind {
        Big::Sum | Big::Prod | Big::Union | Big::Intersection => {
            let (zh_word, en_word) = match kind {
                Big::Sum => ("求和", "the sum"),
                Big::Prod => ("求积", "the product"),
                Big::Union => ("求并集", "the union"),
                _ => ("求交集", "the intersection"),
            };
            let top = sup.map(|s| speak_seq(s, cx));
            match (sub.map(range), lang) {
                (Some((var, Some(start))), Zh) => {
                    let to = top.map(|t| format!("到{t}")).unwrap_or_default();
                    format!("对{body_text}，{var}从{start}{to}{zh_word}")
                }
                (Some((var, Some(start))), En) => {
                    let to = top.map(|t| format!(" to {t}")).unwrap_or_default();
                    format!("{en_word} from {var} equals {start}{to} of {body_text}")
                }
                (Some((over, None)), Zh) => format!("对{over}中的{body_text}{zh_word}"),
                (Some((over, None)), En) => format!("{en_word} over {over} of {body_text}"),
                (None, Zh) => format!("{body_text}{zh_word}"),
                (None, En) => format!("{en_word} of {body_text}"),
            }
        }
        Big::Int | Big::Int2 | Big::Int3 | Big::Oint => {
            let (zh_word, en_word) = match kind {
                Big::Int => ("积分", "the integral"),
                Big::Int2 => ("二重积分", "the double integral"),
                Big::Int3 => ("三重积分", "the triple integral"),
                _ => ("环路积分", "the contour integral"),
            };
            match (sub, sup, lang) {
                (Some(a), Some(b), Zh) => format!(
                    "从{}到{}{zh_word}，{body_text}",
                    speak_seq(a, cx),
                    speak_seq(b, cx)
                ),
                (Some(a), Some(b), En) => format!(
                    "{en_word} from {} to {} of {body_text}",
                    speak_seq(a, cx),
                    speak_seq(b, cx)
                ),
                (Some(a), None, Zh) => format!("在{}上{zh_word}，{body_text}", speak_seq(a, cx)),
                (Some(a), None, En) => {
                    format!("{en_word} over {} of {body_text}", speak_seq(a, cx))
                }
                (_, _, Zh) => format!("{zh_word}，{body_text}"),
                (_, _, En) => format!("{en_word} of {body_text}"),
            }
        }
        Big::Lim => {
            let under = sub.map(|s| speak_seq(s, lim_cx));
            match (under, lang) {
                (Some(u), Zh) => format!("当{u}时，{body_text}的极限"),
                (Some(u), En) => format!("the limit as {u} of {body_text}"),
                (None, Zh) => format!("{body_text}的极限"),
                (None, En) => format!("the limit of {body_text}"),
            }
        }
    }
}

// Units: symbol, Chinese, English singular, English plural.
type Unit = (&'static str, &'static str, &'static str, &'static str);
const UNITS: &[Unit] = &[
    ("m", "米", "meter", "meters"),
    ("km", "千米", "kilometer", "kilometers"),
    ("dm", "分米", "decimeter", "decimeters"),
    ("cm", "厘米", "centimeter", "centimeters"),
    ("mm", "毫米", "millimeter", "millimeters"),
    ("μm", "微米", "micrometer", "micrometers"),
    ("um", "微米", "micrometer", "micrometers"),
    ("nm", "纳米", "nanometer", "nanometers"),
    ("s", "秒", "second", "seconds"),
    ("ms", "毫秒", "millisecond", "milliseconds"),
    ("μs", "微秒", "microsecond", "microseconds"),
    ("min", "分钟", "minute", "minutes"),
    ("h", "小时", "hour", "hours"),
    ("kg", "千克", "kilogram", "kilograms"),
    ("g", "克", "gram", "grams"),
    ("mg", "毫克", "milligram", "milligrams"),
    ("t", "吨", "tonne", "tonnes"),
    ("N", "牛", "newton", "newtons"),
    ("kN", "千牛", "kilonewton", "kilonewtons"),
    ("J", "焦", "joule", "joules"),
    ("kJ", "千焦", "kilojoule", "kilojoules"),
    ("MJ", "兆焦", "megajoule", "megajoules"),
    ("W", "瓦", "watt", "watts"),
    ("kW", "千瓦", "kilowatt", "kilowatts"),
    ("MW", "兆瓦", "megawatt", "megawatts"),
    ("kWh", "千瓦时", "kilowatt hour", "kilowatt hours"),
    ("Pa", "帕", "pascal", "pascals"),
    ("kPa", "千帕", "kilopascal", "kilopascals"),
    ("MPa", "兆帕", "megapascal", "megapascals"),
    ("atm", "标准大气压", "atmosphere", "atmospheres"),
    (
        "mmHg",
        "毫米汞柱",
        "millimeter of mercury",
        "millimeters of mercury",
    ),
    ("Hz", "赫兹", "hertz", "hertz"),
    ("kHz", "千赫兹", "kilohertz", "kilohertz"),
    ("MHz", "兆赫兹", "megahertz", "megahertz"),
    ("V", "伏", "volt", "volts"),
    ("kV", "千伏", "kilovolt", "kilovolts"),
    ("mV", "毫伏", "millivolt", "millivolts"),
    ("A", "安", "ampere", "amperes"),
    ("mA", "毫安", "milliampere", "milliamperes"),
    ("Ω", "欧", "ohm", "ohms"),
    ("kΩ", "千欧", "kilohm", "kilohms"),
    ("MΩ", "兆欧", "megohm", "megohms"),
    ("C", "库", "coulomb", "coulombs"),
    ("F", "法", "farad", "farads"),
    ("μF", "微法", "microfarad", "microfarads"),
    ("T", "特", "tesla", "teslas"),
    ("Wb", "韦伯", "weber", "webers"),
    ("H", "亨", "henry", "henries"),
    ("mol", "摩尔", "mole", "moles"),
    ("mmol", "毫摩尔", "millimole", "millimoles"),
    ("K", "开", "kelvin", "kelvin"),
    ("°C", "摄氏度", "degree Celsius", "degrees Celsius"),
    ("℃", "摄氏度", "degree Celsius", "degrees Celsius"),
    ("L", "升", "liter", "liters"),
    ("mL", "毫升", "milliliter", "milliliters"),
    ("eV", "电子伏", "electron volt", "electron volts"),
    ("keV", "千电子伏", "kiloelectron volt", "kiloelectron volts"),
    ("MeV", "兆电子伏", "megaelectron volt", "megaelectron volts"),
    ("cal", "卡", "calorie", "calories"),
    ("kcal", "千卡", "kilocalorie", "kilocalories"),
    ("dB", "分贝", "decibel", "decibels"),
    ("rad", "弧度", "radian", "radians"),
    ("sr", "球面度", "steradian", "steradians"),
    ("lm", "流明", "lumen", "lumens"),
    ("lx", "勒克斯", "lux", "lux"),
    ("Bq", "贝可", "becquerel", "becquerels"),
    ("Gy", "戈瑞", "gray", "grays"),
    ("u", "原子质量单位", "atomic mass unit", "atomic mass units"),
];

fn unit_power(text: &str) -> (String, i32) {
    let t = text.trim();
    let t = t.trim_matches(|c| c == '{' || c == '}');
    for (sym, p) in [("²", 2), ("³", 3), ("⁻¹", -1), ("⁻²", -2), ("⁻³", -3)] {
        if let Some(base) = t.strip_suffix(sym) {
            return (base.to_owned(), p);
        }
    }
    if let Some((base, power)) = t.split_once('^') {
        let power = power
            .trim_matches(|c| c == '{' || c == '}' || c == ' ')
            .replace('−', "-");
        if let Ok(p) = power.parse() {
            return (base.trim().to_owned(), p);
        }
    }
    (t.to_owned(), 1)
}

/// Reads a unit such as m/s², kg·m/s^2, J/(kg·°C) or km/h. None when any part is unknown.
fn units(text: &str, one: bool, lang: Lang) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 40 {
        return None;
    }
    let clean = text
        .replace("\\cdot", "·")
        .replace("\\mu ", "μ")
        .replace("\\mu", "μ")
        .replace("\\Omega", "Ω")
        .replace("^\\circ", "°")
        .replace("\\circ", "°");
    let (top, bottom) = match clean.split_once('/') {
        Some((a, b)) => (
            a.to_owned(),
            b.trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .to_owned(),
        ),
        None => (clean.clone(), String::new()),
    };
    let factors = |part: &str| -> Option<Vec<(&'static Unit, i32)>> {
        part.split(['·', '⋅', '*', ' ', '.'])
            .filter(|f| !f.trim().is_empty())
            .map(|f| {
                let (sym, p) = unit_power(f);
                UNITS.iter().find(|u| u.0 == sym).map(|u| (u, p))
            })
            .collect()
    };
    let mut num = factors(&top)?;
    let mut den = if bottom.is_empty() {
        Vec::new()
    } else {
        factors(&bottom)?
    };
    if num.is_empty() {
        return None;
    }
    // Negative powers belong to the denominator: m·s⁻¹ is metres per second.
    let (pos, neg): (Vec<_>, Vec<_>) = num.into_iter().partition(|(_, p)| *p > 0);
    num = pos;
    den.extend(neg.into_iter().map(|(u, p)| (u, -p)));
    let zh_part = |u: &(&str, &str, &str, &str), p: i32, under: bool| match p {
        1 => u.1.to_owned(),
        2 if under => format!("二次方{}", u.1),
        3 if under => format!("三次方{}", u.1),
        2 => format!("平方{}", u.1),
        3 => format!("立方{}", u.1),
        p => format!("{}的{p}次方", u.1),
    };
    let en_part = |u: &(&str, &str, &str, &str), p: i32, plural: bool| {
        let name = if plural { u.3 } else { u.2 };
        match p {
            1 => name.to_owned(),
            2 => format!("square {name}"),
            3 => format!("cubic {name}"),
            p => format!("{name} to the power of {p}"),
        }
    };
    Some(match lang {
        Zh => {
            let mut s: String = num.iter().map(|(u, p)| zh_part(u, *p, false)).collect();
            if !den.is_empty() {
                s.push('每');
                s.extend(den.iter().map(|(u, p)| zh_part(u, *p, true)));
            }
            s
        }
        En => {
            let last = num.len() - 1;
            let mut s = num
                .iter()
                .enumerate()
                .map(|(k, (u, p))| en_part(u, *p, k == last && !one))
                .collect::<Vec<_>>()
                .join(" ");
            for (u, p) in &den {
                s.push_str(" per ");
                s.push_str(&match p {
                    2 => format!("{} squared", u.2),
                    3 => format!("{} cubed", u.2),
                    _ => en_part(u, *p, false),
                });
            }
            s
        }
    })
}

static SPECIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<coef>\d+(?:/\d+)?)?(?P<formula>(?:[A-Z][a-z]?|\(|\)|\[|\]|\d+|[·*])+)(?:\^?\{?(?P<charge>\d*[+-])\}?)?(?P<state>\((?:s|l|g|aq)\))?$").unwrap()
});

/// Chemical equations written with \ce{...} (mhchem syntax).
fn chemistry(text: &str, lang: Lang) -> String {
    let mut out = Vec::new();
    let spaced = text
        .replace("<=>", " ⇌")
        .replace("<->", " ⇌")
        .replace("->", " →")
        .replace("<-", " ←")
        .replace(" + ", " ＋ ");
    for token in spaced.split_whitespace() {
        let word = match token {
            "＋" | "+" => {
                if lang == Zh {
                    "加".into()
                } else {
                    "plus".into()
                }
            }
            "=" | "==" => {
                if lang == Zh {
                    "生成".into()
                } else {
                    "yields".into()
                }
            }
            "^" | "↑" => {
                if lang == Zh {
                    "气体".into()
                } else {
                    "gas".into()
                }
            }
            "v" | "↓" => {
                if lang == Zh {
                    "沉淀".into()
                } else {
                    "precipitate".into()
                }
            }
            t if t.starts_with('→') || t.starts_with('⇌') || t.starts_with('←') => {
                let reversible = t.starts_with('⇌');
                let cond = t.trim_start_matches(['→', '⇌', '←']);
                let cond: Vec<String> = cond
                    .split(['[', ']'])
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(|c| match c {
                        "\\Delta" | "Δ" | "heat" => {
                            if lang == Zh {
                                "加热".to_owned()
                            } else {
                                "heat".to_owned()
                            }
                        }
                        c if c.starts_with('$') || c.contains('\\') => {
                            speak_math(c.trim_matches('$'), lang)
                        }
                        c => c.to_owned(),
                    })
                    .collect();
                let verb = match (lang, reversible) {
                    (Zh, true) => "可逆生成",
                    (Zh, false) => "生成",
                    (En, true) => "is in equilibrium with",
                    (En, false) => "yields",
                };
                if cond.is_empty() {
                    verb.into()
                } else if lang == Zh {
                    format!("在{}条件下{verb}", cond.join("、"))
                } else {
                    format!("{verb}, with {},", cond.join(" and "))
                }
            }
            t => species(t, lang),
        };
        out.push(word);
    }
    join(&out, lang)
}

static ISOTOPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\^\{?(\d+)\}?(?:_\{?(\d+)\}?)?([A-Z][a-z]?)$").unwrap());

fn species(token: &str, lang: Lang) -> String {
    if let Some(c) = ISOTOPE.captures(token) {
        let (mass, element) = (&c[1], &c[3]);
        return match (lang, c.get(2)) {
            (Zh, Some(z)) => format!("质量数{mass}、质子数{}的{element}", z.as_str()),
            (Zh, None) => format!("质量数{mass}的{element}"),
            (En, _) => format!("{element} {mass}"),
        };
    }
    let Some(c) = SPECIES.captures(token) else {
        // Unknown notation: keep the letters and numbers, drop the markup.
        return token
            .replace(['^', '_', '{', '}', '\\', '$'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    };
    let mut parts = Vec::new();
    if let Some(coef) = c.name("coef") {
        parts.push(coef.as_str().to_owned());
    }
    // Element symbols and their counts, spelled so the voice reads them as letters.
    let formula = c["formula"].replace('*', "·");
    let mut piece = String::new();
    for ch in formula.chars() {
        match ch {
            'A'..='Z' => {
                if !piece.is_empty() {
                    parts.push(std::mem::take(&mut piece));
                }
                piece.push(ch);
            }
            '·' => {
                parts.push(std::mem::take(&mut piece));
                parts.push(if lang == Zh {
                    "点".into()
                } else {
                    "dot".into()
                });
            }
            '(' | ')' | '[' | ']' => {
                if !piece.is_empty() {
                    parts.push(std::mem::take(&mut piece));
                }
            }
            d if d.is_ascii_digit() => {
                if piece.chars().last().is_some_and(|c| !c.is_ascii_digit()) {
                    parts.push(std::mem::take(&mut piece));
                }
                piece.push(d);
            }
            _ => piece.push(ch),
        }
    }
    if !piece.is_empty() {
        parts.push(piece);
    }
    if let Some(charge) = c.name("charge") {
        let charge = charge.as_str();
        let n = charge.trim_end_matches(['+', '-']);
        let n = if n.is_empty() { "1" } else { n };
        let positive = charge.ends_with('+');
        parts.push(match lang {
            Zh => format!("带{n}个{}电荷", if positive { "正" } else { "负" }),
            En => format!("{n} {}", if positive { "plus" } else { "minus" }),
        });
    }
    if let Some(state) = c.name("state") {
        parts.push(
            match (state.as_str(), lang) {
                ("(s)", Zh) => "固体",
                ("(l)", Zh) => "液体",
                ("(g)", Zh) => "气体",
                ("(aq)", Zh) => "溶液",
                ("(s)", En) => "solid",
                ("(l)", En) => "liquid",
                ("(g)", En) => "gas",
                _ => "aqueous",
            }
            .into(),
        );
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" ")
}

/// Speaks one LaTeX formula (the inside of $...$).
pub fn speak_math(tex: &str, lang: Lang) -> String {
    let mut p = Parser {
        toks: tokenize(tex),
        pos: 0,
        plain: false,
        depth: 0,
    };
    let (items, _) = p.seq(Stop::End);
    speak_seq(&items, Cx { lang, lim: false })
}

fn speak_plain(text: &str, lang: Lang) -> String {
    let mut p = Parser {
        toks: tokenize(text),
        pos: 0,
        plain: true,
        depth: 0,
    };
    let (items, _) = p.seq(Stop::End);
    speak_seq(&items, Cx { lang, lim: false })
}

static DELIMITED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\$\$(.+?)\$\$|\\\[(.+?)\\\]|\\\((.+?)\\\)|\$([^$\n]+?)\$").unwrap()
});
static STRAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$+|\\[()\[\]]").unwrap());
// A number followed by a unit in running text: 5 m/s, 9.8m/s², 20 ℃, 3 kg·m/s^2.
static UNIT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<n>\d+(?:\.\d+)?)(?P<gap>\s?)(?P<u>(?:°C|℃|[A-Za-zΩμ]{1,4})(?:\^\{?-?\d\}?|[²³]|⁻[¹²³])?(?:\s?[/·⋅]\s?\(?(?:°C|℃|[A-Za-zΩμ]{1,4})(?:\^\{?-?\d\}?|[²³]|⁻[¹²³])?(?:[·⋅](?:°C|℃|[A-Za-zΩμ]{1,4}))?\)?)*)").unwrap()
});

fn strong(c: char) -> bool {
    matches!(c, '^' | '_' | '=' | '<' | '>' | '/' | '\\' | '|')
        || (!c.is_ascii() && !cjk(c) && !c.is_alphabetic())
        || greek(&c.to_string()).is_some()
        || superscript(c).is_some()
        || subscript(c).is_some()
        || "ℝℕℤℚℂħℓ".contains(c)
}
fn mathy(c: char) -> bool {
    (c.is_ascii() && !c.is_ascii_control() && !matches!(c, '"' | '`' | '#' | '@'))
        || (!cjk(c) && (strong(c) || c.is_alphabetic()))
}

/// Spoken units in running text, where they follow a number.
fn speak_units(text: &str, lang: Lang) -> String {
    UNIT_TEXT
        .replace_all(text, |c: &regex::Captures<'_>| {
            let unit = &c["u"];
            let end = c.get(0).unwrap().end();
            let follows_letter = text[end..].starts_with(|ch: char| ch.is_ascii_alphabetic());
            let single = unit.chars().count() == 1
                || unit.chars().filter(|c| c.is_alphabetic()).count() == 1;
            // A lone letter right after a number is a variable (3x, 2t), not a unit.
            let ambiguous =
                single && c["gap"].is_empty() && !unit.contains(['/', '^', '²', '³', '℃', '°']);
            match units(unit, &c["n"] == "1", lang) {
                Some(spoken)
                    if !follows_letter && !ambiguous && !(single && "ACFHTKtuh".contains(unit)) =>
                {
                    format!("{}{}{spoken}", &c["n"], if lang == En { " " } else { "" })
                }
                _ => c[0].to_owned(),
            }
        })
        .into_owned()
}

/// Speaks the maths in running text: delimited LaTeX, and bare symbols such as x² ≥ 0.
pub fn speak_text(text: &str, lang: Lang) -> String {
    let mut out = String::new();
    let mut last = 0;
    let mut glue = false;
    for c in DELIMITED.captures_iter(text) {
        let m = c.get(0).unwrap();
        let before = speak_runs(&text[last..m.start()], lang);
        out.push_str(if glue { before.trim_start() } else { &before });
        let inner = (1..=4).find_map(|k| c.get(k)).map_or("", |g| g.as_str());
        let spoken = speak_math(&unit_markup(inner), lang);
        // "当 $x>1$ 的时候": the spaces only separated the formula from Chinese text.
        if out.ends_with(' ') && out.trim_end().ends_with(cjk) {
            out.truncate(out.trim_end().len());
        }
        if lang == En && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(&spoken);
        last = m.end();
        glue = text[last..].trim_start().starts_with(cjk);
    }
    let after = speak_runs(&text[last..], lang);
    out.push_str(if glue { after.trim_start() } else { &after });
    // Unpaired formula delimiters left by a cut-off reply.
    STRAY.replace_all(out.trim(), "").trim().to_owned()
}

/// Marks units after numbers inside a formula as text, so `5 m/s` is not m divided by s.
fn unit_markup(tex: &str) -> String {
    UNIT_TEXT
        .replace_all(tex, |c: &regex::Captures<'_>| {
            let unit = &c["u"];
            let end = c.get(0).unwrap().end();
            let follows = tex[end..].starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '{');
            let single = unit.chars().filter(|c| c.is_alphabetic()).count() == 1;
            let spaced = !c["gap"].is_empty() || tex[..c.get(0).unwrap().start()].ends_with("\\,");
            let preceded = tex[..c.get(0).unwrap().start()].ends_with(['\\', '^', '_']);
            if !follows
                && !preceded
                && units(unit, false, Zh).is_some()
                && (!single || spaced || unit.contains('/'))
                && !unit.starts_with("\\")
            {
                format!("{}\\text{{{unit}}}", &c["n"])
            } else {
                c[0].to_owned()
            }
        })
        .into_owned()
}

fn speak_runs(text: &str, lang: Lang) -> String {
    let text = speak_units(text, lang);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = String::new();
    let mut k = 0;
    while k < chars.len() {
        let (start, c) = chars[k];
        if !mathy(c) {
            out.push(c);
            k += 1;
            continue;
        }
        let mut j = k;
        while j < chars.len() && mathy(chars[j].1) {
            j += 1;
        }
        let end = chars.get(j).map_or(text.len(), |c| c.0);
        let run = &text[start..end];
        let core = run.trim_matches(|c: char| c.is_whitespace() || ",.;:!?".contains(c));
        if core.chars().any(strong) && core.chars().any(|c| !c.is_whitespace()) {
            let lead = &run[..run.find(core).unwrap_or(0)];
            let trail = &run[run.find(core).unwrap_or(0) + core.len()..];
            out.push_str(lead);
            out.push_str(&speak_plain(core, lang));
            out.push_str(trail);
        } else {
            out.push_str(run);
        }
        k = j;
    }
    out
}

static MARKDOWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+\.\s+)|\*\*|__|==|`|^\s*\|?(?:\s*:?-{3,}:?\s*\|)+\s*$").unwrap()
});

/// Display text as plain spoken text: Markdown marks removed, table cells separated.
pub fn plain_display(display: &str) -> String {
    let text = MARKDOWN.replace_all(display, "");
    text.lines()
        .map(|l| l.trim().trim_matches('|').replace('|', "，"))
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("。")
}

/// Formula segments of display text, and the text around them.
pub fn skeleton(display: &str) -> Option<String> {
    if !DELIMITED.is_match(display) {
        return None;
    }
    Some(DELIMITED.replace_all(display, "").into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zh(tex: &str) -> String {
        speak_math(tex, Zh)
    }
    fn en(tex: &str) -> String {
        speak_math(tex, En)
    }

    #[test]
    fn arithmetic_and_relations() {
        assert_eq!(zh("2x+3=7"), "2x加3等于7");
        assert_eq!(zh("a-b\\ne c"), "a减b不等于c");
        assert_eq!(zh("x\\le -1"), "x小于等于负1");
        assert_eq!(zh("a\\times b\\div c"), "a乘b除以c");
        assert_eq!(zh("x \\geq 0"), "x大于等于0");
        assert_eq!(zh("\\pm 3"), "正负3");
        assert_eq!(zh("\\pi \\approx 3.14"), "派约等于3.14");
        assert_eq!(en("2x+3=7"), "2x plus 3 equals 7");
        assert_eq!(en("x\\le -1"), "x is less than or equal to negative 1");
    }

    #[test]
    fn powers_roots_and_fractions() {
        assert_eq!(zh("x^2"), "x的平方");
        assert_eq!(zh("x^3"), "x的立方");
        assert_eq!(zh("x^{n+1}"), "x的n加1次方");
        assert_eq!(zh("x^{-1}"), "x的负1次方");
        assert_eq!(zh("(2x-1)^{\\frac{1}{2}}"), "2x减1的差的2分之1次方");
        assert_eq!(zh("(a+b)^2"), "a加b的和的平方");
        assert_eq!(zh("\\frac{1}{2}"), "2分之1");
        assert_eq!(zh("\\frac{x+1}{x-1}"), "x减1分之x加1");
        assert_eq!(zh("\\sqrt{2x-1}"), "根号下2x减1");
        assert_eq!(zh("\\sqrt{2}"), "根号2");
        assert_eq!(zh("\\sqrt[3]{8}"), "3次根号8");
        assert_eq!(zh("e^{x}"), "e的x次方");
        assert_eq!(en("x^2+y^3"), "x squared plus y cubed");
        assert_eq!(en("\\frac{1}{2}"), "one half");
        assert_eq!(en("\\frac{3}{4}"), "3 quarters");
        assert_eq!(en("\\sqrt{x}"), "the square root of x");
        assert_eq!(en("x^{n}"), "x to the power of n");
    }

    #[test]
    fn the_reported_formula() {
        assert_eq!(
            zh("\\int \\frac{x}{\\sqrt{2x-1}} dx = A(2x-1)^{\\frac{1}{2}}(x+B)+k"),
            "积分，根号下2x减1分之x d x等于A乘2x减1的差的2分之1次方乘x加B的和加k"
        );
    }

    #[test]
    fn calculus() {
        assert_eq!(zh("\\frac{dy}{dx}"), "D Y over D X");
        assert_eq!(zh("\\frac{d^2y}{dx^2}"), "D 2 Y over D X方");
        assert_eq!(zh("\\frac{\\partial f}{\\partial x}"), "偏F over偏X");
        assert_eq!(zh("\\int_0^1 x^2 dx"), "从0到1积分，x的平方d x");
        assert_eq!(
            zh("\\lim_{x \\to 0} \\frac{\\sin x}{x}=1"),
            "当x趋近于0时，x分之sine x的极限等于1"
        );
        assert_eq!(zh("\\sum_{i=1}^{n} i"), "对i，i从1到n求和");
        assert_eq!(zh("f'(x)"), "f撇x");
        assert_eq!(zh("f''(x)=0"), "f两撇x等于0");
        assert_eq!(
            en("\\int_a^b f(x)\\,dx"),
            "the integral from a to b of f of x d x"
        );
        assert_eq!(
            en("\\lim_{n\\to\\infty} a_n"),
            "the limit as n approaches infinity of a sub n"
        );
        assert_eq!(
            en("\\sum_{k=1}^{n} k^2"),
            "the sum from k equals 1 to n of k squared"
        );
        assert_eq!(en("f'(x)"), "f prime of x");
    }

    #[test]
    fn functions_and_trigonometry() {
        assert_eq!(zh("\\sin^2(2x)"), "sine方2x");
        assert_eq!(zh("\\sin(x^2)"), "sine括号x的平方");
        assert_eq!(zh("\\cos 4x"), "cos 4x");
        assert_eq!(zh("\\log_2 8"), "以2为底8的对数");
        assert_eq!(zh("\\ln x"), "ln x");
        assert_eq!(zh("\\sin^{-1} x"), "arc sine x");
        assert_eq!(zh("f^{-1}(x)"), "f的反函数x");
        assert_eq!(en("\\log_{2} 8"), "log base 2 of 8");
        assert_eq!(en("\\sin^2 x"), "sine squared x");
    }

    #[test]
    fn sets_logic_and_geometry() {
        assert_eq!(zh("x \\in \\mathbb{R}"), "x属于实数集");
        assert_eq!(zh("A \\cup B"), "A并B");
        assert_eq!(zh("A\\subseteq B"), "A包含于B");
        assert_eq!(zh("\\{x \\mid x > 0\\}"), "满足x大于0的x组成的集合");
        assert_eq!(zh("\\angle ABC = 90^\\circ"), "角A B C等于90度");
        assert_eq!(
            zh("\\triangle ABC \\cong \\triangle DEF"),
            "三角形A B C全等于三角形D E F"
        );
        assert_eq!(zh("AB \\parallel CD"), "A B平行于C D");
        assert_eq!(zh("\\overline{AB}"), "线段A B");
        assert_eq!(zh("\\vec{a} \\perp \\vec{b}"), "向量a垂直于向量b");
        assert_eq!(zh("|x-1|"), "x减1的绝对值");
        assert_eq!(zh("\\forall x, \\exists y"), "任意x，存在y");
        assert_eq!(zh("p \\Rightarrow q"), "p推出q");
        assert_eq!(zh("\\mathbb{N}^*"), "正整数集");
        assert_eq!(en("x \\in \\mathbb{R}"), "x is in the real numbers");
        assert_eq!(en("|x|"), "the absolute value of x");
    }

    #[test]
    fn probability_and_combinatorics() {
        assert_eq!(zh("P(A|B)"), "在B发生的条件下A发生的概率");
        assert_eq!(zh("n!"), "n的阶乘");
        assert_eq!(zh("\\binom{5}{2}"), "从5个中取2个的组合数");
        assert_eq!(zh("\\bar{x}"), "x拔");
        assert_eq!(zh("X \\sim N(0,1)"), "X服从N 0，1");
        assert_eq!(en("\\binom{n}{k}"), "n choose k");
        assert_eq!(en("5!"), "5 factorial");
    }

    #[test]
    fn matrices_and_cases() {
        assert_eq!(
            zh("\\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}"),
            "矩阵，第1行1，2；第2行3，4"
        );
        assert_eq!(
            zh("f(x)=\\begin{cases} x & x\\ge 0 \\\\ -x & x<0 \\end{cases}"),
            "f x等于分段：当x大于等于0时，x；当x小于0时，负x"
        );
    }

    #[test]
    fn physics_units_and_symbols() {
        assert_eq!(zh("v = 5\\,\\text{m/s}"), "v等于5米每秒");
        assert_eq!(zh("a=9.8\\,\\mathrm{m/s^2}"), "a等于9.8米每二次方秒");
        assert_eq!(zh("F = ma"), "F等于m a");
        assert_eq!(zh("\\Delta x"), "德尔塔x");
        assert_eq!(zh("E = mc^2"), "E等于m c的平方");
        assert_eq!(zh("3\\times 10^{8}\\,\\text{m/s}"), "3乘10的8次方米每秒");
        assert_eq!(
            zh("\\rho = 1.0\\times10^3\\,\\mathrm{kg/m^3}"),
            "柔等于1.0乘10的立方千克每三次方米"
        );
        assert_eq!(zh("20^\\circ\\text{C}"), "20摄氏度");
        assert_eq!(zh("100\\,^\\circ\\mathrm{C}"), "100摄氏度");
        assert_eq!(zh("\\hbar \\omega"), "h拔欧米伽");
        assert_eq!(zh("v_0"), "v 0");
        assert_eq!(zh("x_{n+1}"), "x下标n加1");
        assert_eq!(en("v = 5\\,\\text{m/s}"), "v equals 5 meters per second");
        assert_eq!(
            en("g = 9.8\\,\\text{m/s}^2"),
            "g equals 9.8 meters per second squared"
        );
        assert_eq!(en("\\vec{F}"), "vector F");
    }

    #[test]
    fn chemistry_equations() {
        assert_eq!(zh("\\ce{2H2 + O2 -> 2H2O}"), "2 H 2加O 2生成2 H 2 O");
        assert_eq!(
            zh("\\ce{CaCO3 ->[\\Delta] CaO + CO2 ^}"),
            "Ca C O 3在加热条件下生成Ca O加C O 2气体"
        );
        assert_eq!(zh("\\ce{Fe^{3+}}"), "Fe带3个正电荷");
        assert_eq!(zh("\\ce{N2 + 3H2 <=> 2NH3}"), "N 2加3 H 2可逆生成2 N H 3");
        assert_eq!(
            zh("\\ce{AgNO3 + NaCl -> AgCl v + NaNO3}"),
            "Ag N O 3加Na Cl生成Ag Cl沉淀加Na N O 3"
        );
        assert_eq!(
            en("\\ce{2H2 + O2 -> 2H2O}"),
            "2 H 2 plus O 2 yields 2 H 2 O"
        );
        assert_eq!(en("\\ce{SO4^{2-}}"), "S O 4 2 minus");
    }

    #[test]
    fn running_text_keeps_words_and_reads_symbols() {
        assert_eq!(speak_text("当 $x>1$ 的时候", Zh), "当x大于1的时候");
        assert_eq!(speak_text("当x²≥1时", Zh), "当x的平方大于等于1时");
        assert_eq!(
            speak_text("速度是 5 m/s，加速度 9.8m/s²", Zh),
            "速度是 5米每秒，加速度 9.8米每二次方秒"
        );
        assert_eq!(speak_text("温度 20℃", Zh), "温度 20摄氏度");
        assert_eq!(speak_text("正确率 95%", Zh), "正确率 95%");
        assert_eq!(
            speak_text("由 D V over D T 得到", Zh),
            "由 D V over D T 得到"
        );
        assert_eq!(
            speak_text("So x^2 = 4, which isn't negative.", En),
            "So x squared equals 4, which isn't negative."
        );
        assert_eq!(speak_text("a well-known fact", En), "a well-known fact");
        assert_eq!(
            speak_text("sine方2x，sine括号x方。", Zh),
            "sine方2x，sine括号x方。"
        );
        assert_eq!(speak_text("using sine", En), "using sine");
        assert_eq!(speak_text("先写 dv dt", Zh), "先写 dv dt");
        assert_eq!(speak_text("3x 加 2", Zh), "3x 加 2");
    }

    // Formulas from algebra, geometry, calculus, statistics, physics and chemistry,
    // plus broken LaTeX. None may leave markup for the voice to skip.
    const CORPUS: &[&str] = &[
        r"$ax^2+bx+c=0$",
        r"$x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}$",
        r"$\Delta=b^2-4ac$",
        r"$y=kx+b$",
        r"$(x-a)^2+(y-b)^2=r^2$",
        r"$\frac{x^2}{a^2}+\frac{y^2}{b^2}=1$",
        r"$a_n=a_1+(n-1)d$",
        r"$S_n=\frac{n(a_1+a_n)}{2}$",
        r"$a_n=a_1q^{n-1}$",
        r"$\sin^2\alpha+\cos^2\alpha=1$",
        r"$\tan\theta=\frac{\sin\theta}{\cos\theta}$",
        r"$\sin(\alpha+\beta)=\sin\alpha\cos\beta+\cos\alpha\sin\beta$",
        r"$\cos 2x = 1-2\sin^2 x$",
        r"$\log_a(MN)=\log_a M+\log_a N$",
        r"$\ln e = 1$",
        r"$\lg 100 = 2$",
        r"$a^m\cdot a^n=a^{m+n}$",
        r"$\sqrt[n]{a^m}=a^{\frac{m}{n}}$",
        r"$|a+b|\le|a|+|b|$",
        r"$\overrightarrow{AB}\cdot\overrightarrow{AC}$",
        r"$\vec a=(1,2)$",
        r"$\angle A+\angle B+\angle C=180^\circ$",
        r"$S_{\triangle ABC}=\frac12 ab\sin C$",
        r"$a^2=b^2+c^2-2bc\cos A$",
        r"$\frac{a}{\sin A}=\frac{b}{\sin B}=2R$",
        r"$\odot O$",
        r"$\overset{\frown}{AB}$",
        r"$AB\perp CD$",
        r"$\triangle ABC\sim\triangle DEF$",
        r"$A=\{x\mid x^2-3x+2=0\}$",
        r"$A\cap B=\varnothing$",
        r"$\complement_U A$",
        r"$x\notin A$",
        r"$\forall x\in\mathbb{R},\ x^2\ge0$",
        r"$\exists x_0\in\mathbb{Z}$",
        r"$p\land q$",
        r"$\neg p$",
        r"$f(x)=\begin{cases}x^2, & x\ge0\\-x, & x<0\end{cases}$",
        r"$f'(x)=3x^2-2x$",
        r"$\int_0^{\pi}\sin x\,dx=2$",
        r"$\iint_D f(x,y)\,d\sigma$",
        r"$\oint_C \vec F\cdot d\vec r$",
        r"$\lim_{x\to\infty}\left(1+\frac1x\right)^x=e$",
        r"$\sum_{k=0}^{n}\binom{n}{k}=2^n$",
        r"$\prod_{i=1}^{n} i = n!$",
        r"$\frac{\mathrm{d}}{\mathrm{d}x}e^x=e^x$",
        r"$\nabla f$",
        r"$\frac{\partial^2 u}{\partial x^2}$",
        r"$\int x(2x-1)^{-\frac12}dx$",
        r"$P(A\cup B)=P(A)+P(B)-P(AB)$",
        r"$E(X)=np$",
        r"$D(X)=np(1-p)$",
        r"$X\sim B(n,p)$",
        r"$\bar{x}=\frac{1}{n}\sum_{i=1}^n x_i$",
        r"$s^2=\frac{1}{n}\sum (x_i-\bar x)^2$",
        r"$C_n^k=\frac{n!}{k!(n-k)!}$",
        r"$A_n^m$",
        r"$\hat{y}=\hat{b}x+\hat{a}$",
        r"$\begin{vmatrix}a&b\\c&d\end{vmatrix}=ad-bc$",
        r"$A^{-1}$",
        r"$A^T$",
        r"$z=a+bi$",
        r"$\overline{z}$",
        r"$|z|=\sqrt{a^2+b^2}$",
        r"$i^2=-1$",
        r"$\lfloor x\rfloor$",
        r"$\lceil x \rceil$",
        r"$a\equiv b \pmod{m}$",
        r"$\gcd(a,b)$",
        r"$x\in[0,1]$",
        r"$x\in(0,+\infty)$",
        r"$F=ma$",
        r"$v=v_0+at$",
        r"$x=v_0t+\frac12at^2$",
        r"$E_k=\frac12mv^2$",
        r"$W=Fs\cos\theta$",
        r"$P=\frac{W}{t}$",
        r"$p=\rho gh$",
        r"$F_{浮}=\rho_{液}gV_{排}$",
        r"$I=\frac{U}{R}$",
        r"$Q=I^2Rt$",
        r"$F=G\frac{Mm}{r^2}$",
        r"$E=h\nu$",
        r"$\lambda=\frac{h}{p}$",
        r"$E=mc^2$",
        r"$\Delta U=Q+W$",
        r"$pV=nRT$",
        r"$\omega=\frac{2\pi}{T}$",
        r"$F=qvB\sin\theta$",
        r"$\varepsilon=\frac{\Delta\Phi}{\Delta t}$",
        r"$g=9.8\,\mathrm{m/s^2}$",
        r"$c=3.0\times10^8\,\text{m/s}$",
        r"$1\,\text{kW}\cdot\text{h}=3.6\times10^6\,\text{J}$",
        r"$\rho_{水}=1.0\times10^3\,\text{kg/m}^3$",
        r"$c=4.2\times10^3\,\text{J/(kg}\cdot{}^\circ\text{C)}$",
        r"$R=10\,\Omega$",
        r"$\hbar=\frac{h}{2\pi}$",
        r"$\vec{F}_{合}=m\vec a$",
        r"$\dot x$",
        r"$\ce{Zn + 2HCl -> ZnCl2 + H2 ^}$",
        r"$\ce{2KMnO4 ->[\Delta] K2MnO4 + MnO2 + O2 ^}$",
        r"$\ce{Cu^{2+} + 2OH- -> Cu(OH)2 v}$",
        r"$\ce{CH4 + 2O2 ->[点燃] CO2 + 2H2O}$",
        r"$\ce{CuSO4*5H2O}$",
        r"$\ce{H2O(l)}$",
        r"$\ce{NaCl(aq)}$",
        r"$\ce{NH4+}$",
        r"$\ce{2SO2 + O2 <=>[催化剂][\Delta] 2SO3}$",
        r"$\ce{^{14}_{6}C}$",
        "当 x² + y² = r² 时",
        "√2 ≈ 1.414",
        "a ≠ 0 且 b ≤ 3",
        "∠ABC = 90°",
        "∫₀¹ x dx",
        "x ∈ ℝ",
        "f⁻¹(x)",
        "10⁻³ m",
        "H₂O",
        "a // b",
        // Broken or unusual input.
        r"$\frac{1}{$",
        r"$x^$",
        r"$_$",
        r"$\unknowncommand{x}$",
        r"$\left( x$",
        r"$a \\ b$",
        r"$}$",
        r"$\sqrt$",
        r"${}^{}$",
        r"$\text{}$",
        r"$\begin{matrix}$",
        "$$",
        r"\(\)",
    ];

    #[test]
    fn every_formula_is_spoken_without_markup() {
        let commands = Regex::new(r"\\[a-zA-Z]+").unwrap();
        for lang in [Zh, En] {
            for formula in CORPUS {
                let spoken = speak_text(formula, lang);
                println!("{formula}  =>  {spoken}");
                for mark in ['\\', '{', '}', '^', '_', '$'] {
                    assert!(
                        !spoken.contains(mark),
                        "{formula:?} left {mark:?}: {spoken:?}"
                    );
                }
                let content = commands.replace_all(formula, "");
                if content.chars().any(|c| c.is_alphanumeric()) {
                    assert!(!spoken.trim().is_empty(), "{formula:?} became silent");
                }
            }
        }
    }

    #[test]
    fn display_markdown_becomes_plain_speech() {
        assert_eq!(
            plain_display("## 第一步\n- **移项**得 $x=2$"),
            "第一步。移项得 $x=2$"
        );
        assert_eq!(skeleton("当 $x>1$ 的时候").as_deref(), Some("当  的时候"));
        assert_eq!(skeleton("没有公式"), None);
    }
}

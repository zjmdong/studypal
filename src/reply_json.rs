//! Repairs the backslashes models get wrong when they put LaTeX inside JSON strings.
//!
//! `"\frac"` is valid JSON, but it means a form feed followed by "rac", and `"\("`
//! is not JSON at all. Both are fixed before parsing. After parsing, `\\frac`
//! (escaped twice) is folded back to `\frac`.

// LaTeX commands that start with a letter JSON also reads as an escape.
const ESCAPE_WORDS: &[&str] = &[
    // \b
    "bar",
    "barwedge",
    "because",
    "begin",
    "beta",
    "beth",
    "bf",
    "big",
    "bigcap",
    "bigcup",
    "bigg",
    "biggl",
    "biggr",
    "bigl",
    "bigm",
    "bigodot",
    "bigoplus",
    "bigotimes",
    "bigr",
    "bigsqcup",
    "bigstar",
    "bigtriangledown",
    "bigtriangleup",
    "biguplus",
    "bigvee",
    "bigwedge",
    "binom",
    "blacksquare",
    "blacktriangle",
    "bm",
    "bmod",
    "boldsymbol",
    "bot",
    "bowtie",
    "box",
    "boxed",
    "boxdot",
    "boxminus",
    "boxplus",
    "boxtimes",
    "brace",
    "brack",
    "breve",
    "bullet",
    "bumpeq",
    // \f
    "fallingdotseq",
    "fbox",
    "flat",
    "forall",
    "frac",
    "frak",
    "frown",
    // \n
    "nabla",
    "natural",
    "ncong",
    "ne",
    "nearrow",
    "neg",
    "neq",
    "nexists",
    "ngeq",
    "ngtr",
    "ni",
    "nleftarrow",
    "nleq",
    "nless",
    "nmid",
    "not",
    "notin",
    "nparallel",
    "nprec",
    "nrightarrow",
    "nsim",
    "nsubseteq",
    "nsucc",
    "nsupseteq",
    "nu",
    "nwarrow",
    "newline",
    "nolimits",
    "normalsize",
    "nleqslant",
    "ngeqslant",
    // \r
    "rangle",
    "rbrace",
    "rbrack",
    "rceil",
    "real",
    "restriction",
    "rfloor",
    "rgroup",
    "rho",
    "right",
    "rightarrow",
    "rightharpoondown",
    "rightharpoonup",
    "rightleftarrows",
    "rightleftharpoons",
    "rightrightarrows",
    "rightsquigarrow",
    "risingdotseq",
    "rm",
    "rmoustache",
    "root",
    "rq",
    "rVert",
    "rvert",
    "rparen",
    // \t
    "tag",
    "tan",
    "tanh",
    "tau",
    "tbinom",
    "tdot",
    "text",
    "textbf",
    "textit",
    "textnormal",
    "textrm",
    "textsf",
    "textstyle",
    "texttt",
    "textup",
    "tfrac",
    "therefore",
    "theta",
    "thetasym",
    "thickapprox",
    "thicksim",
    "thinspace",
    "tilde",
    "times",
    "tiny",
    "to",
    "top",
    "triangle",
    "triangledown",
    "triangleleft",
    "trianglelefteq",
    "triangleq",
    "triangleright",
    "trianglerighteq",
    "twoheadleftarrow",
    "twoheadrightarrow",
];

fn latex_word(rest: &str) -> bool {
    let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    ESCAPE_WORDS.contains(&word.as_str())
}

/// Makes a model's JSON reply parseable without changing what valid JSON means.
pub fn repair(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut in_string = false;
    let mut chars = raw.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if !in_string {
            in_string = c == '"';
            out.push(c);
            continue;
        }
        match c {
            '"' => {
                in_string = false;
                out.push(c);
            }
            '\\' => {
                let Some(&(j, next)) = chars.peek() else {
                    out.push(c);
                    break;
                };
                let valid = match next {
                    '"' | '\\' | '/' => true,
                    'u' => {
                        raw[j + 1..]
                            .chars()
                            .take(4)
                            .filter(char::is_ascii_hexdigit)
                            .count()
                            == 4
                    }
                    'b' | 'f' | 'n' | 'r' | 't' => !latex_word(&raw[j..]),
                    _ => false,
                };
                out.push('\\');
                if valid {
                    out.push(next);
                    chars.next();
                } else {
                    // Keep the backslash as a literal for LaTeX: `\(` becomes `\\(`.
                    out.push('\\');
                }
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Folds LaTeX that the model escaped twice (`\\frac`, `\\(`) back to single backslashes.
/// A real line break `\\` is followed by a space, a digit or the end, and is kept.
pub fn tidy(text: &str) -> String {
    if !text.contains("\\\\") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\\\\") {
        let preceded = rest[..at].ends_with('\\');
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        // Commands have at least two letters; `\\x` stays a line break before "x".
        let command = after.chars().take_while(char::is_ascii_alphabetic).count() >= 2;
        let delimiter = after.starts_with(['(', ')', '[', ']', '{', '}', ',', ';', '!']);
        if !preceded && (command || delimiter) {
            out.push('\\');
        } else {
            out.push_str("\\\\");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(raw: &str) -> String {
        serde_json::from_str::<String>(&repair(raw)).unwrap()
    }

    #[test]
    fn latex_commands_survive_unescaped_backslashes() {
        assert_eq!(parsed(r#""$-\frac12$""#), r"$-\frac12$");
        assert_eq!(
            parsed(r#""\(\theta \times \beta\)""#),
            r"\(\theta \times \beta\)"
        );
        assert_eq!(
            parsed(r#""$a \neq b$, $\nabla f$, $\rho$""#),
            r"$a \neq b$, $\nabla f$, $\rho$"
        );
        assert_eq!(
            parsed(r#""$\left( x \right)$ \text{m/s}""#),
            r"$\left( x \right)$ \text{m/s}"
        );
        assert_eq!(
            parsed(r#""$\sqrt{2x-1}$ \, \{1\}""#),
            r"$\sqrt{2x-1}$ \, \{1\}"
        );
    }

    #[test]
    fn real_json_escapes_keep_their_meaning() {
        assert_eq!(
            parsed(r#""line\nSo \"quoted\" \\ 中""#),
            "line\nSo \"quoted\" \\ 中"
        );
        assert_eq!(parsed(r#""a\tb""#), "a\tb");
        assert_eq!(parsed("\"raw\nnewline\""), "raw\nnewline");
        assert_eq!(parsed(r#""$\\frac{1}{2}$""#), r"$\frac{1}{2}$");
    }

    #[test]
    fn double_escaped_latex_is_folded() {
        assert_eq!(tidy(r"\\(\\frac{1}{2}\\)"), r"\(\frac{1}{2}\)");
        assert_eq!(tidy(r"$\\int x \\, dx$"), r"$\int x \, dx$");
        // Line breaks inside environments stay.
        assert_eq!(
            tidy(r"\begin{cases} x=1 \\ y=2 \end{cases}"),
            r"\begin{cases} x=1 \\ y=2 \end{cases}"
        );
        assert_eq!(tidy(r"a \\\\ b"), r"a \\\\ b");
        assert_eq!(tidy("没有反斜杠"), "没有反斜杠");
    }

    #[test]
    fn the_reported_reply_renders() {
        let raw = r#"{"sentences":[{"display":"指尖指的是 \\\\(\\\\frac{1}{2}\\\\)，在 $\int x(2x-1)^{-\frac12}dx$ 里","speech":"二分之一"}]}"#;
        let v: serde_json::Value = serde_json::from_str(&repair(raw)).unwrap();
        let display = tidy(v["sentences"][0]["display"].as_str().unwrap());
        assert_eq!(
            display,
            r"指尖指的是 \(\frac{1}{2}\)，在 $\int x(2x-1)^{-\frac12}dx$ 里"
        );
    }
}

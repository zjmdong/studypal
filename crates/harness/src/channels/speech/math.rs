mod spoken;
use regex::{Captures, Regex};
use spoken::Lang;
use std::sync::LazyLock;

// Match variables before converting LaTeX to speech. Greek command names must
// be consumed as one token (matching only the "t" of theta changes the math).
const VAR: &str = r"(?:theta|alpha|beta|gamma|phi|tau|omega|[a-zαβγθφτω])";
static TEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)\\(?:d|t)?frac\s*\{{\s*d\s*\\?({VAR})\s*\}}\s*\{{\s*d\s*\\?({VAR})\s*\}}"
    ))
    .unwrap()
});
static RATIO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)d\s*\\?({VAR})\s*(?:[/⁄∕]|over|除以|比上)\s*d\s*\\?({VAR})"
    ))
    .unwrap()
});
static JOINED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)(?-u:\b)d\s*({VAR})\s*d\s*({VAR})")).unwrap());
// Compact ratios sometimes arrive as copied layout text ("dydx"). Spaces
// between differentials in the displayed math instead denote a product.
static COMPACT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)(?-u:\b)d({VAR})d({VAR})")).unwrap());
static SIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)sin(?-u:\b)").unwrap());
static SIN_SQUARE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\?sin(?:\^\{2\}|\^2|²)\s*\(([^()]*)\)").unwrap());
static SIMPLE_FRAC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(?:d|t)?frac\{([^{}]+)\}\{([^{}]+)\}").unwrap());

fn variable(value: &str) -> String {
    match value.to_lowercase().as_str() {
        "θ" | "theta" => "theta".into(),
        "α" | "alpha" => "alpha".into(),
        "β" | "beta" => "beta".into(),
        "γ" | "gamma" => "gamma".into(),
        "φ" | "phi" => "phi".into(),
        "τ" | "tau" => "tau".into(),
        "ω" | "omega" => "omega".into(),
        _ => value.to_ascii_uppercase(),
    }
}
fn letters(c: &Captures<'_>) -> String {
    format!("D {} over D {}", variable(&c[1]), variable(&c[2]))
}
fn normalize(text: &str) -> String {
    let text = text
        .replace(r"\mathrm{d}", "d")
        .replace(r"\text{d}", "d")
        .replace(r"\,", " ");
    TEX.replace_all(&text, "d$1/d$2").into_owned()
}
fn read_equation(s: &str, chinese: bool) -> String {
    let (eq, mul, div) = if chinese {
        (" 等于 ", " 乘以 ", " 除以 ")
    } else {
        (" equals ", " times ", " divided by ")
    };
    let mut out = s
        .replace(r"\left", "")
        .replace(r"\right", "")
        .replace(r"\(", "")
        .replace(r"\)", "")
        .replace(r"\[", "")
        .replace(r"\]", "")
        .replace(['$', '`'], "")
        .replace("**", "")
        .replace(r"\times", mul)
        .replace(r"\cdot", mul)
        .replace(['×', '·'], mul)
        .replace(r"\div", div)
        .replace('÷', div)
        .replace('=', eq);
    out = SIMPLE_FRAC.replace_all(&out, "$1 over $2").into_owned();
    out = SIN_SQUARE
        .replace_all(
            &out,
            if chinese {
                "sine方$1"
            } else {
                "sine squared of $1"
            },
        )
        .into_owned();
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn comparable(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric() && !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}
fn edits(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(x != y)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}
/// Whether the voice draft is the caption with its formulas left out ("当的时候").
fn formulas_dropped(display: &str, speech: &str) -> bool {
    let Some(rest) = spoken::skeleton(display) else {
        return false;
    };
    let (rest, said) = (comparable(&rest), comparable(speech));
    !said.is_empty() && !rest.is_empty() && edits(&rest, &said) <= rest.len() / 8
}

pub fn render(display: &str, speech: &str) -> String {
    let chinese = display
        .chars()
        .chain(speech.chars())
        .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c));
    let lang = if chinese { Lang::Zh } else { Lang::En };
    if formulas_dropped(display, speech) {
        return spoken::speak_text(&spoken::plain_display(display), lang);
    }
    // The voice draft is plain speech; Markdown marks in it would be read or skipped.
    let speech = spoken::plain_display(speech);
    spoken::speak_text(&classroom(display, &speech, chinese), lang)
}

fn classroom(display: &str, speech: &str, chinese: bool) -> String {
    let mut visible = normalize(display);
    if visible.contains('=') && COMPACT.find_iter(&visible).count() >= 2 {
        visible = COMPACT
            .replace_all(&visible, |c: &Captures<'_>| {
                let end = c.get(0).unwrap().end();
                if visible[end..].starts_with(|ch: char| ch.is_ascii_alphabetic()) {
                    c[0].to_owned()
                } else {
                    format!("d{}/d{}", &c[1], &c[2])
                }
            })
            .into_owned();
    }
    let expected: Vec<_> = RATIO.captures_iter(&visible).map(|c| letters(&c)).collect();
    let draft = normalize(speech);
    let repaired = JOINED.replace_all(&draft, |c: &Captures<'_>| {
        let ratio = letters(c);
        if expected.contains(&ratio) {
            ratio
        } else {
            c[0].to_owned()
        }
    });
    let spoken = RATIO.replace_all(&repaired, |c: &Captures<'_>| letters(c));
    let text = if expected.len() > 1
        || (!expected.is_empty() && visible.contains('='))
        || expected.iter().any(|x| !spoken.contains(x))
    {
        read_equation(
            &RATIO.replace_all(&visible, |c: &Captures<'_>| letters(c)),
            chinese,
        )
    } else if !expected.is_empty() {
        read_equation(&spoken, chinese)
    } else {
        spoken.into_owned()
    };
    SIN.replace_all(&text, "sine").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_fraction_bar_for_each_derivative() {
        let expected = "由 D V over D T 得到 D X over D T。";
        assert_eq!(
            render("由 dV/dt 得到 dx/dt。", "由 dvdt 得到 d x d t。"),
            expected
        );
        assert_eq!(
            render(r"由 \frac{dV}{dt} 得到 dx⁄dt。", "这里的导数。"),
            expected
        );
        assert_eq!(render("dy/dx", "dy over dx"), "D Y over D X");
    }
    #[test]
    fn speaks_the_whole_chain_rule_even_when_the_voice_draft_omits_it() {
        let want = "D Y over D X 等于 D Y over D theta 乘以 D theta over D X";
        for formula in [
            r"$\frac{dy}{dx}=\frac{\mathrm{d}y}{\mathrm{d}\theta}\times\frac{d\theta}{dx}$",
            "dydx=dydθ×dθdx",
            "dy/dx=dy/dθ×dθ/dx",
        ] {
            assert_eq!(render(formula, "这就是链式法则。"), want);
        }
        assert_eq!(
            render(
                r"$\frac{dy}{dx}=\frac{dy}{d\theta}\div\frac{dx}{d\theta}$",
                "略"
            ),
            "D Y over D X 等于 D Y over D theta 除以 D X over D theta"
        );
    }
    #[test]
    fn rebuilds_formulas_the_voice_draft_left_out() {
        assert_eq!(
            render("当 $x>1$ 的时候，函数递增", "当的时候，函数递增"),
            "当x大于1的时候，函数递增"
        );
        assert_eq!(
            render("指数是 $\\frac{1}{2}$", "指数是二分之一"),
            "指数是二分之一"
        );
        assert_eq!(
            render("所以 $x^2 \\geq 0$", "所以 $x^2 \\geq 0$"),
            "所以x的平方大于等于0"
        );
    }
    #[test]
    fn preserves_differential_products_and_classroom_sine() {
        assert_eq!(render("∫∫ dv dt", "先写 dv dt"), "先写 dv dt");
        assert_eq!(
            render("dv dt = dx dy", "两个微分乘积相等"),
            "两个微分乘积相等"
        );
        assert_eq!(
            render("", "sin方2x，sin括号x方。"),
            "sine方2x，sine括号x方。"
        );
        assert_eq!(render("", "using sine"), "using sine");
    }
}

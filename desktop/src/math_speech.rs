use regex::{Captures, Regex};
use std::sync::LazyLock;

static TEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:d|t)?frac\s*\{\s*[dD]\s*([A-Za-z])\s*\}\s*\{\s*[dD]\s*([A-Za-z])\s*\}")
        .unwrap()
});
static RATIO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)d\s*([a-z])\s*(?:[/⁄∕]|over|除以|比上)\s*d\s*([a-z])(?-u:\b)").unwrap()
});
static JOINED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)d\s*([a-z])\s*d\s*([a-z])(?-u:\b)").unwrap());
static SIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)sin(?-u:\b)").unwrap());

fn letters(c: &Captures<'_>) -> String {
    format!(
        "D {} over D {}",
        c[1].to_ascii_uppercase(),
        c[2].to_ascii_uppercase()
    )
}

pub fn render(display: &str, speech: &str) -> String {
    let visible = TEX.replace_all(display, "d${1}/d${2}");
    let draft = TEX.replace_all(speech, "d${1}/d${2}");
    let expected: Vec<_> = RATIO.captures_iter(&visible).map(|c| letters(&c)).collect();

    // Only repair a missing bar when the printed expression confirms it is a ratio.
    // A standalone "dv dt" may be two differential factors in a double integral.
    let repaired = JOINED.replace_all(&draft, |c: &Captures<'_>| {
        let ratio = letters(c);
        if expected.contains(&ratio) {
            ratio
        } else {
            c[0].to_owned()
        }
    });
    let spoken = RATIO.replace_all(&repaired, |c: &Captures<'_>| letters(c));
    let text = if expected.iter().all(|ratio| spoken.contains(ratio)) {
        spoken
    } else {
        RATIO.replace_all(&visible, |c: &Captures<'_>| letters(c))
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
    fn preserves_differential_products_and_classroom_sine() {
        assert_eq!(render("∫∫ dv dt", "先写 dv dt"), "先写 dv dt");
        assert_eq!(
            render("", "sin方2x，sin括号x方。"),
            "sine方2x，sine括号x方。"
        );
        assert_eq!(render("", "using sine"), "using sine");
    }
}

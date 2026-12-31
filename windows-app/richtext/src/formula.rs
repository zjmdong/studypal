use ratex_layout::{layout, to_display_list, LayoutOptions};
use ratex_types::{
    color::Color,
    display_item::{DisplayItem, DisplayList},
    math_style::MathStyle,
};
use serde_json::{json, Value};

/// Marks parts without a colour of their own, so that they follow the colour of the text.
const INK: [u8; 4] = [1, 2, 3, 255];

fn own(color: &Color) -> Value {
    let bytes = [color.r, color.g, color.b, color.a].map(|v| (v * 255.).round() as u8);
    if bytes == INK {
        Value::Null
    } else {
        json!(bytes)
    }
}

pub fn draw(tex: &str, display: bool) -> Result<Value, String> {
    let nodes = ratex_parser::parse(&adapt(tex)).map_err(|e| e.to_string())?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let ink = Color::rgb(
        INK[0] as f32 / 255.,
        INK[1] as f32 / 255.,
        INK[2] as f32 / 255.,
    );
    let options = LayoutOptions::default().with_style(style).with_color(ink);
    let list = to_display_list(&layout(&nodes, &options));
    let mut rects = vec![];
    let mut shapes = DisplayList {
        items: vec![],
        ..list.clone()
    };
    for item in &list.items {
        match item {
            // Fraction bars stay rectangles: the interface puts them on whole pixels.
            DisplayItem::Line {
                x,
                y,
                width,
                thickness,
                color,
                ..
            } => rects.push(json!({"x": x, "y": y - thickness / 2., "w": width, "h": thickness, "line": true, "c": own(color)})),
            DisplayItem::Rect {
                x,
                y,
                width,
                height,
                color,
            } => rects.push(json!({"x": x, "y": y, "w": width, "h": height, "line": false, "c": own(color)})),
            _ => shapes.items.push(item.clone()),
        }
    }
    Ok(
        json!({"w": list.width, "h": list.height, "d": list.depth, "rects": rects, "paths": paths(&shapes)?}),
    )
}

/// The glyph outlines, joined into one path for each colour in a row.
fn paths(shapes: &DisplayList) -> Result<Vec<Value>, String> {
    let options = ratex_svg::SvgOptions {
        font_size: 1000.,
        padding: 0.,
        embed_glyphs: true,
        stroke_width: 40.,
        ..Default::default()
    };
    let svg = ratex_svg::render_to_svg(shapes, &options);
    let page = roxmltree::Document::parse(&svg).map_err(|e| e.to_string())?;
    let mut joined: Vec<(&str, bool, String)> = vec![];
    for node in page.descendants().filter(|n| n.has_tag_name("path")) {
        let stroke = node.attribute("fill") == Some("none");
        let color = node
            .attribute(if stroke { "stroke" } else { "fill" })
            .unwrap_or_default();
        let outline = rounded(node.attribute("d").unwrap_or_default());
        match joined.last_mut() {
            Some(last) if last.0 == color && last.1 == stroke => {
                last.2.push(' ');
                last.2 += &outline;
            }
            _ => joined.push((color, stroke, outline)),
        }
    }
    Ok(joined
        .into_iter()
        .map(|(color, stroke, d)| json!({"c": rgba(color), "stroke": stroke, "d": d}))
        .collect())
}

/// `rgba(r,g,b,a)` with the first three up to 255 and the last up to 1.
fn rgba(text: &str) -> Value {
    let parts: Vec<f32> = text
        .trim_start_matches("rgba(")
        .trim_end_matches(')')
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    match parts[..] {
        [r, g, b, a] => own(&Color {
            r: r / 255.,
            g: g / 255.,
            b: b / 255.,
            a,
        }),
        _ => Value::Null,
    }
}

fn rounded(outline: &str) -> String {
    outline
        .split_whitespace()
        .map(|part| {
            let at = part
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(part.len());
            let (letter, number) = part.split_at(at);
            number
                .parse::<f64>()
                .map_or(part.to_owned(), |v| format!("{letter}{}", v.round() as i64))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The end of the group that opens at `start`, or None while it is not closed.
fn group(tex: &str, start: usize, open: u8, close: u8) -> Option<usize> {
    let bytes = tex.as_bytes();
    if bytes.get(start) != Some(&open) {
        return None;
    }
    let (mut depth, mut i) = (0, start);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' if open != b'{' => i = group(tex, i, b'{', b'}')? - 1,
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Two places where RaTeX differs from KaTeX: it leaves a gap before a root with a degree, and it
/// draws a tag outside an environment twice, on the wrong side.
fn adapt(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut tag = None;
    let (mut i, mut inside) = (0, 0);
    while i < tex.len() {
        let rest = &tex[i..];
        if rest.starts_with("\\\\") {
            out += "\\\\";
            i += 2;
        } else if rest.starts_with("\\sqrt[") {
            let ends = group(tex, i + 5, b'[', b']')
                .and_then(|at| Some((at, group(tex, at, b'{', b'}')?)));
            if let Some((at, end)) = ends {
                out += &format!(
                    "{{\\mkern-6mu\\sqrt{}{{{}}}}}",
                    &tex[i + 5..at],
                    adapt(&tex[at + 1..end - 1])
                );
                i = end;
            } else {
                out += "\\sqrt";
                i += 5;
            }
        } else if inside == 0 && (rest.starts_with("\\tag{") || rest.starts_with("\\tag*{")) {
            let star = rest.as_bytes()[4] == b'*';
            let at = i + 4 + star as usize;
            if let Some(end) = group(tex, at, b'{', b'}') {
                let label = &tex[at + 1..end - 1];
                tag = Some(if star {
                    label.to_owned()
                } else {
                    format!("({label})")
                });
                i = end;
            } else {
                out += "\\tag";
                i += 4;
            }
        } else {
            if rest.starts_with("\\begin{") {
                inside += 1
            } else if rest.starts_with("\\end{") {
                inside -= 1
            }
            let next = rest.chars().next().unwrap();
            out.push(next);
            i += next.len_utf8();
        }
    }
    if let Some(label) = tag {
        out += &format!("\\qquad\\text{{{label}}}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(tex: &str) -> f64 {
        draw(tex, true).unwrap()["w"].as_f64().unwrap()
    }

    #[test]
    fn school_formulas_are_drawn() {
        for tex in [
            r"\frac{-b\pm\sqrt{b^2-4ac}}{2a}",
            r"\begin{cases}x+y=3\\[2pt]x-y=1\end{cases}",
            r"\ce{N2 + 3H2 <=>[高温、高压][催化剂] 2NH3}",
            r"\text{速度}=\frac{\text{路程}}{\text{时间}}",
            r"\boxed{x=\pm2}\qquad\cancel{x}\qquad\widehat{AB}",
            r"\int_0^\infty e^{-x^2}\,dx",
            r"\begin{pmatrix}1&2\\3&4\end{pmatrix}",
        ] {
            let picture = draw(tex, true).unwrap_or_else(|e| panic!("{tex}: {e}"));
            assert!(picture["w"].as_f64().unwrap() > 0.5, "{tex}");
            assert!(!picture["paths"].as_array().unwrap().is_empty(), "{tex}");
        }
    }

    #[test]
    fn only_coloured_parts_have_a_colour() {
        let picture = draw(r"x+\color{red}{y}", false).unwrap();
        let colors: Vec<_> = picture["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["c"].clone())
            .collect();
        assert_eq!(colors, [Value::Null, json!([255, 0, 0, 255])]);
    }

    #[test]
    fn broken_formulas_are_errors_and_never_end_the_program() {
        for tex in [
            r"\frac{1}{",
            r"\unknowncommand",
            r"\begin{cases}x",
            r"\def\a{\a\a}\a",
            &"{".repeat(100_000),
            &format!("{}x{}", "{".repeat(100_000), "}".repeat(100_000)),
            &r"\sqrt[3]{".repeat(5_000),
        ] {
            assert!(draw(tex, true).is_err(), "{:.40}", tex);
        }
        let _ = draw(
            &format!("{}x{}", r"\sqrt[3]{".repeat(5_000), "}".repeat(5_000)),
            true,
        );
    }

    #[test]
    fn a_root_with_a_degree_has_no_gap_before_it() {
        assert_eq!(adapt(r"\sqrt[3]{x}"), r"{\mkern-6mu\sqrt[3]{x}}");
        assert_eq!(adapt(r"\sqrt{x}"), r"\sqrt{x}");
        assert_eq!(adapt(r"\sqrt[3]x"), r"\sqrt[3]x");
        // KaTeX: the root is 1.0503 em wide.
        let extra = width(r"\sqrt[3]{x}") - width(r"\sqrt{x}");
        assert!((-0.1..0.1).contains(&extra), "{extra}");
    }

    #[test]
    fn a_tag_stands_once_after_the_formula() {
        assert_eq!(adapt(r"x=1\tag{1}"), r"x=1\qquad\text{(1)}");
        assert_eq!(adapt(r"\tag*{甲}x"), r"x\qquad\text{甲}");
        let rows = r"\begin{align}x&=1\tag{1}\\y&=2\end{align}";
        assert_eq!(adapt(rows), rows, "rows have tags of their own");
    }
}

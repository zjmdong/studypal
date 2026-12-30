use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_json::{json, Map, Value};
use std::iter::Peekable;

type Events<'a> = Peekable<Parser<'a>>;
type Style = Map<String, Value>;

pub fn parse(text: &str) -> Value {
    let text = dollars(text);
    let options = Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    json!(blocks(&mut Parser::new_ext(&text, options).peekable()))
}

/// Writes every formula with dollars. `\(…\)` and `\[…\]` are formulas too, and a formula on lines
/// of its own becomes one line, because its lines could look like a list or a heading.
/// Code stays as it is.
fn dollars(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let line = &text[text[..i].rfind('\n').map_or(0, |at| at + 1)..i];
        if rest.starts_with('`') || rest.starts_with("~~~") {
            let mark = rest.chars().next().unwrap();
            let count = rest.chars().take_while(|c| *c == mark).count();
            let fence = &rest[..count];
            let block = count > 2 && line.chars().all(|c| " \t>-*+.0123456789".contains(c));
            // An open code block reaches to the end, an open code span is just text.
            let end = if block {
                rest[count..]
                    .match_indices(fence)
                    .find(|(at, _)| {
                        let before = &rest[count..count + at];
                        before
                            .rfind('\n')
                            .is_some_and(|n| before[n + 1..].chars().all(|c| " \t>".contains(c)))
                    })
                    .map_or(rest.len(), |(at, _)| count + at + count)
            } else {
                rest[count..]
                    .match_indices(fence)
                    .find(|(at, _)| {
                        let after = &rest[count + at + count..];
                        !rest[count..count + at].ends_with(mark) && !after.starts_with(mark)
                    })
                    .map_or(count, |(at, _)| count + at + count)
            };
            out += &rest[..end];
            i += end;
            continue;
        }
        let kinds = [
            ("\\\\", "", ""),
            ("\\$", "", ""),
            ("$$", "$$", "$$"),
            ("$", "$", "$"),
            ("\\[", "\\]", "$$"),
            ("\\(", "\\)", "$"),
        ];
        let Some((open, close, mark)) = kinds.into_iter().find(|k| rest.starts_with(k.0)) else {
            let next = rest.chars().next().unwrap();
            out.push(next);
            i += next.len_utf8();
            continue;
        };
        let body = &rest[open.len()..];
        let end = (!close.is_empty()).then(|| closing(body, close)).flatten();
        let Some(end) = end.filter(|end| fits(&body[..*end], open)) else {
            out += open;
            i += open.len();
            continue;
        };
        let quoted = line.trim_start().starts_with('>');
        let joined = body[..end]
            .lines()
            .map(|l| {
                let l = l.trim();
                if quoted {
                    l.trim_start_matches(['>', ' '])
                } else {
                    l
                }
            })
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        out += &format!("{mark}{joined}{mark}");
        i += open.len() + end + close.len();
    }
    out
}
/// Where the formula ends, passing over escaped signs.
fn closing(body: &str, close: &str) -> Option<usize> {
    let mut i = 0;
    while i < body.len() {
        let rest = &body[i..];
        if rest.starts_with(close) {
            return Some(i);
        }
        let mut chars = rest.chars();
        let next = chars.next()?;
        i += next.len_utf8();
        if next == '\\' {
            i += chars.next().map_or(0, char::len_utf8);
        }
    }
    None
}
/// Whether this can be a formula at all: single dollars may also be prices.
fn fits(body: &str, open: &str) -> bool {
    let empty = body.trim().is_empty();
    match open {
        "$" => {
            !empty
                && !body.contains('\n')
                && !body.starts_with(char::is_whitespace)
                && !body.ends_with(char::is_whitespace)
        }
        "\\(" => !empty && !body.contains("\n\n"),
        _ => !empty,
    }
}

fn level(level: HeadingLevel) -> u8 {
    level as u8
}

fn blocks(events: &mut Events) -> Vec<Value> {
    let mut out = vec![];
    while let Some(event) = events.peek().cloned() {
        match event {
            Event::End(TagEnd::Paragraph) => {
                events.next();
            }
            Event::End(_) => {
                events.next();
                break;
            }
            Event::Rule => {
                events.next();
                out.push(json!({"k": "hr"}));
            }
            Event::Start(Tag::Paragraph) => {
                events.next();
                paragraph(events, json!({"k": "p"}), &mut out);
            }
            Event::Start(Tag::Heading { level: n, .. }) => {
                events.next();
                paragraph(events, json!({"k": "h", "n": level(n)}), &mut out);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                events.next();
                out.push(json!({"k": "quote", "b": blocks(events)}));
            }
            Event::Start(Tag::List(first)) => {
                events.next();
                let mut items = vec![];
                while let Some(Event::Start(Tag::Item)) = events.peek() {
                    events.next();
                    items.push(blocks(events));
                }
                events.next();
                out.push(json!({"k": "list", "n": first, "items": items}));
            }
            Event::Start(Tag::CodeBlock(_)) => {
                events.next();
                let mut code = String::new();
                for event in events.by_ref() {
                    match event {
                        Event::Text(text) => code += &text,
                        Event::End(_) => break,
                        _ => {}
                    }
                }
                let code = code.strip_suffix('\n').unwrap_or(&code);
                out.push(json!({"k": "code", "t": code}));
            }
            Event::Start(Tag::Table(align)) => {
                events.next();
                out.push(table(events, &align));
            }
            Event::Start(Tag::HtmlBlock) => {
                events.next();
                paragraph(events, json!({"k": "p"}), &mut out);
            }
            // A tight list item holds text directly.
            _ => paragraph(events, json!({"k": "p"}), &mut out),
        }
    }
    out
}

fn table(events: &mut Events, align: &[Alignment]) -> Value {
    let (mut rows, mut row, mut head) = (vec![], vec![], false);
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::TableHead) => head = true,
            Event::Start(Tag::TableCell) => {
                let mut cell = vec![];
                paragraph(events, json!({"k": "p"}), &mut cell);
                let runs: Vec<Value> = cell
                    .into_iter()
                    .flat_map(|block| match block["r"].as_array() {
                        Some(runs) => runs.clone(),
                        None => vec![json!({"f": block["f"]})],
                    })
                    .collect();
                let side = match align.get(row.len()) {
                    Some(Alignment::Center) => "center",
                    Some(Alignment::Right) => "right",
                    _ => "left",
                };
                row.push(json!({"head": head, "align": side, "r": runs}));
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                head = false;
                rows.push(std::mem::take(&mut row));
            }
            Event::End(TagEnd::Table) => break,
            _ => {}
        }
    }
    json!({"k": "table", "rows": rows})
}

/// Text that gathers until its block ends or a display formula breaks it.
struct Line {
    kind: Value,
    runs: Vec<Value>,
}
impl Line {
    fn text(&mut self, style: &Style, text: &str) {
        // The parser hands out one text in pieces. Marks need it whole.
        if let Some(Value::Object(last)) = self.runs.last_mut() {
            let same = last.len() == style.len() + 1
                && !last.contains_key("c")
                && style
                    .iter()
                    .all(|(key, value)| last.get(key) == Some(value));
            if let (true, Some(Value::String(old))) = (same, last.get_mut("t")) {
                if old != "\n" {
                    old.push_str(text);
                    return;
                }
            }
        }
        self.add(style, "t", json!(text));
    }
    fn add(&mut self, style: &Style, key: &str, value: Value) {
        let mut run = style.clone();
        run.insert(key.into(), value);
        self.runs.push(Value::Object(run));
    }
    fn flush(&mut self, out: &mut Vec<Value>) {
        let mut runs: Vec<Value> = self.runs.drain(..).flat_map(marked).collect();
        if runs.last().is_some_and(|run| run["t"] == "\n") {
            runs.pop();
        }
        if runs.first().is_some_and(|run| run["t"] == "\n") {
            runs.remove(0);
        }
        let filled = |run: &Value| {
            run.get("f").is_some() || run["t"].as_str().is_some_and(|t| !t.trim().is_empty())
        };
        if runs.iter().any(filled) {
            let mut block = self.kind.clone();
            block["r"] = json!(runs);
            out.push(block);
        }
    }
}
/// `==text==` is marked.
fn marked(run: Value) -> Vec<Value> {
    let Some(text) = run["t"]
        .as_str()
        .filter(|t| run.get("c").is_none() && t.contains("=="))
    else {
        return vec![run];
    };
    let mut out = vec![];
    let mut push = |text: &str, mark: bool| {
        if !text.is_empty() {
            let mut part = run.clone();
            part["t"] = json!(text);
            if mark {
                part["m"] = json!(true);
            }
            out.push(part);
        }
    };
    let (mut start, mut from) = (0, 0);
    while let Some(open) = text[from..].find("==").map(|at| at + from) {
        let inner = &text[open + 2..];
        let end = inner.find('=').unwrap_or(0);
        if end > 0 && inner[end..].starts_with("==") {
            push(&text[start..open], false);
            push(&inner[..end], true);
            start = open + 2 + end + 2;
            from = start;
        } else {
            from = open + 1;
        }
    }
    push(&text[start..], false);
    out
}

fn paragraph(events: &mut Events, kind: Value, out: &mut Vec<Value>) {
    let mut line = Line { kind, runs: vec![] };
    let mut style = Style::new();
    while let Some(event) = events.peek() {
        // The next block, or the end of the one around this text.
        if matches!(
            event,
            Event::Rule
                | Event::Start(
                    Tag::Paragraph
                        | Tag::List(_)
                        | Tag::BlockQuote(_)
                        | Tag::CodeBlock(_)
                        | Tag::HtmlBlock
                        | Tag::Table(_)
                        | Tag::Heading { .. }
                )
                | Event::End(TagEnd::Item | TagEnd::BlockQuote(_))
        ) {
            break;
        }
        match events.next().unwrap() {
            Event::Text(text) => line.text(&style, &text),
            Event::Code(text) => {
                let mut code = style.clone();
                code.insert("c".into(), json!(true));
                line.add(&code, "t", json!(text.as_ref()));
            }
            Event::InlineMath(tex) => line.add(&style, "f", json!(format!("I{}", tex.trim()))),
            Event::DisplayMath(tex) => {
                line.flush(out);
                out.push(json!({"k": "math", "f": format!("D{}", tex.trim())}));
            }
            Event::SoftBreak | Event::HardBreak => line.runs.push(json!({"t": "\n"})),
            // HTML is shown as text.
            Event::Html(text) | Event::InlineHtml(text) => line.text(&style, text.trim_end()),
            Event::Start(tag) => {
                match tag {
                    Tag::Strong => style.insert("b".into(), json!(true)),
                    Tag::Emphasis => style.insert("i".into(), json!(true)),
                    Tag::Strikethrough => style.insert("s".into(), json!(true)),
                    Tag::Link { dest_url, .. } => {
                        style.insert("a".into(), json!(dest_url.as_ref()))
                    }
                    // Pictures from elsewhere are not loaded, only linked.
                    Tag::Image { dest_url, .. } => {
                        line.text(&style, "!");
                        style.insert("a".into(), json!(dest_url.as_ref()))
                    }
                    _ => None,
                };
            }
            Event::End(TagEnd::Strong) => {
                style.remove("b");
            }
            Event::End(TagEnd::Emphasis) => {
                style.remove("i");
            }
            Event::End(TagEnd::Strikethrough) => {
                style.remove("s");
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                style.remove("a");
            }
            Event::End(_) => break,
            _ => {}
        }
    }
    line.flush(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<String> {
        let blocks = parse(text);
        let list = blocks.as_array().unwrap().iter();
        list.map(|b| b["k"].as_str().unwrap().to_owned()).collect()
    }
    fn runs(text: &str) -> Value {
        parse(text)[0]["r"].clone()
    }

    #[test]
    fn answers_become_blocks_without_empty_paragraphs() {
        let text = "一 $x^2$\n\n- 甲\n- 乙\n\n```\na\nb\n```\n\n> 引用\n\n| a | b |\n|--|:-:|\n| 1 | 2 |\n\n$$\\frac12$$\n\n### 完";
        assert_eq!(
            kinds(text),
            ["p", "list", "code", "quote", "table", "math", "h"]
        );
        let blocks = parse(text);
        assert_eq!(blocks[0]["r"][1]["f"], "Ix^2");
        assert_eq!(blocks[2]["t"], "a\nb");
        assert_eq!(blocks[4]["rows"][1][1]["align"], "center");
        assert_eq!(blocks[5]["f"], "D\\frac12");
        assert_eq!(blocks[6]["n"], 3);
    }

    #[test]
    fn text_has_its_styles_and_lines() {
        assert_eq!(
            runs("**重**点\n下一行 `a==b==c` ~~删~~ [链接](https://example.com)"),
            json!([
                {"t": "重", "b": true}, {"t": "点"}, {"t": "\n"}, {"t": "下一行 "},
                {"t": "a==b==c", "c": true}, {"t": " "}, {"t": "删", "s": true}, {"t": " "},
                {"t": "链接", "a": "https://example.com"}
            ])
        );
        assert_eq!(
            runs("若 a = b，则 ==重点==。"),
            json!([{"t": "若 a = b，则 "}, {"t": "重点", "m": true}, {"t": "。"}])
        );
        assert_eq!(runs("a == b"), json!([{"t": "a == b"}]));
    }

    #[test]
    fn formulas_may_have_other_delimiters_and_several_lines() {
        assert_eq!(runs(r"看 \(x+1\)。")[1]["f"], "Ix+1");
        let rows = "\\[\n\\begin{cases}\na \\\\[2pt]\n- b\n\\end{cases}\n\\]";
        assert_eq!(
            parse(rows)[0]["f"],
            r"D\begin{cases} a \\[2pt] - b \end{cases}"
        );
        assert_eq!(kinds("$$\nx\n=\n- y\n$$"), ["math"]);
        assert_eq!(
            parse("> 引用\n>\n> $$\n> x\n> $$")[0]["b"][1],
            json!({"k": "math", "f": "Dx"})
        );
        assert_eq!(kinds("先 $$x$$ 后"), ["p", "math", "p"]);
    }

    #[test]
    fn prices_and_code_are_no_formulas() {
        assert_eq!(runs("$5 和 $6"), json!([{"t": "$5 和 $6"}]));
        assert_eq!(runs(r"`\(x\)`"), json!([{"t": r"\(x\)", "c": true}]));
        assert_eq!(
            parse("```\n$$\nx\n$$\n\\(y\\)\n```")[0]["t"],
            "$$\nx\n$$\n\\(y\\)"
        );
        assert_eq!(runs(r"\frac 原样"), json!([{"t": r"\frac 原样"}]));
    }

    #[test]
    fn unfinished_text_of_a_stream_never_fails() {
        let text = "一 **粗** `c` $x^2$ \\(y\\)\n\n$$\n\\frac12\n$$\n\n```\n码\n```\n> 引\n\n| a |\n|--|\n| $1$ |\n\n1. 甲\n   - 乙 ==丙==\n\n![图](x.png) <b>html</b>";
        for (at, _) in text.char_indices() {
            parse(&text[..at]);
        }
        let last = parse(text).as_array().unwrap().last().unwrap().clone();
        assert_eq!(
            last["r"],
            json!([{"t": "!"}, {"t": "图", "a": "x.png"}, {"t": " <b>html</b>"}])
        );
    }

    #[test]
    fn items_keep_their_blocks() {
        let list = parse("3. 甲\n   - 内\n\n   $$x$$\n4. 乙");
        assert_eq!(list[0]["n"], 3);
        let first = list[0]["items"][0].as_array().unwrap();
        let kinds: Vec<_> = first.iter().map(|b| b["k"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["p", "list", "math"]);
    }
}

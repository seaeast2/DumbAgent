//! Read-only Markdown subset. No HTML renderer, resource loader or commands.
//! Open a web link only from its own button displaying the normalized target.
use crate::{Desktop, theme::*};
use gpui::{ClipboardItem, Div, FontWeight, HighlightStyle, StyledText, div, prelude::*, px};
use url::Url;

#[derive(Debug, PartialEq, Eq)]
enum Block<'a> {
    Text(&'a str),
    Heading(usize, &'a str),
    Bullet(&'a str),
    Table(Vec<Vec<&'a str>>),
    Code(&'a str, &'a str),
}

fn cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn separator(line: &str) -> bool {
    line.contains('|')
        && cells(line).iter().all(|v| {
            let s = v.trim_matches(':');
            s.len() >= 3 && s.bytes().all(|b| b == b'-')
        })
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut lines = text.split_inclusive('\n').peekable();
    let mut blocks = vec![];
    let mut pos = 0;
    while let Some(line) = lines.next() {
        if blocks.len() >= 160 {
            blocks.push(Block::Text(&text[pos..]));
            break;
        }
        let start = pos;
        pos += line.len();
        let body = line.trim();
        if let Some(lang) = body.strip_prefix("```") {
            let code_start = pos;
            let mut closed = false;
            for next in lines.by_ref() {
                let end = pos;
                pos += next.len();
                if next.trim() == "```" {
                    blocks.push(Block::Code(lang.trim(), &text[code_start..end]));
                    closed = true;
                    break;
                }
            }
            if !closed {
                blocks.push(Block::Text(&text[start..]));
            }
        } else if body.contains('|') && lines.peek().is_some_and(|s| separator(s)) {
            let mut rows = vec![cells(body)];
            pos += lines.next().unwrap().len();
            while rows.len() < 100 && lines.peek().is_some_and(|s| s.contains('|')) {
                let next = lines.next().unwrap();
                pos += next.len();
                rows.push(cells(next));
            }
            if rows.iter().any(|row| row.len() > 16) {
                blocks.push(Block::Text(&text[start..pos]));
            } else {
                blocks.push(Block::Table(rows));
            }
        } else if let Some(rest) = body.strip_prefix("- ").or_else(|| body.strip_prefix("* ")) {
            blocks.push(Block::Bullet(rest));
        } else {
            let depth = body.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&depth) && body[depth..].starts_with(' ') {
                blocks.push(Block::Heading(depth, body[depth..].trim()));
            } else if !body.is_empty() {
                blocks.push(Block::Text(line.trim_end()));
            }
        }
    }
    blocks
}

fn web_targets(line: &str) -> Vec<String> {
    line.match_indices("](")
        .filter_map(|(index, _)| {
            let (before, _) = line[..index].rsplit_once('[')?;
            if before.ends_with('!') {
                return None;
            }
            let (raw, _) = line[index + 2..].split_once(')')?;
            if raw.len() > 2048
                || raw.chars().any(|c| c.is_whitespace() || c.is_control())
                || raw.contains('\\')
            {
                return None;
            }
            let url = Url::parse(raw).ok()?;
            (matches!(url.scheme(), "https" | "http")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none())
            .then(|| url.to_string())
        })
        .take(12)
        .collect()
}

fn syntax(code: &str) -> StyledText {
    let mut ranges = Vec::new();
    let mut start = None;
    for (i, c) in code
        .char_indices()
        .chain(std::iter::once((code.len(), '\n')))
    {
        if c.is_alphanumeric() || c == '_' {
            start.get_or_insert(i);
        } else if let Some(begin) = start.take() {
            let token = &code[begin..i];
            let color = match token {
                "fn" | "let" | "mut" | "const" | "var" | "def" | "function" | "pub" | "struct"
                | "class" | "impl" | "enum" | "async" | "await" | "for" | "in" | "if" | "else"
                | "match" | "return" | "use" | "import" | "from" | "as" | "while" => BLUE,
                "true" | "false" | "null" | "None" | "Some" | "Ok" | "Err" => GOLD,
                _ if token.bytes().all(|b| b.is_ascii_digit()) => MINT,
                _ => continue,
            };
            ranges.push((
                begin..i,
                HighlightStyle {
                    color: Some(rgb(color).into()),
                    ..Default::default()
                },
            ));
        }
    }
    StyledText::new(code.to_owned()).with_highlights(ranges)
}

pub fn render(seq: u64, text: &str, cx: &mut Context<Desktop>) -> Div {
    let mut result = column().gap(px(6.)).max_w_full();
    if text.len() > 32 * 1024 {
        return result.child(text.to_owned());
    }
    for (index, block) in blocks(text).into_iter().enumerate() {
        let key = |kind: &str| gpui::SharedString::from(format!("answer-{seq}-{index}-{kind}"));
        match block {
            Block::Text(body) => {
                result = result.child(body.to_owned());
                for (n, target) in web_targets(body).into_iter().enumerate() {
                    let label = format!("외부 웹 열기 검토  ·  {target}");
                    result = result.child(
                        div()
                            .id(key(&format!("link-{n}")))
                            .text_size(px(13.))
                            .text_color(rgb(BLUE))
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.busy() {return;}
                                if this.mode!=agent_core::Mode::Edit || !this.specs.iter().any(|s|s.name=="desktop_open_url") {
                                    this.message=Some(("웹과 허용 호스트를 설정하고 승인 후 편집 모드를 선택하세요.".into(),true));
                                    cx.notify();
                                    return;
                                }
                                let args=serde_json::json!({"url":target});
                                this.request(crate::Request::Turn{
                                    session:this.session.clone(),prompt:format!("/tool desktop_open_url {args}"),mode:this.mode
                                },"링크 검토 준비 중",cx);
                            })),
                    );
                }
            }
            Block::Heading(level, body) => {
                result = result.child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .pt(px(7.))
                        .text_size(px(match level {
                            1 => 21.,
                            2 => 18.,
                            _ => 16.,
                        }))
                        .child(body.to_owned()),
                );
            }
            Block::Bullet(body) => {
                result = result.child(
                    row()
                        .items_start()
                        .child(div().text_color(rgb(MINT)).child("•"))
                        .child(div().flex_1().min_w(px(0.)).child(body.to_owned())),
                );
            }
            Block::Code(lang, code) => {
                let copy = code.to_owned();
                result = result.child(
                    column()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(rgb(RAIL))
                        .child(row().justify_between().child(label(lang.to_owned())).child(
                            button(key("copy"), "코드 복사").on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                },
                            )),
                        ))
                        .child(
                            div()
                                .id(key("body"))
                                .max_w_full()
                                .overflow_x_scroll()
                                .font_family("Consolas")
                                .text_size(px(13.))
                                .line_height(px(20.))
                                .whitespace_nowrap()
                                .child(syntax(code)),
                        ),
                );
            }
            Block::Table(rows) => {
                let mut table = column()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(BORDER));
                for (n, cells) in rows.into_iter().enumerate() {
                    table = table.child(
                        row()
                            .items_start()
                            .when(n == 0, |r| r.bg(rgb(CONTROL)).font_weight(FontWeight::BOLD))
                            .children(cells.into_iter().map(|cell| {
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .p(px(5.))
                                    .child(cell.to_owned())
                            })),
                    );
                }
                result = result.child(table);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unfinished_fence_is_text_and_closed_fence_keeps_whitespace() {
        assert_eq!(blocks("```rs\n  한글"), vec![Block::Text("```rs\n  한글")]);
        assert_eq!(
            blocks("# 제목\n- 예\n```rs\n  한글\n```"),
            vec![
                Block::Heading(1, "제목"),
                Block::Bullet("예"),
                Block::Code("rs", "  한글\n")
            ]
        );
        assert!(matches!(
            blocks("A | B\n--- | ---\n1 | 2")[0],
            Block::Table(_)
        ));
    }

    #[test]
    fn targets_ignore_images_html_and_executable_schemes() {
        let text = "![pic](https://x.test/a) [file](file:///C:/) [script](javascript:alert) <img src='https://x.test'> [bad](https://user:pw@x.test) [site](https://x.test/doc)";
        assert_eq!(web_targets(text), vec!["https://x.test/doc"]);
    }
}

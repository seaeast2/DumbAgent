//! A private view for direct user input. There is no bridge request, tool
//! registration, session event, suggestion, saved history or automatic input.
#[cfg(windows)]
use crate::{
    Desktop, Pane,
    input::{Input, Submit},
    theme::*,
};
#[cfg(any(windows, test))]
use anyhow::{Result, ensure};
#[cfg(windows)]
use gpui::{
    ClipboardItem, Context, Div, Entity, Focusable, ScrollHandle, Window, div, prelude::*, px,
};

#[cfg(windows)]
mod console;

#[derive(Default, PartialEq, Eq)]
enum Escape {
    #[default]
    Text,
    Start,
    Sequence,
    Data,
    Terminator,
}

#[derive(Default)]
pub(crate) struct Filter {
    state: Escape,
    pending: Vec<u8>,
}

fn printable(ch: char) -> bool {
    !ch.is_control()
        && !matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

impl Filter {
    /// Preserve split UTF-8 and split CSI, OSC, APC, DCS and ST sequences.
    /// Output is inert text. Never respond to terminal queries.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        use Escape::*;
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut pos = 0;
        while pos < self.pending.len() {
            let rest = &self.pending[pos..];
            let (valid, bad) = match std::str::from_utf8(rest) {
                Ok(text) => (text, Some(0)),
                Err(err) => (
                    std::str::from_utf8(&rest[..err.valid_up_to()]).unwrap(),
                    err.error_len(),
                ),
            };
            for ch in valid.chars() {
                self.state = match (&self.state, ch) {
                    (Data | Terminator, '\x07' | '\u{9c}') | (Terminator, '\\') => Text,
                    (Data | Terminator, '\x1b') => Terminator,
                    (Data | Terminator, _) => Data,
                    (_, '\x1b') => Start,
                    (Start, ']' | 'P' | 'X' | '^' | '_')
                    | (_, '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}') => Data,
                    (Start, '[') | (_, '\u{9b}') => Sequence,
                    (Sequence, '@'..='~') => Text,
                    (Sequence, _) => Sequence,
                    (Start, ' '..='/') => Start,
                    (Start, _) => Text,
                    (Text, _) => {
                        if ch == '\n' || ch == '\t' || printable(ch) {
                            out.push(ch);
                        }
                        Text
                    }
                };
            }
            pos += valid.len();
            let Some(skip) = bad else {
                break;
            };
            if skip > 0 && self.state == Text {
                out.push('\u{fffd}');
            }
            pos += skip;
        }
        self.pending.drain(..pos);
        out
    }
}

#[cfg(any(windows, test))]
fn line_bytes(text: &str) -> Result<Vec<u8>> {
    ensure!(
        text.len() <= 4096 && text.chars().all(printable),
        "제어 문자가 없는 한 줄만 전송할 수 있습니다. 최대 4096바이트입니다."
    );
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(b'\r');
    Ok(bytes)
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct Transcript {
    body: String,
    clipped: bool,
}

#[cfg(any(windows, test))]
impl Transcript {
    fn append(&mut self, chunk: &str) {
        self.body.push_str(chunk);
        let start = self.body.len().saturating_sub(128 * 1024);
        if start > 0 {
            self.body.drain(..self.body.ceil_char_boundary(start));
            self.clipped = true;
        }
    }

    fn visible(&self, find: &str) -> String {
        if find.is_empty() {
            return self.body.clone();
        }
        let term = find.to_lowercase();
        self.body
            .lines()
            .filter(|line| line.to_lowercase().contains(&term))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(windows)]
pub(crate) struct View {
    input: Entity<Input>,
    search: Entity<Input>,
    shell: Option<console::Session>,
    reader: Option<gpui::Task<()>>,
    transcript: Transcript,
    scroll: ScrollHandle,
    ended: bool,
    error: Option<String>,
}

#[cfg(windows)]
impl Desktop {
    pub(crate) fn manual_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready
            || self.busy()
            || self.manual.is_some()
            || self.setup.is_some()
            || self.agenda.is_some()
        {
            return;
        }
        let search = cx.new(|cx| Input::new(String::new(), "셸 출력에서 검색", false, cx));
        let input =
            cx.new(|cx| Input::new(String::new(), "직접 입력 후 Enter로 한 줄 전송", true, cx));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&input, window, |this, field, _: &Submit, window, cx| {
            if this.manual.as_ref().is_some_and(|v| &v.input == field) {
                this.manual_line(window, cx);
            }
        })
        .detach();
        self.sidebar_open = false;
        self.pane = Pane::Closed;
        self.manual = Some(View {
            input,
            search,
            shell: None,
            reader: None,
            transcript: Transcript::default(),
            scroll: ScrollHandle::default(),
            ended: false,
            error: None,
        });
        cx.notify();
    }

    fn manual_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || !self.ready || !window.is_window_active() {
            return;
        }
        let Some(view) = self.manual.as_mut() else {
            return;
        };
        if view.shell.is_some() || view.ended {
            return;
        }
        let (shell, mut data) = match console::Session::attach(&self.config.workspace) {
            Ok(pair) => pair,
            Err(err) => {
                view.error = Some(format!("셸을 열지 못했습니다. {err}"));
                cx.notify();
                return;
            }
        };
        view.error = None;
        view.shell = Some(shell);
        let key = view.input.clone();
        view.reader = Some(cx.spawn(async move |this, cx| {
            loop {
                let piece = data.recv().await;
                let last = piece.is_none();
                let ok = this.update(cx, |this, cx| {
                    let Some(view) = this.manual.as_mut() else {
                        return false;
                    };
                    if view.input != key || view.ended {
                        return false;
                    }
                    if let Some(text) = piece {
                        view.transcript.append(&text);
                        if view.search.read(cx).text().is_empty() {
                            view.scroll.scroll_to_bottom();
                        }
                    } else {
                        view.shell = None;
                        view.ended = true;
                    }
                    cx.notify();
                    true
                });
                if last || !matches!(ok, Ok(true)) {
                    break;
                }
            }
        }));
        window.focus(&view.input.focus_handle(cx), cx);
        cx.notify();
    }

    fn manual_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.manual.as_mut() else {
            return;
        };
        let Some(shell) = &view.shell else {
            return;
        };
        if !window.is_window_active() || view.input.read(cx).composing() {
            return;
        }
        match shell.send(view.input.read(cx).text()) {
            Ok(()) => {
                view.error = None;
                view.input.update(cx, |field, cx| field.set("", window, cx));
            }
            Err(err) => view.error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub(crate) fn manual_panel(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let mut page = column()
            .size_full()
            .p(px(18.))
            .gap(px(12.))
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(
                row()
                    .justify_between()
                    .child(badge("직접 셸 · Windows CMD", GOLD, CONTROL))
                    .child(
                        button(
                            "leave-shell",
                            if view.shell.is_some() {
                                "종료 후 대화로"
                            } else {
                                "대화로"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.manual = None;
                            window.focus(&this.composer.focus_handle(cx), cx);
                            cx.notify();
                        })),
                    ),
            )
            .child(label(self.config.workspace.display().to_string()))
            .child(
                label(
                    "사용자 계정 권한으로 실행됩니다. 에이전트의 승인 및 격리가 적용되지 않습니다.",
                )
                .text_color(rgb(GOLD)),
            )
            .when_some(view.error.clone(), |el, msg| {
                el.child(label(msg).text_color(rgb(RED)))
            });
        if view.shell.is_none() && !view.ended {
            return page.child(label("연결 후 직접 보낸 한 줄만 전달합니다. 대화와 분리되며 출력은 대화 이력에 저장되지 않습니다."))
                .child(label("암호나 인증 정보는 입력하지 마세요. 나가거나 중지하면 셸과 하위 프로세스가 종료됩니다."))
                .child(row().child(primary("attach-shell", "직접 연결")
                    .on_click(cx.listener(|this, _, window, cx| this.manual_attach(window, cx)))));
        }
        let text = view.transcript.visible(view.search.read(cx).text());
        let copy = text.clone();
        page = page
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .p(px(7.))
                            .bg(rgb(PANEL))
                            .child(view.search.clone()),
                    )
                    .child(button("copy-shell", "표시 내용 복사").on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        },
                    )))
                    .when(view.shell.is_some(), |el| {
                        el.child(button("stop-shell", "중지").text_color(rgb(RED)).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(view) = &mut this.manual {
                                    view.shell = None;
                                    view.reader = None;
                                    view.ended = true;
                                    cx.notify();
                                }
                            }),
                        ))
                    }),
            )
            .when(view.transcript.clipped, |el| {
                el.child(label("이전 출력 생략 · 최근 128 KiB 표시"))
            })
            .child(
                div()
                    .id("manual-output")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&view.scroll)
                    .bg(rgb(RAIL))
                    .p(px(10.))
                    .child(crate::panels::code(text)),
            );
        if view.ended {
            return page.child(label("셸이 종료되었습니다."));
        }
        page.child(
            row()
                .gap(px(9.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .bg(rgb(PANEL))
                        .p(px(8.))
                        .child(view.input.clone()),
                )
                .child(
                    primary("send-shell", "한 줄 전송")
                        .on_click(cx.listener(|this, _, window, cx| this.manual_line(window, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_input_rejects_pasted_commands_and_controls() {
        assert_eq!(line_bytes("한글").unwrap(), "한글\r".as_bytes());
        for s in [
            "A\nB",
            "A\rB",
            "\x1b[32m",
            "\u{202e}",
            "\u{2028}",
            "\0",
            &"x".repeat(4097),
        ] {
            assert!(line_bytes(s).is_err());
        }
    }

    #[test]
    fn split_utf8_osc_and_csi_are_not_commands() {
        let text =
            "앞\x1b]52;c;private\x1b\\\x1b[31m한글\u{9d}8;;https://example.org\x07링크\x1b[0m";
        for size in 1..text.len() {
            let mut filter = Filter::default();
            let clean: String = text
                .as_bytes()
                .chunks(size)
                .map(|part| filter.push(part))
                .collect();
            assert_eq!(clean, "앞한글링크");
        }
        let mut output = Transcript::default();
        output.append(&"한글".repeat(25_000));
        output.append("\nResult\n끝");
        assert!(output.clipped && output.body.len() <= 128 * 1024);
        assert_eq!(output.visible("res"), "Result");
    }
}

use crate::{Desktop, Pane, Request, theme::*};
use agent_core::{Event, EventData, ToolCall};
use gpui::{ClipboardItem, Div, div, prelude::*, px};
use serde_json::Value;
use std::collections::BTreeSet;

pub fn process(name: &str) -> bool {
    matches!(
        name,
        "run_process" | "git_status" | "git_diff" | "git_log" | "run_hook"
    )
}

/// A terminal output is never a terminal emulator. Strip C0/C1, CSI,
/// OSC (including clipboard and hyperlinks) and device control strings.
pub fn plain(text: &str) -> String {
    crate::manual::Filter::default().push(text.as_bytes())
}

pub fn selection(args: &Value) -> BTreeSet<String> {
    if let Some(selected) = args["selected"].as_array() {
        selected
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    } else {
        args["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["path"].as_str().map(str::to_owned))
            .collect()
    }
}

fn split_diff(text: &str) -> (String, String) {
    let mut old = String::new();
    let mut new = String::new();
    for line in text.lines() {
        if !line.starts_with('+') {
            old.push_str(line);
        }
        if !line.starts_with('-') {
            new.push_str(line);
        }
        old.push('\n');
        new.push('\n');
    }
    (old, new)
}

fn request_id(event: &Event) -> Option<&str> {
    match &event.data {
        EventData::ApprovalRequested { call_id, .. }
        | EventData::ToolStarted { call_id, .. }
        | EventData::ToolFinished { call_id, .. } => Some(call_id),
        _ => None,
    }
}

fn events_for<'a>(event: &'a Event, log: &'a [Event]) -> impl Iterator<Item = &'a Event> {
    let id = request_id(event);
    log.iter().filter(move |entry| {
        entry.session_id == event.session_id
            && entry.turn_id == event.turn_id
            && id.is_some()
            && request_id(entry) == id
    })
}

pub fn call_for<'a>(event: &'a Event, log: &'a [Event]) -> Option<&'a ToolCall> {
    events_for(event, log).find_map(|entry| match &entry.data {
        EventData::ToolStarted { call, .. } | EventData::ApprovalRequested { call, .. } => {
            Some(call)
        }
        _ => None,
    })
}

pub fn trace(event: &Event, log: &[Event]) -> Option<String> {
    let id = request_id(event)?;
    let mut lines = vec![format!("호출 {id}")];
    let mut done = false;
    for item in events_for(event, log) {
        match &item.data {
            EventData::ApprovalRequested {
                approval_id,
                preview,
                risk,
                ..
            } => {
                lines.push(format!("#{} · 검토 요청", item.seq));
                if *risk == agent_core::Risk::Process && event.seq != item.seq {
                    lines.push(preview.to_string());
                }
                if let Some(result) = log.iter().find_map(|r| {
                    if r.turn_id != event.turn_id || r.session_id != event.session_id {
                        return None;
                    }
                    match &r.data {
                        EventData::ApprovalResolved {
                            approval_id: id,
                            allow,
                            waited_ms,
                        } if id == approval_id => Some(format!(
                            "#{} · {} · 사용자 대기 {} ms",
                            r.seq,
                            if *allow { "승인" } else { "거부" },
                            waited_ms
                        )),
                        _ => None,
                    }
                }) {
                    lines.push(result);
                }
            }
            EventData::ToolStarted { call, .. } => {
                lines.push(format!("#{} · {} 시작\n{}", item.seq, call.name, call.args))
            }
            EventData::ToolFinished { result, .. } => {
                done = true;
                let code = result
                    .exit_code
                    .map_or(String::new(), |n| format!(" · 종료 {n}"));
                lines.push(format!(
                    "#{} · {}{code} · {}",
                    item.seq,
                    if result.success {
                        "실행 성공"
                    } else {
                        "실행 오류"
                    },
                    if result.truncated {
                        "일부 출력 생략"
                    } else {
                        "출력 전체"
                    }
                ));
            }
            _ => {}
        }
    }
    if !done {
        lines.push("완료 근거 없음".into());
    }
    Some(lines.join("\n"))
}

pub(crate) fn code(text: String) -> Div {
    div()
        .text_size(px(13.))
        .font_family("Consolas")
        .line_height(px(20.))
        .child(text)
}

fn panel(id: &'static str, contents: Div) -> Div {
    div().flex_1().min_h(px(0.)).child(
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .p(px(14.))
            .child(contents),
    )
}

impl Desktop {
    pub fn source_panel(&self, cx: &mut Context<Self>) -> Div {
        let status = match self.source.2 {
            Some(true) => "기록에 있는 줄과 현재 원문이 같습니다.",
            Some(false) => "기록에 있는 줄이 변경되었거나 삭제되었습니다.",
            None => "원문 위치 · 변경 여부 미확인",
        };
        panel(
            "source-view",
            column()
                .gap(px(12.))
                .child(
                    button("files-back", "파일 목록")
                        .bg(rgb(CONTROL))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Files, cx))),
                )
                .child(self.source.0.clone())
                .child(
                    label(status).text_color(rgb(if self.source.2 == Some(false) {
                        GOLD
                    } else {
                        SUB
                    })),
                )
                .child(code(self.source.1.clone())),
        )
    }

    pub fn files_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut entries = column().gap(px(5.)).child(
            row()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .p(px(6.))
                        .bg(rgb(PANEL))
                        .child(self.locate.clone()),
                )
                .child(button("go", "이동").on_click(cx.listener(|this, _, _, cx| {
                    let text = this.locate.read(cx).text().trim();
                    let (path, line) = text
                        .rsplit_once(':')
                        .and_then(|(p, n)| n.parse::<usize>().ok().map(|v| (p, v.max(1))))
                        .unwrap_or((text, 1));
                    this.request(
                        Request::Source {
                            path: path.to_owned(),
                            line,
                            recorded: None,
                        },
                        "원문 조회 중",
                        cx,
                    );
                }))),
        );
        if !self.directory.0.is_empty() {
            let parent = self
                .directory
                .0
                .trim_end_matches('/')
                .rsplit_once('/')
                .map_or("", |(p, _)| p)
                .to_owned();
            entries = entries
                .child(
                    button("parent", "상위 폴더")
                        .justify_start()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.request(
                                Request::Directory(parent.clone()),
                                "파일 목록 조회 중",
                                cx,
                            );
                        })),
                )
                .child(label(self.directory.0.clone()));
        }
        for (index, item) in self.directory.1.iter().take(self.tree_visible).enumerate() {
            let dir = item.ends_with('/');
            let path = item.trim_end_matches('/').to_owned();
            entries = entries.child(
                button(("tree", index), "")
                    .justify_start()
                    .child(icon(
                        if dir { FOLDER } else { CODE },
                        15.,
                        if dir { BLUE } else { MUTED },
                    ))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .child(path.rsplit('/').next().unwrap_or("").to_owned()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let request = if dir {
                            Request::Directory(path.clone())
                        } else if crate::media_action(&path).is_some() {
                            Request::Attachment(this.config.workspace.join(&path))
                        } else {
                            Request::Source {
                                path: path.clone(),
                                line: 1,
                                recorded: None,
                            }
                        };
                        this.request(request, "파일 확인 중", cx);
                    })),
            );
        }
        if self.tree_visible < self.directory.1.len() {
            entries = entries.child(button("more-files", "다음 파일 100개 표시").on_click(
                cx.listener(|this, _, _, cx| {
                    this.tree_visible = this.tree_visible.saturating_add(100);
                    cx.notify();
                }),
            ));
        }
        panel("directory", entries)
    }

    pub fn terminal_panel(&self, cx: &mut Context<Self>) -> Div {
        let term = self.find.read(cx).text().to_lowercase();
        let clean = plain(&self.terminal);
        let text = if term.is_empty() {
            clean
        } else {
            clean
                .lines()
                .filter(|s| s.to_lowercase().contains(&term))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let copy = text.clone();
        column()
            .flex_1()
            .min_h(px(0.))
            .p(px(12.))
            .gap(px(8.))
            .child(
                row()
                    .justify_between()
                    .child(label(if self.terminal_live {
                        "실행 중 · 읽기 전용"
                    } else {
                        "출력 기록 · 읽기 전용"
                    }))
                    .child(
                        button("copy-log", "복사").on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                        })),
                    )
                    .when(self.terminal_live, |r| {
                        r.child(
                            button("cancel-process", "중지")
                                .text_color(rgb(RED))
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                    }),
            )
            .child(div().bg(rgb(PANEL)).p(px(7.)).child(self.find.clone()))
            .child(panel("console", code(text)))
    }

    pub fn import_panel(&self, cx: &mut Context<Self>) -> Div {
        let Some(review) = &self.import else {
            return div();
        };
        panel(
            "import",
            column()
                .gap(px(12.))
                .child(review.description())
                .child(
                    button("cancel-copy", "취소").on_click(cx.listener(|this, _, _, cx| {
                        this.import = None;
                        this.toggle(Pane::Closed, cx);
                    })),
                )
                .child(
                    primary("copy-in", "프로젝트에 복사 후 첨부").on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.mode != agent_core::Mode::Edit {
                                this.pane = Pane::Closed;
                                this.import = None;
                                this.message = Some((
                                    "외부 파일을 복사하려면 승인 후 편집 모드에서 다시 선택하세요."
                                        .into(),
                                    true,
                                ));
                                cx.notify();
                            } else if let Some(review) = &this.import {
                                this.request(
                                    Request::Import(review.clone(), this.mode),
                                    "첨부 복사 중",
                                    cx,
                                );
                            }
                        },
                    )),
                ),
        )
    }

    pub fn diff_panel(
        &self,
        preview: &str,
        args: &Value,
        live: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut diff = column().gap(px(8.)).child(
            button(
                "diff-style",
                if self.split {
                    "한 줄 비교"
                } else {
                    "좌우 비교"
                },
            )
            .bg(rgb(CONTROL))
            .on_click(cx.listener(|this, _, _, cx| {
                this.split = !this.split;
                cx.notify();
            })),
        );
        if live && let Some(files) = args["files"].as_array() {
            let available = selection(args);
            for (i, file) in files.iter().enumerate() {
                let Some(path) = file["path"].as_str().map(str::to_owned) else {
                    continue;
                };
                if !available.contains(&path) {
                    continue;
                }
                let selected = self.selected_files.contains(&path);
                diff = diff.child(
                    button(("selection", i), "")
                        .justify_start()
                        .text_color(rgb(if selected { MINT } else { MUTED }))
                        .child(format!("{}  {path}", if selected { "✓" } else { "○" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selection_changed = true;
                            if !this.selected_files.remove(&path) {
                                this.selected_files.insert(path.clone());
                            }
                            cx.notify();
                        })),
                );
            }
        }
        diff = diff.child(
            button(
                "fold-diff",
                if self.collapsed_diff {
                    "변경 목록 펼치기"
                } else {
                    "변경 목록 접기"
                },
            )
            .text_color(rgb(BLUE))
            .on_click(cx.listener(|this, _, _, cx| {
                this.collapsed_diff = !this.collapsed_diff;
                cx.notify();
            })),
        );
        if self.collapsed_diff {
            return diff.child(label(
                "내용을 펼치면 변경 전후와 전달 인자를 확인할 수 있습니다.",
            ));
        }
        if self.split {
            let (before, after) = split_diff(preview);
            diff = diff.child(
                row()
                    .items_start()
                    .child(
                        column()
                            .flex_1()
                            .min_w(px(0.))
                            .child(label("변경 전"))
                            .child(code(before).text_color(rgb(RED))),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w(px(0.))
                            .child(label("변경 후"))
                            .child(code(after).text_color(rgb(MINT))),
                    ),
            );
        } else {
            diff = diff.child(code(preview.to_owned()));
        }
        diff.child(label("전달 인자"))
            .child(code(format!("{args:#}")))
    }

    pub fn select_again(&self, seq: u64, args: &Value, cx: &mut Context<Self>) -> Div {
        let mut filtered = args.clone();
        filtered["selected"] = serde_json::json!(self.selected_files);
        let draft = format!("/tool apply_changes {filtered}");
        column().gap(px(6.)).child(label("파일 선택이 바뀌어 기존 승인은 사용할 수 없습니다. 새 요청을 전송한 뒤 미리보기를 다시 검토하세요."))
            .child(row().child(button("reject-selection","거부").on_click(cx.listener(move |this,_,_,cx|this.resolve(seq,false,cx))))
                .when(!self.selected_files.is_empty(),|r|r.child(primary("new-selection","거부 후 새 요청 작성").on_click(cx.listener(move |this,_,window,cx|{
                    if this.approval.as_ref().is_none_or(|(_,s)|*s!=seq){return;}
                    if !this.composer.read(cx).text().trim().is_empty() {
                        this.message=Some(("먼저 작성 중인 요청을 비워 주세요.".into(),true));cx.notify();return;
                    }
                    this.resolve(seq,false,cx);
                    this.draft(&draft,window,cx);
                    this.pane=Pane::Closed;
                })))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_keeps_text_and_never_replays_escape_commands() {
        let data = "before\x1b]52;c;SECRET\x07\x1b[31m빨강\x1b[m\x1b]8;;https://example.org\x1b\\link\x1b]8;;\x1b\\\n끝\u{202e}";
        assert_eq!(plain(data), "before빨강link\n끝");
        assert_eq!(plain("a\u{9d}52;c;unfinished"), "a");
    }

    #[test]
    fn selected_files_never_expand_a_subset() {
        let args = serde_json::json!({"files":[{"path":"a"},{"path":"b"}],"selected":["a"]});
        assert_eq!(selection(&args), BTreeSet::from(["a".into()]));
    }
}

use crate::{Desktop, Pane, Request, theme::*};
mod evidence;
use agent_core::{Event, EventData, Mode, Risk, Status};
use gpui::{AnyElement, ClipboardItem, Div, FontWeight, div, prelude::*, px, rgb};

fn risk_label(risk: Risk) -> &'static str {
    match risk {
        Risk::Read => "조회",
        Risk::Write => "변경",
        Risk::Process => "프로세스",
        Risk::Network => "네트워크",
        Risk::External => "외부 동작",
    }
}

fn event_title(data: &EventData) -> (String, u32) {
    use EventData::*;
    match data {
        TurnStarted { .. } => ("요청".into(), BLUE),
        UserInput { .. } => ("추가 입력".into(), BLUE),
        QuestionAsked { .. } => ("질문".into(), GOLD),
        AnswerReady { .. } => ("DumbAgent".into(), MINT),
        ModelStarted { model } => (format!("모델 호출  ·  {model}"), MUTED),
        ModelFinished {
            prompt_tokens,
            completion_tokens,
            elapsed_ms,
            ..
        } => (
            format!(
                "입력 {prompt_tokens}  ·  출력 {completion_tokens} 토큰  ·  {:.1}초",
                *elapsed_ms as f64 / 1000.0
            ),
            MUTED,
        ),
        ApprovalRequested { call, .. } => (format!("승인 요청  ·  {}", call.name), GOLD),
        ApprovalResolved { allow, .. } => {
            if *allow {
                ("한 번 허용".into(), MINT)
            } else {
                ("거부".into(), RED)
            }
        }
        ToolStarted { call, .. } => (format!("도구 실행  ·  {}", call.name), SUB),
        ToolFinished { name, result, .. } => {
            let state = if result.success { "성공" } else { "실패" };
            let code = result
                .exit_code
                .map(|code| format!("  ·  종료 코드 {code}"))
                .unwrap_or_default();
            (
                format!("{name}  ·  {state}{code}"),
                if result.success { MINT } else { RED },
            )
        }
        Note { text } => (ellipsis(text, 80), GOLD),
        TurnEnded { status, .. } => match status {
            Status::Success => ("완료".into(), MINT),
            Status::Cancelled => ("취소됨".into(), GOLD),
            Status::Failed => ("작업 실패".into(), RED),
            Status::Denied => ("권한 거부".into(), GOLD),
            Status::Limit => ("작업 한도 도달".into(), GOLD),
        },
    }
}

fn body(data: &EventData) -> Option<&str> {
    match data {
        EventData::TurnStarted { prompt, .. } => Some(prompt),
        EventData::AnswerReady { text }
        | EventData::QuestionAsked { text, .. }
        | EventData::UserInput { text } => Some(text),
        EventData::TurnEnded { status, message } if *status != Status::Success => Some(message),
        _ => None,
    }
}

fn detail(event: &Event) -> String {
    match &event.data {
        EventData::ApprovalRequested {
            call,
            risk,
            preview,
            ..
        } => {
            format!(
                "{} · {}\n\n{}\n\n전달 인자\n{:#}",
                risk_label(*risk),
                call.name,
                preview,
                call.args
            )
        }
        EventData::ToolFinished { result, .. } => {
            let mut text = result.output.clone();
            if result.truncated {
                text.push_str("\n\n[출력 일부 생략]");
            }
            text
        }
        data => body(data)
            .map(str::to_owned)
            .unwrap_or_else(|| serde_json::to_string_pretty(event).unwrap_or_default()),
    }
}

// Open source through the same read-only tool as the CLI. No path or command
// from model prose gets handed to the operating system.
fn source_query(line: &str) -> Option<String> {
    let mut fields = line.splitn(3, ':');
    let path = fields.next()?;
    let n: usize = fields.next()?.parse().ok()?;
    fields.next()?;
    if n == 0
        || path.is_empty()
        || path
            .split(['/', '\\'])
            .any(|s| matches!(s, ".." | "." | ""))
    {
        return None;
    }
    let args = serde_json::json!({"path": path, "start": n.saturating_sub(8).max(1), "end": n.saturating_add(8)});
    Some(format!("/tool read_file {args}"))
}

// The descriptions provide an example object, sometimes followed by labels.
// Retain the argument types but never submit sample strings as real targets.
fn command_template(spec: &agent_core::ToolSpec, attachment: Option<&str>) -> String {
    let mut args = spec
        .description
        .find('{')
        .and_then(|start| {
            serde_json::Deserializer::from_str(&spec.description[start..])
                .into_iter::<serde_json::Map<String, serde_json::Value>>()
                .next()?
                .ok()
        })
        .unwrap_or_default();
    for (name, value) in &mut args {
        match value {
            serde_json::Value::String(s) if name == "path" => {
                *s = attachment.unwrap_or("").to_owned()
            }
            serde_json::Value::String(s) => s.clear(),
            serde_json::Value::Array(a) => a.clear(),
            serde_json::Value::Object(o) => o.clear(),
            _ => {}
        }
    }
    format!("/tool {} {}", spec.name, serde_json::Value::Object(args))
}

impl Desktop {
    pub fn transcript(&self, cx: &mut Context<Self>) -> AnyElement {
        let feed = div()
            .id("timeline")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(18.));
        let mut history = column().w_full().max_w(px(800.)).gap(px(5.));
        let hidden = self.log.len().saturating_sub(self.visible_events);
        if hidden > 0 {
            history = history.child(button("earlier", "이전 기록 더 보기").on_click(cx.listener(
                |this, _, _, cx| {
                    this.visible_events = this.visible_events.saturating_add(100);
                    cx.notify();
                },
            )));
        }
        for event in &self.log[hidden..] {
            let seq = event.seq;
            let (title, color) = event_title(&event.data);
            if let Some(text) = body(&event.data) {
                let user = matches!(
                    event.data,
                    EventData::TurnStarted { .. } | EventData::UserInput { .. }
                );
                history = history.child(
                    column()
                        .when(user, |c| c.items_end())
                        .gap(px(6.))
                        .py(px(8.))
                        .child(
                            row()
                                .gap(px(6.))
                                .when(!user, |r| r.child(icon(MARK, 17., color)))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(color))
                                        .child(title),
                                )
                                .child(
                                    button(("copy", seq as usize), "")
                                        .h(px(23.))
                                        .px(px(5.))
                                        .child(icon(COPY, 14., MUTED))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_event(seq, cx)
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(15.))
                                .line_height(px(24.))
                                .min_w(px(0.))
                                .max_w_full()
                                .when(user, |b| {
                                    b.rounded(px(13.)).px(px(16.)).py(px(11.)).bg(rgb(CONTROL))
                                })
                                .child(
                                    evidence::answer(event, &self.log)
                                        .unwrap_or_else(|| text.to_string()),
                                ),
                        ),
                );
            } else if self.expanded
                || matches!(
                    event.data,
                    EventData::ToolFinished { .. }
                        | EventData::TurnEnded { .. }
                        | EventData::ApprovalRequested { .. }
                )
            {
                let selected = self.pane == Pane::Event(seq);
                let glyph = match event.data {
                    EventData::TurnEnded {
                        status: Status::Success,
                        ..
                    } => CHECK,
                    EventData::ToolStarted { .. } | EventData::ToolFinished { .. } => CODE,
                    _ => RIGHT,
                };
                history = history.child(
                    row()
                        .id(("event", seq as usize))
                        .rounded(px(7.))
                        .px(px(8.))
                        .py(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(CONTROL)))
                        .when(selected, |r| r.bg(rgb(PANEL)))
                        .child(icon(glyph, 15., color))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(13.))
                                .text_color(rgb(color))
                                .child(title),
                        )
                        .child(icon(RIGHT, 13., MUTED))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.toggle(Pane::Event(seq), cx)),
                        ),
                );
            }
        }
        feed.child(div().flex().justify_center().child(history))
            .into_any_element()
    }

    fn copy_event(&mut self, seq: u64, cx: &mut Context<Self>) {
        if let Some(event) = self.log.iter().find(|event| event.seq == seq) {
            cx.write_to_clipboard(ClipboardItem::new_string(detail(event)));
            self.message = Some(("클립보드에 복사했습니다.".into(), false));
            cx.notify();
        }
    }

    pub fn toggle(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if let Some((_, seq)) = self.approval.as_ref() {
            self.pane = Pane::Event(*seq);
        } else if self.pane == pane {
            self.pane = Pane::Closed;
        } else {
            self.pane = pane;
        }
        cx.notify();
    }

    pub fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let (title, body) = match &self.pane {
            Pane::Closed => return div(),
            Pane::Session => ("세션 정보".to_string(), self.session_info(cx)),
            Pane::Tools => ("도구 목록".to_string(), self.tools(cx)),
            Pane::Event(seq) => {
                let Some(event) = self.log.iter().find(|event| event.seq == *seq) else { return div(); };
                (event_title(&event.data).0, self.event_detail(event, cx))
            }
            Pane::Delete => ("세션 삭제".into(), self.confirm("이 세션의 기록을 삭제합니다. 파일 변경은 그대로 유지됩니다.", "삭제", cx)),
            Pane::Restore(_) => ("파일 복원".into(), self.confirm("이 변경을 적용하기 전 상태로 되돌립니다. 이후에 수정한 파일은 복원을 중단합니다.", "복원", cx)),
        };
        column()
            .w(px(338.))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(rgb(BORDER))
            .bg(rgb(RAIL))
            .child(
                row()
                    .h(px(58.))
                    .px(px(14.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(self.approval.is_none(), |r| {
                        r.child(
                            button("close-panel", "")
                                .px(px(6.))
                                .child(icon(CLOSE, 16., SUB))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.toggle(Pane::Closed, cx)),
                                ),
                        )
                    }),
            )
            .child(body)
    }

    fn session_info(&self, cx: &mut Context<Self>) -> Div {
        let mut content = column()
            .gap(px(12.))
            .p(px(18.))
            .child(label("프로젝트"))
            .child(self.config.workspace.display().to_string())
            .child(label("데이터 폴더"))
            .child(self.config.data_dir.display().to_string())
            .child(label("프로세스 격리"))
            .child("운영체제 격리 없음 · 실행 전 승인 필요")
            .child(label("웹 요청"))
            .child(if self.config.web {
                "승인 후 사용"
            } else {
                "비활성화"
            });
        if let Some(id) = &self.session {
            content = content
                .child(label("세션 ID"))
                .child(id.clone())
                .child(label(format!("저장된 이벤트 {}개", self.log.len())));
            if !self.busy() {
                let fork = id.clone();
                let export = id.clone();
                content = content
                    .child(
                        button("fork", "현재 대화 분기")
                            .bg(rgb(CONTROL))
                            .child(icon(BRANCH, 15., SUB))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request(Request::Fork(fork.clone(), None), "대화 분기 중", cx)
                            })),
                    )
                    .child(
                        button("export", "JSON 복사")
                            .bg(rgb(CONTROL))
                            .child(icon(COPY, 15., SUB))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request(Request::Export(export.clone()), "내보내는 중", cx)
                            })),
                    )
                    .child(
                        button("file-export", "JSON 파일로 저장")
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, _, cx| this.export_file(cx))),
                    )
                    .child(
                        button("delete", "세션 삭제")
                            .text_color(rgb(RED))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Delete, cx))),
                    );
            }
        }
        div().flex_1().min_h(px(0.)).child(
            div()
                .id("session-info")
                .size_full()
                .overflow_y_scroll()
                .child(content),
        )
    }

    fn confirm(&self, message: &'static str, title: &'static str, cx: &mut Context<Self>) -> Div {
        column().p(px(18.)).gap(px(18.)).child(message).child(
            row()
                .child(
                    button("abort", "취소")
                        .bg(rgb(CONTROL))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Closed, cx))),
                )
                .child(
                    button("confirm", title)
                        .bg(rgb(0x4a2c32))
                        .text_color(rgb(RED))
                        .on_click(cx.listener(|this, _, _, cx| match &this.pane {
                            Pane::Delete => {
                                if let Some(id) = &this.session {
                                    this.request(Request::Delete(id.clone()), "삭제 중", cx)
                                }
                            }
                            Pane::Restore(id) => {
                                this.request(Request::Restore(id.clone()), "복원 중", cx)
                            }
                            _ => {}
                        })),
                ),
        )
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let mut tools = column().gap(px(8.)).p(px(14.)).child(label(
            "도구를 선택한 뒤 입력창에서 JSON 인자를 채워 주세요. 실행 시 권한을 확인합니다.",
        ));
        for (index, spec) in self.specs.iter().enumerate() {
            let prompt = command_template(spec, self.attachment.as_deref());
            let needs_edit = spec.risk != Risk::Read;
            tools = tools.child(
                column()
                    .id(("spec", index))
                    .rounded(px(9.))
                    .p(px(12.))
                    .gap(px(7.))
                    .bg(rgb(PANEL))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(CONTROL)))
                    .child(
                        row()
                            .justify_between()
                            .child(spec.name.clone())
                            .child(badge(
                                risk_label(spec.risk),
                                if spec.risk == Risk::Read { MINT } else { GOLD },
                                CONTROL,
                            )),
                    )
                    .child(label(spec.description.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.busy() {
                            return;
                        }
                        if !this.composer.read(cx).text().trim().is_empty() {
                            this.message = Some((
                                "현재 작성 중인 요청을 지우면 도구 입력 예시를 불러올 수 있습니다."
                                    .into(),
                                false,
                            ));
                            cx.notify();
                            return;
                        }
                        this.draft(&prompt, window, cx);
                        this.attachment = None;
                        if needs_edit && this.mode != Mode::Edit {
                            this.message = Some((
                                "이 도구는 ‘승인 후 편집’ 모드에서 사용할 수 있습니다.".into(),
                                false,
                            ));
                        } else if this.mode == Mode::Chat {
                            this.message = Some((
                                "이 도구는 ‘조회’ 모드에서 사용할 수 있습니다.".into(),
                                false,
                            ));
                        }
                        cx.notify();
                    })),
            );
        }
        div().flex_1().min_h(px(0.)).child(
            div()
                .id("tools")
                .size_full()
                .overflow_y_scroll()
                .child(tools),
        )
    }

    fn event_detail(&self, event: &Event, cx: &mut Context<Self>) -> Div {
        let seq = event.seq;
        let approval = self
            .approval
            .as_ref()
            .is_some_and(|(_, pending)| *pending == seq);
        let mut contents = column()
            .flex_1()
            .min_h(px(0.))
            .p(px(14.))
            .gap(px(12.))
            .child(
                row()
                    .justify_between()
                    .child(label(format!("기록 #{seq}")))
                    .child(
                        button("copy-detail", "복사")
                            .child(icon(COPY, 14., SUB))
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_event(seq, cx))),
                    ),
            );
        if approval {
            contents = contents
                .child(badge("1회 승인 필요", GOLD, CONTROL))
                .child(self.config.workspace.display().to_string())
                .child(label(
                    "운영체제 격리 없음 · 실행 대상과 외부 전송 내용을 확인하세요.",
                ));
        }
        let text = detail(event);
        let mut output = column()
            .font_family("Consolas")
            .text_size(px(13.))
            .line_height(px(20.));
        if let Some(report) = evidence::for_event(event, &self.log) {
            output = report.panel();
        } else if !self.busy()
            && matches!(&event.data, EventData::ToolFinished { name, result, .. } if name == "search_text" && result.success)
        {
            output = output.child(label("검색 결과를 누르면 주변 원문을 조회합니다.").mb(px(8.)));
            for (index, line) in text.lines().enumerate() {
                if let Some(prompt) = source_query(line) {
                    output = output.child(
                        div()
                            .id(("source", index))
                            .cursor_pointer()
                            .text_color(rgb(BLUE))
                            .py(px(5.))
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .hover(|s| s.bg(rgb(CONTROL)))
                            .child(line.to_owned())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let request = Request::Turn {
                                    session: this.session.clone(),
                                    prompt: prompt.clone(),
                                    mode: Mode::ReadOnly,
                                };
                                this.request(request, "원문 조회 중", cx);
                            })),
                    );
                } else {
                    output = output.child(line.to_owned());
                }
            }
        } else {
            output = output.child(text);
        }
        contents = contents.child(
            div()
                .id(("detail", seq as usize))
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .bg(rgb(CANVAS))
                .rounded(px(9.))
                .p(px(12.))
                .child(output),
        );
        if approval {
            return contents.child(
                row()
                    .justify_between()
                    .child(
                        button("stop", "중단")
                            .text_color(rgb(RED))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(
                        button("deny", "거부").bg(rgb(CONTROL)).on_click(
                            cx.listener(move |this, _, _, cx| this.resolve(seq, false, cx)),
                        ),
                    )
                    .child(
                        primary("allow", "한 번 허용").on_click(
                            cx.listener(move |this, _, _, cx| this.resolve(seq, true, cx)),
                        ),
                    ),
            );
        }
        if !self.busy() {
            if let EventData::ToolFinished { result, .. } = &event.data
                && let Some(id) = result.checkpoint.clone()
            {
                contents = contents.child(
                    button("restore", "이 변경 복원")
                        .bg(rgb(CONTROL))
                        .child(icon(HISTORY, 15., SUB))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle(Pane::Restore(id.clone()), cx)
                        })),
                );
            }
            if matches!(event.data, EventData::TurnEnded { .. })
                && let Some(id) = self.session.clone()
            {
                contents = contents.child(
                    button("branch-at", "이 시점에서 분기")
                        .bg(rgb(CONTROL))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.request(Request::Fork(id.clone(), Some(seq)), "대화 분기 중", cx)
                        })),
                );
            }
        }
        contents
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_links_use_bounded_line_ranges_not_file_contents() {
        let query = source_query("src/설정.rs:2: say: hello").unwrap();
        let args: serde_json::Value =
            serde_json::from_str(query.strip_prefix("/tool read_file ").unwrap()).unwrap();
        assert_eq!(
            args,
            serde_json::json!({"path":"src/설정.rs", "start":1, "end":10})
        );
        assert!(source_query("../outside:1: blocked").is_none());
        assert!(source_query("C:\\Windows\\test:1: blocked").is_none());
        assert!(source_query("No matches.").is_none());
    }
}

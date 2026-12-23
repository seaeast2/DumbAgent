use crate::{Desktop, Pane, Request, theme::*};
mod evidence;
use crate::{history, markdown, panels};
use agent_core::{Event, EventData, Mode, Risk, Status};
use gpui::{AnyElement, ClipboardItem, Div, FontWeight, div, prelude::*, px};

fn risk_label(risk: Risk) -> &'static str {
    match risk {
        Risk::Read => "조회",
        Risk::Write => "변경",
        Risk::Process => "프로세스",
        Risk::Network => "네트워크",
        Risk::External => "외부 동작",
    }
}

fn event_title(data: &EventData, recheck: bool) -> (String, u32) {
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
            stats,
            ..
        } => {
            let thinking = stats
                .as_ref()
                .and_then(|s| s["thinking_tokens"].as_u64())
                .filter(|n| *n > 0)
                .map(|n| format!("추론 {n}  ·  "))
                .unwrap_or_default();
            (
                format!(
                    "입력 {prompt_tokens}  ·  {thinking}출력 {completion_tokens} 토큰  ·  {:.1}초",
                    *elapsed_ms as f64 / 1000.0
                ),
                MUTED,
            )
        }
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
            if name == "web_search"
                && result.success
                && let Ok(data) = serde_json::from_str::<serde_json::Value>(&result.output)
                && let Some(hits) = data["content"].as_array()
            {
                return (
                    format!("웹 검색  ·  후보 {}건", hits.len()),
                    if hits.is_empty() { GOLD } else { MINT },
                );
            }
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
        Note { text } => (
            if let Some(summary) = text.strip_prefix("[deferred]") {
                format!("큰 본문 열기  ·  {}", ellipsis(summary, 80))
            } else {
                ellipsis(text, 80)
            },
            GOLD,
        ),
        TurnEnded {
            status,
            outcome: Some(outcome),
            ..
        } => {
            let (goal, color) = match outcome.state.as_str() {
                "achieved" => ("달성", MINT),
                "partial" => ("부분 완료", GOLD),
                "unmet" => ("미달", RED),
                _ => ("결과 불명", GOLD),
            };
            let reason = match status {
                Status::Cancelled => " · 취소됨",
                Status::Limit => " · 한도 도달",
                Status::Denied => " · 거부됨",
                Status::Failed => " · 작업 실패",
                Status::Success => "",
            };
            let prefix = if recheck {
                "재검사 필요  ·  당시 "
            } else if !outcome.checks.is_empty() {
                "당시 "
            } else {
                ""
            };
            (
                format!(
                    "{prefix}{goal}{reason}  ·  확인 {}  ·  미해결 {}",
                    outcome.satisfied.len(),
                    outcome.outstanding.len()
                ),
                if recheck && color == MINT {
                    GOLD
                } else {
                    color
                },
            )
        }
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
        EventData::AnswerReady { text, .. }
        | EventData::QuestionAsked { text, .. }
        | EventData::UserInput { text, .. } => Some(text),

        _ => None,
    }
}

// Each visible part of a turn gets one disclosure. A page can start mid-turn.
fn activities(events: &[Event]) -> impl Iterator<Item = (u64, &[Event])> {
    events
        .chunk_by(|a, b| a.turn_id == b.turn_id)
        .filter_map(|turn| {
            let first = turn.iter().find(|event| body(&event.data).is_none())?;
            Some((first.seq, turn))
        })
}

fn activity_summary(turn: &[Event], live: bool) -> (String, u32) {
    let mut models = 0;
    let mut tools = 0;
    let mut searches = 0;
    let mut pages = 0;
    let mut answered = false;
    let mut state = ("작업 기록".to_string(), MUTED);
    for event in turn {
        match &event.data {
            EventData::ModelStarted { .. } => models += 1,
            EventData::ToolStarted { call, .. } => match call.name.as_str() {
                "web_search" => searches += 1,
                "fetch_url" => pages += 1,
                _ => tools += 1,
            },
            EventData::AnswerReady { .. } => answered = true,
            EventData::TurnEnded {
                status, message, ..
            } if *status != Status::Success => {
                state = (
                    if answered && message.starts_with("웹 미확인") {
                        "원문 미확인".into()
                    } else {
                        ellipsis(&message.replace('\n', " "), 90)
                    },
                    if answered || *status != Status::Failed {
                        GOLD
                    } else {
                        RED
                    },
                );
            }
            _ => {}
        }
    }
    if live {
        let label = if turn
            .last()
            .is_some_and(|e| matches!(e.data, EventData::ModelStarted { .. }))
        {
            "생각 중…"
        } else {
            "작업 중"
        };
        state = (label.into(), MINT);
    }
    for (name, count) in [
        ("웹 검색", searches),
        ("원문 조회", pages),
        ("도구 실행", tools),
        ("모델 호출", models),
    ] {
        if count > 0 {
            state.0.push_str(&format!("  ·  {name} {count}회"));
        }
    }
    state
}

fn detail(event: &Event, recheck: bool) -> String {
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
        EventData::TurnEnded {
            status,
            message,
            outcome,
        } => {
            let mut text = format!("종료 · {status:?}");
            if recheck {
                text.push_str("\n재검사 필요 · 복원을 시도했거나 변경 파일이 당시와 같은지 확인할 수 없습니다. 이전 통과 기록은 현재 상태를 보증하지 않습니다.");
            } else if history::checked_outcome(event).is_some() {
                text.push_str(
                    "\n턴 종료 당시의 검사 기록입니다. 현재 상태는 다시 검사해 확인하세요.",
                );
            }
            text.push('\n');
            text.push_str(message);
            if let Some(result) = outcome {
                text.push_str(&format!("\n\n사용자 승인 대기 {} ms", result.approval_ms));
                for (label, items) in [
                    ("충족", &result.satisfied),
                    ("미해결", &result.outstanding),
                    ("변경 파일", &result.changed),
                    ("복원 참조", &result.checkpoints),
                ] {
                    if !items.is_empty() {
                        text.push_str(&format!("\n\n{label}\n{}", items.join("\n")));
                    }
                }
                if result.checks.is_empty()
                    && result
                        .contract
                        .as_ref()
                        .is_some_and(|c| c.verify || c.reproduce || c.regression)
                {
                    text.push_str("\n\n검사 실행 기록 없음");
                }
                for check in &result.checks {
                    let code = check
                        .exit_code
                        .map_or_else(|| "결과 불명".into(), |n| n.to_string());
                    let state = if check.current {
                        "턴 종료 당시 최종 입력"
                    } else {
                        "이전 입력 · 최종 상태 미검증"
                    };
                    text.push_str(&format!(
                        "\n\n{}\n{state} · 버전 {} · 종료 {code}",
                        check.command, check.input_version
                    ));
                    if let Some(count) = check.passed {
                        text.push_str(&format!(" · 통과 {count}건"));
                    }
                    if check.truncated {
                        text.push_str(" · 일부 생략");
                    }
                }
            }
            text
        }
        EventData::ModelFinished {
            prompt_tokens,
            completion_tokens,
            elapsed_ms,
            queue_ms,
            stats,
            finish_reason,
            ..
        } => {
            let metric = |name: &str| {
                stats
                    .as_ref()
                    .and_then(|s| s.get(name))
                    .filter(|v| v.is_number())
                    .map_or_else(|| "미측정".to_owned(), |v| v.to_string())
            };
            format!(
                "입력 {prompt_tokens} · 출력 {completion_tokens} 토큰\nThinking 토큰 {}\n완료 사유 {finish_reason}\n클라이언트 {elapsed_ms} ms · 대기 {queue_ms} ms\n\n서버 대기(ms) {}\n모델 로드(ms) {}\n첫 토큰(ms) {}\n토큰/초 {}\nCPU 레이어 {}\nGPU 레이어 {}\n재사용 토큰 {}",
                metric("thinking_tokens"),
                metric("queue_ms"),
                metric("text_load_ms"),
                metric("ttft_ms"),
                metric("decode_tps"),
                metric("cpu_layers"),
                metric("gpu_layers"),
                metric("reused_tokens")
            )
        }
        EventData::ToolFinished { result, name, .. } => {
            let mut text = if panels::process(name) {
                panels::plain(&result.output)
            } else {
                result.output.clone()
            };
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
    fn needs_recheck(&self, event: &Event) -> bool {
        self.checks.needs_recheck(&self.config.workspace, event)
    }

    fn display_title(&self, event: &Event) -> (String, u32) {
        match &event.data {
            EventData::ApprovalRequested {
                approval_id, call, ..
            } if self
                .approval
                .as_ref()
                .is_none_or(|(id, seq)| id != approval_id || *seq != event.seq) =>
            {
                (format!("검토 이력 · 응답 종료  ·  {}", call.name), MUTED)
            }
            EventData::QuestionAsked { question_id, .. }
                if self.question.as_ref() != Some(question_id) =>
            {
                ("질문 이력 · 응답 종료".into(), MUTED)
            }
            _ => event_title(&event.data, self.needs_recheck(event)),
        }
    }

    pub(crate) fn activity_expanded(&self, turn: &str) -> bool {
        self.expanded ^ self.activity_overrides.contains(turn)
    }

    pub(crate) fn toggle_all_activity(&mut self) {
        self.expanded = !self.expanded;
        self.activity_overrides.clear();
    }

    pub fn transcript(&self, cx: &mut Context<Self>) -> AnyElement {
        // Layout can grow without an event (images, composer height, streaming).
        // GPUI consumes the request once, when it knows the new content height.
        if self.at_bottom() {
            self.scroll.scroll_to_bottom();
        }
        let feed = div()
            .id("timeline")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|_, _, window, cx| {
                // The scroll handle is updated by GPUI after event dispatch.
                let desktop = cx.entity();
                window.defer(cx, move |_, cx| {
                    desktop.update(cx, |this, cx| this.acknowledge_page(cx));
                });
            }))
            .px(px(24.))
            .py(px(18.));
        let mut history = column().w_full().max_w(px(800.)).gap(px(5.));
        let page = self.page.range();
        let shown = &self.log[page.clone()];
        if let Some(first) = shown.first().filter(|e| e.seq > 1) {
            let before = first.seq;
            let id = first.session_id.clone();
            let count = if page.start == 0 {
                (before - 1).min(history::PAGE as u64) as usize
            } else {
                page.start.min(history::PAGE)
            };
            history =
                if page.start == 0 && self.busy() {
                    history.child(
                        row().h(px(32.)).flex_shrink_0().justify_center().child(
                            label("작업이 끝나면 이전 기록을 불러올 수 있습니다.").truncate(),
                        ),
                    )
                } else {
                    history.child(
                        button("earlier", "")
                            .child(format!("이전 기록 {count}개"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.session.as_ref() != Some(&id)
                                    || this
                                        .log
                                        .get(this.page.range().start)
                                        .is_none_or(|e| e.seq != before)
                                {
                                    return;
                                }
                                if this.page.older() {
                                    this.scroll.scroll_to_bottom();
                                    cx.notify();
                                } else {
                                    this.request(
                                        Request::Earlier(id.clone(), before),
                                        "이전 기록 조회 중",
                                        cx,
                                    );
                                }
                            })),
                    )
                };
        }
        let mut groups = activities(shown).peekable();
        for (index, event) in shown.iter().enumerate() {
            let seq = event.seq;
            let expanded = self.activity_expanded(&event.turn_id);
            if let Some((_, turn)) = groups.next_if(|(first, _)| *first == seq) {
                let id = event.turn_id.clone();
                let live = self.active_turn.as_ref() == Some(&id) && self.control.is_some();
                let (summary, color) = activity_summary(turn, live);
                history = history.child(
                    button(("activity", seq as usize), "")
                        .w_full()
                        .justify_start()
                        .child(icon(if expanded { DOWN } else { RIGHT }, 14., color))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(rgb(color))
                                .child(summary),
                        )
                        .child(label(if expanded { "접기" } else { "상세" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.activity_overrides.remove(&id) {
                                this.activity_overrides.insert(id.clone());
                            }
                            cx.notify();
                        })),
                );
            }
            // Declining a page load ends the turn without an AnswerReady.
            // Keep the already approved search snippet available locally.
            if matches!(
                event.data,
                EventData::TurnEnded {
                    status: Status::Denied,
                    ..
                }
            ) && let Some(request) = self.log[..page.start + index]
                .iter()
                .rev()
                .take_while(|e| e.turn_id == event.turn_id)
                .find(|e| matches!(e.data, EventData::ApprovalRequested { .. }))
                && let Some(preview) = evidence::search_preview(request, &self.log)
            {
                history = history.child(preview);
            }
            if !expanded && body(&event.data).is_none() {
                continue;
            }
            let (title, color) = self.display_title(event);
            if let Some(text) = body(&event.data) {
                let user = matches!(
                    event.data,
                    EventData::TurnStarted { .. } | EventData::UserInput { .. }
                );
                let mut content = if user {
                    div().child(text.to_owned())
                } else if let Some(summary) =
                    evidence::answer(event, &self.log[..page.start + index])
                {
                    div().child(summary)
                } else if matches!(event.data, EventData::AnswerReady { .. }) {
                    // A verified card already provides the URL and timestamp.
                    // Keep the full receipt in expanded history and clipboard.
                    let visible = if !expanded
                        && self.config.rich_content
                        && let EventData::AnswerReady {
                            presentation: Some(p),
                            ..
                        } = &event.data
                        && let Some((answer, receipt)) = text.rsplit_once("\n\n확인한 원문\n\n")
                        && let Some((cites, log)) = receipt.split_once("\n\n웹 요청 기록\n")
                        && !cites.is_empty()
                        && cites.lines().all(|line| {
                            p.sources.iter().any(|s| {
                                s.verified && line == format!("- <{}> · 조회 {}", s.url, s.at)
                            })
                        })
                        && log.lines().all(|l| {
                            l.starts_with("검색 요약 · ") || l.starts_with("열어 본 원문 · ")
                        }) {
                        answer
                    } else {
                        text
                    };
                    markdown::render(seq, &panels::plain(visible), cx)
                } else {
                    div().child(text.to_owned())
                };
                if let EventData::AnswerReady {
                    presentation: Some(p),
                    ..
                } = &event.data
                {
                    if self.config.rich_content {
                        content = content.child(self.rich_cards(event, p, cx));
                    } else {
                        let extra = p.text_fallback(text);
                        if !extra.is_empty() {
                            content = content.child(label(extra));
                        }
                    }
                }
                let contract = match &event.data {
                    EventData::TurnStarted { contract, .. }
                    | EventData::UserInput { contract, .. } => contract.as_ref(),
                    _ => None,
                };
                let header = row()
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
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_event(seq, cx))),
                    );
                #[cfg(target_os = "linux")]
                let header = header.when(
                    !self.busy()
                        && matches!(event.data, EventData::AnswerReady { .. })
                        && !text.trim().is_empty(),
                    |r| {
                        r.child(
                            button(("read-answer", seq as usize), "읽기")
                                .h(px(23.))
                                .px(px(6.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.read_answer(seq, window, cx)
                                })),
                        )
                    },
                );
                history = history.child(
                    column()
                        .when(user, |c| c.items_end())
                        .gap(px(6.))
                        .py(px(8.))
                        .child(header)
                        .child(
                            div()
                                .text_size(px(15.))
                                .line_height(px(24.))
                                .min_w(px(0.))
                                .max_w_full()
                                .when(user, |b| {
                                    b.rounded(px(13.)).px(px(16.)).py(px(11.)).bg(rgb(CONTROL))
                                })
                                .child(content),
                        )
                        .when_some(contract.filter(|_| expanded), |c, contract| {
                            c.child(label(format!(
                                "목표 v{}  ·  {}{}",
                                contract.version,
                                contract.steps.join(" → "),
                                if contract.forbidden.is_empty() {
                                    String::new()
                                } else {
                                    format!("\n제한  ·  {}", contract.forbidden.join(", "))
                                }
                            )))
                        }),
                );
            } else {
                let selected = self.pane == Pane::Event(seq);
                let glyph = match event.data {
                    EventData::TurnEnded {
                        status: Status::Success,
                        ..
                    } if !self.needs_recheck(event) => CHECK,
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
        if let (Some(first), Some(last)) = (shown.first(), shown.last())
            && page.end < self.log.len()
        {
            let count = (self.log.len() - page.end).min(history::PAGE);
            let id = last.session_id.clone();
            let after = last.seq;
            history = history.child(
                row()
                    .child(
                        label(format!("기록 {}–{}", first.seq, last.seq))
                            .flex_1()
                            .truncate(),
                    )
                    .child(
                        button("page-format", if self.expanded { "접기" } else { "펼치기" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_all_activity();
                                cx.notify();
                            })),
                    )
                    .child(
                        button("newer", "")
                            .child(format!("다음 기록 {count}개"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.session.as_ref() == Some(&id)
                                    && this.log[this.page.range()]
                                        .last()
                                        .is_some_and(|e| e.seq == after)
                                    && this.page.newer(this.log.len())
                                {
                                    this.follow_latest = false;
                                    this.scroll = Default::default();
                                    cx.notify();
                                }
                            })),
                    ),
            );
        } else if !self.stream.is_empty() {
            history = history.child(
                column()
                    .gap(px(6.))
                    .p(px(10.))
                    .child(label("응답 작성 중 · 미확정"))
                    .child(panels::plain(&self.stream)),
            );
        }
        feed.child(div().flex().justify_center().child(history))
            .into_any_element()
    }

    fn copy_event(&mut self, seq: u64, cx: &mut Context<Self>) {
        if let Some(event) = self.log.iter().find(|event| event.seq == seq) {
            let text = detail(event, self.needs_recheck(event));
            cx.write_to_clipboard(ClipboardItem::new_string(
                if let EventData::AnswerReady { presentation, .. } = &event.data {
                    let mut answer = panels::plain(&text);
                    if let Some(p) = presentation {
                        let extra = p.text_fallback(&answer);
                        if !extra.is_empty() {
                            answer.push('\n');
                            answer.push_str(&extra);
                        }
                    }
                    answer
                } else {
                    text
                },
            ));
            self.message = Some(("클립보드에 복사했습니다.".into(), false));
            cx.notify();
        }
    }

    pub fn toggle(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.page.dismiss_detail();
        if let Some((_, seq)) = self.approval.as_ref() {
            self.pane = Pane::Event(*seq);
        } else if self.pane == pane {
            self.pane = Pane::Closed;
        } else if let Pane::Event(seq) = &pane
            && let Some(e) = self.log.iter().find(|e| {
                e.seq == *seq
                    && (history::deferred(e)
                        || (!self.busy() && history::checked_outcome(e).is_some()))
            })
        {
            self.request(
                Request::Detail(e.session_id.clone(), *seq),
                "기록 본문 조회 중",
                cx,
            );
        } else {
            self.pane = pane;
        }
        cx.notify();
    }

    pub fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let (title, body) = match &self.pane {
            Pane::Closed => return div(),
            Pane::Files => ("프로젝트 파일".into(), self.files_panel(cx)),
            Pane::Source => ("원문".into(), self.source_panel(cx)),
            Pane::Import => ("외부 파일 검토".into(), self.import_panel(cx)),
            Pane::Terminal => ("명령 출력".into(), self.terminal_panel(cx)),
            Pane::Session => ("세션 정보".to_string(), self.session_info(cx)),
            Pane::Tools => ("도구 목록".to_string(), self.tools(cx)),
            Pane::Event(seq) => {
                let Some(event) = self.log.iter().find(|event| event.seq == *seq) else {
                    return div();
                };
                (self.display_title(event).0, self.event_detail(event, cx))
            }
            Pane::Delete => (
                "세션 삭제".into(),
                self.confirm(
                    "이 세션의 기록을 삭제합니다. 파일 변경은 그대로 유지됩니다.",
                    "삭제",
                    cx,
                ),
            ),
            Pane::Restore(_) => (
                "파일 복원".into(),
                column()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        div()
                            .id("restore-diff")
                            .p(px(14.))
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .font_family("Consolas")
                            .child(self.restore_preview.clone()),
                    )
                    .child(self.confirm(
                        "충돌한 파일은 그대로 두며 다른 파일은 복원될 수 있습니다. 복원 후에는 다시 검사하세요.",
                        "복원",
                        cx,
                    )),
            ),
        };
        column()
            .w(px(if self.split && matches!(self.pane, Pane::Event(_)) {
                452.
            } else {
                362.
            }))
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
        let limits = self.config.process_requirements;
        let process = if limits.workspace_only || limits.offline {
            "요청한 파일 또는 네트워크 격리 미지원 · 명령 실행 차단".to_owned()
        } else {
            format!(
                "파일·네트워크 격리 없음 · 매번 승인 필요\nCPU {} · 메모리 {}",
                limits
                    .cpu_seconds
                    .map_or("별도 한도 없음".to_owned(), |n| format!("{n}초")),
                limits
                    .memory_mib
                    .map_or("별도 한도 없음".to_owned(), |n| format!("{n} MiB"))
            )
        };
        let mut content = column()
            .gap(px(12.))
            .p(px(18.))
            .child(label("프로젝트"))
            .child(self.config.workspace.display().to_string())
            .child(label("데이터 폴더"))
            .child(self.config.data_dir.display().to_string())
            .child(label("프로세스 격리"))
            .child(process)
            .child(label("현재 권한"))
            .child(match self.mode {
                Mode::Chat => "대화 · 도구 사용 안 함",
                Mode::ReadOnly => "조회 전용",
                Mode::Edit => "도구별 승인 후 편집",
            })
            .child(label("웹 요청"))
            .child(self.web_status());
        if let Some(model) = &self.model_info {
            content = content.child(label("연결된 모델")).child(format!(
                "{} · {} · {}\n문맥 한도 {} 토큰",
                model.id,
                model.backend,
                if model.media {
                    "미디어 지원"
                } else {
                    "텍스트"
                },
                model.context
            ));
            if let Some(event) = self
                .log
                .iter()
                .rev()
                .find(|e| matches!(e.data, EventData::ModelFinished { .. }))
            {
                let model_name = self.log.iter().rev().find_map(|e| match &e.data {
                    EventData::ModelStarted { model }
                        if e.turn_id == event.turn_id && e.seq < event.seq =>
                    {
                        Some(model)
                    }
                    _ => None,
                });
                if let EventData::ModelFinished {
                    prompt_tokens,
                    completion_tokens,
                    stats,
                    ..
                } = &event.data
                    && model_name == Some(&model.id)
                    && *prompt_tokens > 0
                {
                    content = content.child(label(format!(
                        "마지막 추론 기준 잔여 문맥 약 {} 토큰",
                        model
                            .context
                            .saturating_sub(*prompt_tokens)
                            .saturating_sub(*completion_tokens)
                            .saturating_sub(
                                stats
                                    .as_ref()
                                    .and_then(|s| s["thinking_tokens"].as_u64())
                                    .unwrap_or(0) as usize
                            )
                    )));
                }
                content = content.child(detail(event, self.needs_recheck(event)));
            }
        }
        if let Some(id) = &self.session {
            content = content
                .child(label("세션 ID"))
                .child(id.clone())
                .child(label(format!(
                    "표시 {}개 · 최근 순번 #{}",
                    self.log.len(),
                    self.log.last().map_or(0, |e| e.seq)
                )));
            if !self.busy() {
                let pin = history::pinned(id, &self.prefs);
                let mut actions = row();
                for (title, pinned) in [
                    ("이름 저장", pin),
                    (if pin { "핀 해제" } else { "핀 고정" }, !pin),
                ] {
                    let key = id.clone();
                    actions = actions.child(button(title, title).bg(rgb(CONTROL)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let name = this.rename.read(cx).text().to_owned();
                            this.request(
                                Request::Metadata(key.clone(), name, pinned),
                                "표시 설정 저장 중",
                                cx,
                            );
                        }),
                    ));
                }
                content = content
                    .child(label("데스크톱 표시 이름"))
                    .child(div().bg(rgb(PANEL)).p(px(7.)).child(self.rename.clone()))
                    .child(actions);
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
            let needs_edit = !Mode::ReadOnly.allows_tool(spec);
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
        let text = detail(event, self.needs_recheck(event));
        let mut output = column()
            .font_family("Consolas")
            .text_size(px(13.))
            .line_height(px(20.));
        let trace = panels::trace(event, &self.log);
        if let EventData::ApprovalRequested { call, preview, .. } = &event.data
            && matches!(
                call.name.as_str(),
                "apply_patch" | "create_file" | "apply_changes"
            )
        {
            output = self.diff_panel(preview, &call.args, approval, cx);
        } else if let Some(report) = evidence::for_event(event, &self.log) {
            output = report.panel(cx);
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
        if approval && let Some(preview) = evidence::search_preview(event, &self.log) {
            output = output.child(preview);
        }
        if let Some(trace) = trace {
            output = column().gap(px(10.)).child(label(trace)).child(output);
        }
        if !self.busy()
            && let EventData::ToolFinished { name, result, .. } = &event.data
        {
            if name == "read_file"
                && result.success
                && let Some(call) = panels::call_for(event, &self.log)
                && let Some(path) = call.args["path"].as_str().map(str::to_owned)
            {
                let line = call.args["start"].as_u64().unwrap_or(1) as usize;
                let recorded = result.output.clone();
                output = column()
                    .gap(px(8.))
                    .child(
                        button("current", "현재 원문과 비교")
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request(
                                    Request::Source {
                                        path: path.clone(),
                                        line,
                                        recorded: Some(recorded.clone()),
                                    },
                                    "원문 비교 중",
                                    cx,
                                );
                            })),
                    )
                    .child(output);
            }
            if panels::process(name) {
                let terminal = result.output.clone();
                output = column()
                    .gap(px(8.))
                    .child(
                        button("open-terminal", "출력 검색")
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.terminal = terminal.clone();
                                this.toggle(Pane::Terminal, cx);
                            })),
                    )
                    .child(output);
            }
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
        if approval
            && let EventData::ApprovalRequested { call, .. } = &event.data
            && call.name == "apply_changes"
            && (self.selection_changed || self.selected_files != panels::selection(&call.args))
        {
            return contents.child(self.select_again(seq, &call.args, cx));
        }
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
                            this.request(
                                Request::PreviewRestore(id.clone()),
                                "복원 충돌 검사 중",
                                cx,
                            )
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
    use agent_core::{CheckRun, TaskOutcome, ToolExecutor};
    use std::{fs, path::Path};

    #[test]
    fn activity_is_grouped_per_turn_even_across_page_boundaries() {
        let mut rows = Vec::new();
        for turn in ["first", "next"] {
            for data in [
                EventData::TurnStarted {
                    contract: None,
                    prompt: "질문".into(),
                    mode: Mode::ReadOnly,
                },
                EventData::ModelStarted {
                    model: "qwen".into(),
                },
                EventData::ToolStarted {
                    call_id: "a".into(),
                    call: agent_core::ToolCall {
                        name: "web_search".into(),
                        args: serde_json::json!({}),
                    },
                },
                EventData::AnswerReady {
                    text: "답변".into(),
                    presentation: None,
                },
                checked_event(0).data,
            ] {
                rows.push(Event {
                    data,
                    seq: rows.len() as u64 + 1,
                    turn_id: turn.into(),
                    ..checked_event(0)
                });
            }
        }
        assert_eq!(
            activities(&rows).map(|(id, _)| id).collect::<Vec<_>>(),
            [2, 7]
        );
        assert_eq!(
            activities(&rows[2..]).map(|(id, _)| id).collect::<Vec<_>>(),
            [3, 7]
        );
        assert_eq!(rows.iter().filter(|e| body(&e.data).is_some()).count(), 4);
        let summary = activity_summary(&rows[..5], false).0;
        assert!(summary.contains("웹 검색 1회") && summary.contains("모델 호출 1회"));
    }

    fn checked_event(at: i64) -> Event {
        Event {
            schema_version: 1,
            session_id: "session".into(),
            turn_id: "turn".into(),
            seq: 7,
            timestamp_ms: at,
            data: EventData::TurnEnded {
                status: Status::Success,
                message: "완료".into(),
                outcome: Some(TaskOutcome {
                    state: "achieved".into(),
                    checks: vec![
                        CheckRun {
                            command: "first".into(),
                            current: false,
                            ..Default::default()
                        },
                        CheckRun {
                            command: "suite".into(),
                            current: true,
                            input_version: 2,
                            exit_code: Some(0),
                            passed: Some(3),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }),
            },
        }
    }

    #[test]
    fn restore_and_partial_failure_retire_previous_checks_without_changing_history() {
        let root = Path::new("project");
        let mut history = history::CheckHistory::default();
        let event = checked_event(9);
        let saved = serde_json::to_value(&event).unwrap();
        let text = detail(&event, false);
        assert!(!text.contains("현재 입력"));
        assert!(text.contains("턴 종료 당시 최종 입력"));
        assert!(text.contains("이전 입력 · 최종 상태 미검증"));
        assert!(!history.needs_recheck(root, &event));
        let (message, error) = history.restore_finished(root, 10, Ok("restored".into()));
        assert!(!error && message.contains("다시 실행"));
        history.reset_session();
        let recheck = history.needs_recheck(root, &event);
        assert!(recheck);
        let (title, color) = event_title(&event.data, recheck);
        assert!(title.starts_with("재검사 필요"));
        assert_eq!(color, GOLD);
        let text = detail(&event, recheck);
        assert!(text.contains("재검사 필요") && text.contains("통과 3건"));
        assert_eq!(serde_json::to_value(&event).unwrap(), saved);
        assert!(!history.needs_recheck(Path::new("other"), &event));
        let later = checked_event(11);
        assert!(!history.needs_recheck(root, &later));
        let (message, error) = history.restore_finished(root, 11, Err("conflict".into()));
        assert!(error && message.contains("conflict") && message.contains("일부 파일"));
        assert!(history.needs_recheck(root, &later));
        let mut unrelated = event;
        unrelated.data = EventData::Note { text: "log".into() };
        assert!(!history.needs_recheck(root, &unrelated));
    }

    #[test]
    fn restored_or_unreadable_files_are_detected_on_reopening_check_details() -> anyhow::Result<()>
    {
        let tmp = tempfile::tempdir()?;
        let workspace = tmp.path().join("workspace");
        fs::create_dir(&workspace)?;
        fs::write(workspace.join("first"), "new")?;
        fs::write(workspace.join("second"), "new")?;
        let runtime = dumbagent_runtime::Runtime::open(dumbagent_runtime::Config {
            workspace: workspace.clone(),
            data_dir: tmp.path().join("state"),
            ..Default::default()
        })?;
        let mut event = checked_event(1);
        let EventData::TurnEnded {
            outcome: Some(result),
            ..
        } = &mut event.data
        else {
            unreachable!()
        };
        result.changed = vec!["first".into(), "second".into()];
        for path in &result.changed {
            result
                .changed_sha256
                .insert(path.clone(), runtime.local().file_digest(path).unwrap());
        }
        assert!(!history::inputs_changed(&runtime, &event));
        fs::write(workspace.join("second"), "original")?;
        let mut history = history::CheckHistory::default();
        history.inspected(event.seq, history::inputs_changed(&runtime, &event));
        assert!(history.needs_recheck(&workspace, &event));
        history.reset_session();
        assert!(!history.needs_recheck(&workspace, &event));
        fs::remove_file(workspace.join("second"))?;
        assert!(history::inputs_changed(&runtime, &event));
        Ok(())
    }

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

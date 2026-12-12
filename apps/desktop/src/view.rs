use crate::{Desktop, Pane, Pick, Request, theme::*};
use agent_core::Mode;
use gpui::{AnyElement, Div, FontWeight, KeyDownEvent, Window, div, prelude::*, px, rgb};

impl Desktop {
    fn folder_name(&self) -> String {
        self.config
            .workspace
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.config.workspace.display().to_string())
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut history = column().gap(px(3.));
        for (index, session) in self.sessions.iter().enumerate() {
            let id = session.id.clone();
            let when = chrono::DateTime::from_timestamp_millis(session.updated_ms)
                .map(|time| time.with_timezone(&chrono::Local))
                .map(|time| {
                    let format = if time.date_naive() == chrono::Local::now().date_naive() {
                        "%H:%M"
                    } else {
                        "%m.%d"
                    };
                    time.format(format).to_string()
                })
                .unwrap_or_default();
            let active =
                Some(&id) == self.session.as_ref() && self.setup.is_none() && self.agenda.is_none();
            let folder = session
                .workspace
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            history = history.child(
                row()
                    .id(("session", index))
                    .rounded(px(9.))
                    .px(px(10.))
                    .py(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(CONTROL)))
                    .when(active, |r| r.bg(rgb(PANEL)))
                    .child(icon(CHAT, 15., if active { MINT } else { MUTED }))
                    .child(
                        column()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(rgb(if active { TEXT } else { SUB }))
                                    .child(ellipsis(&session.title, 100)),
                            )
                            .child(
                                row()
                                    .justify_between()
                                    .child(label(folder).truncate().flex_1())
                                    .child(label(when)),
                            ),
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_session(id.clone(), cx)),
                    ),
            );
        }
        if self.sessions.is_empty() {
            history = history.child(label("저장된 대화가 없습니다.").px(px(10.)).py(px(8.)));
        }
        column()
            .h_full()
            .w(px(234.))
            .flex_shrink_0()
            .px(px(14.))
            .bg(rgb(RAIL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .h(px(68.))
                    .px(px(7.))
                    .flex_shrink_0()
                    .child(icon(MARK, 29., MINT))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::BOLD)
                            .child("DumbAgent"),
                    ),
            )
            .child(
                row()
                    .id("new")
                    .justify_between()
                    .px(px(12.))
                    .h(px(39.))
                    .rounded(px(10.))
                    .flex_shrink_0()
                    .bg(rgb(CONTROL))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .child(row().child(icon(ADD, 18., MINT)).child("새 대화"))
                    .child(label("Ctrl N"))
                    .on_click(cx.listener(|this, _, window, cx| this.start_blank(window, cx))),
            )
            .child(
                button("agenda", "")
                    .mt(px(7.))
                    .justify_start()
                    .px(px(12.))
                    .when(self.agenda.is_some(), |r| r.bg(rgb(PANEL)))
                    .child(icon(HISTORY, 17., BLUE))
                    .child("예약 작업")
                    .on_click(cx.listener(|this, _, _, cx| this.show_schedule(None, cx))),
            )
            .child(label("프로젝트").mt(px(18.)).mb(px(5.)).px(px(9.)))
            .child(
                row()
                    .id("workspace")
                    .px(px(9.))
                    .h(px(37.))
                    .rounded(px(8.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(icon(FOLDER, 17., BLUE))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(self.folder_name()),
                    )
                    .child(icon(RIGHT, 15., MUTED))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.pick(Pick::Workspace, window, cx)),
                    ),
            )
            .child(
                row()
                    .justify_between()
                    .mt(px(13.))
                    .mb(px(4.))
                    .pl(px(9.))
                    .child(label("최근 대화"))
                    .child(
                        button("refresh", "")
                            .px(px(9.))
                            .child(icon(REFRESH, 15., MUTED))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.request(Request::Refresh, "목록 갱신 중", cx)
                            })),
                    ),
            )
            .child(
                div()
                    .id("sessions")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(history),
            )
            .child(
                column()
                    .gap(px(7.))
                    .py(px(15.))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        row()
                            .px(px(9.))
                            .child(icon(
                                CHIP,
                                16.,
                                if self.diagnosis.is_some() {
                                    MINT
                                } else {
                                    MUTED
                                },
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(rgb(SUB))
                                    .child(
                                        self.config
                                            .runner
                                            .model
                                            .clone()
                                            .unwrap_or_else(|| "자동 모델 선택".into()),
                                    ),
                            ),
                    )
                    .child(
                        button("settings", "")
                            .justify_start()
                            .px(px(9.))
                            .gap(px(9.))
                            .when(self.setup.is_some(), |b| b.bg(rgb(PANEL)))
                            .child(icon(SLIDERS, 16., SUB))
                            .child("설정 및 진단")
                            .on_click(cx.listener(|this, _, _, cx| this.settings(cx))),
                    ),
            )
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let title = self
            .sessions
            .iter()
            .find(|s| self.session.as_ref() == Some(&s.id))
            .map(|s| ellipsis(&s.title, 100))
            .unwrap_or_else(|| {
                if self.session.is_some() {
                    "작업 중"
                } else {
                    "새 대화"
                }
                .into()
            });
        row()
            .h(px(58.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(BORDER))
            .px(px(18.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(!self.log.is_empty(), |r| {
                r.child(
                    button(
                        "history",
                        if self.expanded {
                            "기록 접기"
                        } else {
                            "기록 펼치기"
                        },
                    )
                    .child(icon(if self.expanded { DOWN } else { RIGHT }, 13., MUTED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        cx.notify();
                    })),
                )
            })
            .child(
                button("catalog", "")
                    .when(self.pane == Pane::Tools, |b| b.bg(rgb(CONTROL)))
                    .child(icon(TOOL, 16., SUB))
                    .child("도구")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Tools, cx))),
            )
            .child(
                button("session", "")
                    .px(px(7.))
                    .when(self.pane == Pane::Session, |b| b.bg(rgb(CONTROL)))
                    .child(icon(PANEL_ICON, 17., SUB))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Session, cx))),
            )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let examples = [
            (
                SEARCH,
                BLUE,
                "프로젝트 탐색",
                "이 프로젝트의 디렉터리 구조와 주요 진입점을 찾아 설명해 줘.",
                Mode::ReadOnly,
            ),
            (
                CODE,
                MINT,
                "코드 검토",
                "Git 변경 내용을 읽고 버그가 생길 수 있는 부분을 파일과 줄 번호로 알려 줘.",
                Mode::ReadOnly,
            ),
            (
                CHAT,
                GOLD,
                "아이디어 정리",
                "다음 아이디어를 목표, 우선순위, 실행 단계로 정리해 줘.\n",
                Mode::Chat,
            ),
        ];
        let mut cards = column().w_full().gap(px(7.)).mt(px(20.));
        for (path, color, title, prompt, mode) in examples {
            cards = cards.child(
                row()
                    .id(title)
                    .h(px(46.))
                    .gap(px(12.))
                    .px(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(CONTROL)).border_color(rgb(HOVER)))
                    .child(icon(path, 17., color))
                    .child(div().flex_1().text_color(rgb(SUB)).child(title))
                    .child(icon(RIGHT, 15., MUTED))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.busy() {
                            return;
                        }
                        this.mode = mode;
                        this.draft(prompt, window, cx);
                        cx.notify();
                    })),
            );
        }
        let center = column()
            .items_center()
            .max_w(px(432.))
            .w_full()
            .gap(px(10.))
            .child(icon(MARK, 44., MINT))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(25.))
                    .child("무엇을 도와드릴까요?"),
            )
            .child(
                row()
                    .gap(px(6.))
                    .child(badge("LOCAL", MINT, TINT))
                    .child(label(if self.config.runner.endpoint.is_some() {
                        "기존 서버 연결 방식"
                    } else {
                        "DumbRunner 직접 실행 방식"
                    })),
            )
            .when(self.diagnosis.is_none(), |col| {
                col.child(
                    button("runner-guide", "러너 설정 및 시험")
                        .text_color(rgb(BLUE))
                        .child(icon(RIGHT, 14., BLUE))
                        .on_click(cx.listener(|this, _, _, cx| this.settings(cx))),
                )
            })
            .child(cards);
        div()
            .id("welcome")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(
                column()
                    .min_h_full()
                    .items_center()
                    .justify_center()
                    .p(px(22.))
                    .child(center),
            )
            .into_any_element()
    }

    fn composer(&self, cx: &mut Context<Self>) -> Div {
        let mut modes = row().gap(px(1.));
        for (mode, name) in [
            (Mode::Chat, "대화"),
            (Mode::ReadOnly, "조회"),
            (Mode::Edit, "승인 후 편집"),
        ] {
            modes = modes.child(
                button(name, name)
                    .px(px(8.))
                    .h(px(29.))
                    .text_size(px(12.))
                    .when(self.mode == mode, |b| b.bg(rgb(TINT)).text_color(rgb(MINT)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.busy() {
                            this.mode = mode;
                            cx.notify();
                        }
                    })),
            );
        }
        let mut composer = column().w_full().max_w(px(800.)).gap(px(10.));
        if self.busy() {
            composer = composer.child(
                row()
                    .px(px(4.))
                    .child(icon(HISTORY, 15., GOLD))
                    .child(
                        label(self.status.clone())
                            .truncate()
                            .flex_1()
                            .text_color(rgb(GOLD)),
                    )
                    .when(self.control.is_some() && self.approval.is_none(), |r| {
                        r.child(label(if self.question.is_some() {
                            "답변 보내기"
                        } else {
                            "추가 지시 가능"
                        }))
                    }),
            );
        }
        let mut input = column()
            .rounded(px(17.))
            .border_1()
            .border_color(rgb(0x3c424d))
            .bg(rgb(PANEL))
            .px(px(14.))
            .pt(px(12.))
            .pb(px(10.))
            .gap(px(8.));
        if let Some(path) = &self.attachment {
            input = input.child(
                row()
                    .child(icon(ATTACH, 14., MINT))
                    .child(label(path.clone()).truncate().flex_1())
                    .child(button("detach", "").child(icon(CLOSE, 14., SUB)).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.attachment = None;
                            cx.notify();
                        }),
                    )),
            );
        }
        let controls = row()
            .justify_between()
            .gap(px(4.))
            .child(
                row()
                    .gap(px(3.))
                    .child(
                        button("attach", "")
                            .px(px(7.))
                            .child(icon(ATTACH, 17., SUB))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick(Pick::Attachment, window, cx)
                            })),
                    )
                    .child(modes),
            )
            .child(
                row()
                    .gap(px(5.))
                    .when(self.busy(), |r| {
                        r.child(
                            button("cancel", "")
                                .size(px(31.))
                                .px(px(0.))
                                .bg(rgb(CONTROL))
                                .child(icon(STOP, 19., RED))
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                    })
                    .when(
                        !self.busy() || (self.control.is_some() && self.approval.is_none()),
                        |r| {
                            r.child(
                                primary("send", "")
                                    .size(px(31.))
                                    .px(px(0.))
                                    .rounded(px(10.))
                                    .child(icon(UP, 19., RAIL))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                    ),
                            )
                        },
                    ),
            );
        composer = composer
            .child(input.child(self.composer.clone()).child(controls))
            .child(
                row()
                    .justify_between()
                    .px(px(3.))
                    .child(label(if self.config.web {
                        "웹 요청 승인 필요"
                    } else {
                        "웹 사용 안 함"
                    }))
                    .child(label("프로세스 격리 없음")),
            );
        div()
            .flex()
            .justify_center()
            .flex_shrink_0()
            .px(px(22.))
            .pt(px(12.))
            .pb(px(16.))
            .child(composer)
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" if self.busy() => self.cancel(cx),
            "escape" if self.setup.is_some() || self.agenda.is_some() => {
                self.close_settings(window, cx)
            }
            "escape" => self.toggle(Pane::Closed, cx),
            "n" if event.keystroke.modifiers.control => self.start_blank(window, cx),
            "tab" if event.keystroke.modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main = if let Some(setup) = &self.setup {
            self.render_settings(setup, cx)
        } else if let Some(agenda) = &self.agenda {
            self.render_agenda(agenda, cx)
        } else {
            let feed = if self.log.is_empty() {
                self.welcome(cx)
            } else {
                self.transcript(cx)
            };
            column()
                .size_full()
                .child(self.header(cx))
                .child(feed)
                .child(self.composer(cx))
        };
        let mut center = column().flex_1().min_w(px(0.)).h_full();
        if let Some((message, error)) = &self.message {
            center = center.child(
                row()
                    .px(px(18.))
                    .py(px(7.))
                    .bg(rgb(if *error { 0x412a30 } else { TINT }))
                    .child(
                        div()
                            .id("notice")
                            .max_h(px(100.))
                            .flex_1()
                            .overflow_y_scroll()
                            .text_size(px(13.))
                            .text_color(rgb(if *error { RED } else { MINT }))
                            .child(message.clone()),
                    )
                    .child(button("dismiss", "").child(icon(CLOSE, 16., SUB)).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.message = None;
                            cx.notify();
                        }),
                    )),
            );
        }
        div()
            .size_full()
            .flex()
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .on_key_down(cx.listener(Self::key))
            .child(self.sidebar(cx))
            .child(center.child(div().flex_1().min_h(px(0.)).child(main)))
            .when(self.setup.is_none() && self.pane != Pane::Closed, |root| {
                root.child(self.inspector(cx))
            })
    }
}

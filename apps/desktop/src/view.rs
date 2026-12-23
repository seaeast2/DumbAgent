use crate::history::{pinned, title as session_title};
use crate::{Desktop, Pane, Pick, Request, theme::*};
use agent_core::Mode;
use gpui::{
    AnyElement, Div, ExternalPaths, Focusable, FontWeight, KeyDownEvent, Window, div, prelude::*,
    px,
};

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
        let term = self.filter.read(cx).text().trim().to_lowercase();
        let mut sessions: Vec<_> = self
            .sessions
            .iter()
            .filter(|s| {
                term.is_empty()
                    || session_title(s, &self.prefs).to_lowercase().contains(&term)
                    || s.workspace.to_string_lossy().to_lowercase().contains(&term)
            })
            .collect();
        sessions.sort_by_key(|s| !pinned(&s.id, &self.prefs));
        for (index, session) in sessions.into_iter().enumerate() {
            let title = session_title(session, &self.prefs);
            let display = if pinned(&session.id, &self.prefs) {
                format!("★  {title}")
            } else {
                title
            };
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
                                    .child(ellipsis(&display, 100)),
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
                    .when(self.sidebar_open, |r| {
                        r.child(
                            button("rail-close", "")
                                .child(icon(CLOSE, 15., SUB))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar_open = false;
                                    cx.notify();
                                })),
                        )
                    })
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
            .when(
                cfg!(windows)
                    && self.ready
                    && !self.busy()
                    && self.setup.is_none()
                    && self.agenda.is_none(),
                |rail| {
                    #[cfg(windows)]
                    let rail = rail.child(
                        button("manual-shell", "")
                            .justify_start()
                            .px(px(12.))
                            .child(icon(CODE, 17., BLUE))
                            .child("직접 셸")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.manual_open(window, cx)),
                            ),
                    );
                    rail
                },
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
                    .p(px(7.))
                    .bg(rgb(CANVAS))
                    .rounded(px(7.))
                    .mb(px(7.))
                    .child(self.filter.clone()),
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
                        row()
                            .justify_between()
                            .child(
                                button(
                                    "theme",
                                    if light() {
                                        "어두운 테마"
                                    } else {
                                        "밝은 테마"
                                    },
                                )
                                .on_click(cx.listener(
                                    |_, _, window, cx| {
                                        toggle_light();
                                        window.refresh();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(button("browse", "파일").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.sidebar_open = false;
                                    this.request(
                                        Request::Directory(String::new()),
                                        "파일 목록 조회 중",
                                        cx,
                                    );
                                },
                            ))),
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

    fn header(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let jump = self
            .page
            .jump_label(self.log.len(), self.question.is_some());
        let show_expand = jump.is_none() && !self.log.is_empty();
        let title = self
            .sessions
            .iter()
            .find(|s| self.session.as_ref() == Some(&s.id))
            .map(|s| ellipsis(&session_title(s, &self.prefs), 100))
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
            .when(narrow, |r| {
                r.child(
                    button("rail-open", "목록").on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_open = true;
                        cx.notify();
                    })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when_some(jump, |r, label| {
                r.child(
                    button("latest", "")
                        .text_color(rgb(MINT))
                        .child(label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.jump_latest();
                            if this.question.is_some() {
                                window.focus(&this.composer.focus_handle(cx), cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .when(show_expand, |r| {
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
                        this.toggle_all_activity();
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        let title = this
                            .sessions
                            .iter()
                            .find(|s| Some(&s.id) == this.session.as_ref())
                            .map(|s| session_title(s, &this.prefs))
                            .unwrap_or_default();
                        this.rename
                            .update(cx, |field, cx| field.set(&title, window, cx));
                        this.toggle(Pane::Session, cx);
                    })),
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
                    } else if self.config.runner.llama_cpp {
                        "llama.cpp 직접 실행 방식"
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

    pub(crate) fn web_status(&self) -> &'static str {
        if self.mode == Mode::Chat {
            "대화 모드 · 웹 도구 사용 안 함"
        } else if !self.config.web {
            "설정에서 웹 사용 꺼짐"
        } else if self.config.search_endpoint.is_none() {
            "검색 서버 미설정 · 원문만 승인 후 조회"
        } else if self.mode == Mode::ReadOnly && self.config.desktop_auto_web {
            "웹 자동 승인 · 검색 및 결과 원문"
        } else {
            "웹 검색·원문 조회 시 각각 승인"
        }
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
        if let Some(guard) = &self.desktop_stop {
            composer = composer.child(if guard.is_cancelled() {
                row().child(badge("PC 조작 중지됨", RED, CONTROL))
            } else {
                row()
                    .justify_between()
                    .child(label("전역 중지  Ctrl + Alt + F9").text_color(rgb(GOLD)))
                    .child(
                        button("global-stop", "PC 조작 중지")
                            .text_color(rgb(RED))
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(guard) = &this.desktop_stop {
                                    guard.cancel();
                                }
                            })),
                    )
            });
        }
        #[cfg(target_os = "linux")]
        if self.voice.active || (self.voice.menu && !self.busy()) {
            composer = composer.child(self.voice_row(cx));
        }
        if self.busy() && !self.voice_active() {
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
                    .when(self.control.is_some(), |r| {
                        r.child(label(if self.question.is_some() {
                            "답변 보내기"
                        } else {
                            if self.approval.is_some() {
                                "추가 지시 시 승인 취소"
                            } else {
                                "추가 지시 가능"
                            }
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
                    .when(
                        self.config.rich_content && crate::rich::supported(path) && !self.busy(),
                        |r| {
                            r.child(button("offline-view", "보기").on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(path) = &this.attachment {
                                        this.choose_photos(
                                            vec![this.config.workspace.join(path)],
                                            cx,
                                        );
                                    }
                                },
                            )))
                        },
                    )
                    .when_some(
                        crate::media_action(path)
                            .filter(|_| self.mode != Mode::Chat && !self.busy()),
                        |row, action| {
                            row.child(primary("media-run", action.label()).on_click(cx.listener(
                                |this, _, window, cx| this.submit_input(true, window, cx),
                            )))
                        },
                    )
                    .child(button("detach", "").child(icon(CLOSE, 14., SUB)).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.attachment = None;
                            cx.notify();
                        }),
                    )),
            );
        }
        if self.config.rich_content && !self.rich.files.is_empty() {
            input = input.child(self.photo_selection(cx));
        }
        let actions = row().gap(px(5.));
        #[cfg(target_os = "linux")]
        let actions = actions.when(
            self.ready && !self.busy() && self.rich.files.is_empty(),
            |r| {
                r.child(
                    button("voice-menu", "음성")
                        .px(px(6.))
                        .text_color(rgb(if self.voice.menu { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.voice.menu = !this.voice.menu;
                            cx.notify();
                        })),
                )
            },
        );
        let controls = row()
            .justify_between()
            .gap(px(4.))
            .when(!self.voice_active(), |r| {
                r.child(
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
                        .when(self.config.rich_content, |r| {
                            r.child(button("choose-photos", "사진").on_click(cx.listener(
                                |this, _, window, cx| this.pick(Pick::Photos, window, cx),
                            )))
                        })
                        .child(modes),
                )
            })
            .child(
                actions
                    .when(self.busy() && !self.voice_active(), |r| {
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
                        !self.voice_active()
                            && self.rich.files.is_empty()
                            && (!self.busy() || self.control.is_some()),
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
                    .child(label(self.web_status()))
                    .when(self.terminal_live || !self.terminal.is_empty(), |r| {
                        r.child(button("output", "명령 출력").h(px(21.)).on_click(
                            cx.listener(|this, _, _, cx| this.toggle(Pane::Terminal, cx)),
                        ))
                    })
                    .child(label("격리 미적용")),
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
        #[cfg(target_os = "linux")]
        if event.keystroke.key == "escape" && (self.voice.active || self.voice.menu) {
            self.voice.menu = false;
            if self.voice.active {
                self.cancel(cx);
            }
            cx.notify();
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" if self.sidebar_open => {
                self.sidebar_open = false;
                cx.notify();
            }
            "b" if event.keystroke.modifiers.control && self.approval.is_none() => {
                self.sidebar_open = !self.sidebar_open;
                cx.notify();
            }
            "l" if event.keystroke.modifiers.control => {
                window.focus(&self.composer.focus_handle(cx), cx)
            }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content(window, cx);
        // GNOME Wayland leaves window decorations to the client.
        #[cfg(target_os = "linux")]
        if !window.is_fullscreen()
            && let gpui::Decorations::Client { tiling } = window.window_decorations()
        {
            return column()
                .size_full()
                .child(titlebar(window))
                .child(content.flex_1().min_h(px(0.)))
                .when(!window.is_maximized(), |root| resize_handles(root, tiling));
        }
        content
    }
}

#[cfg(target_os = "linux")]
fn resize_handles(root: Div, tiled: gpui::Tiling) -> Div {
    use gpui::{CursorStyle as Cursor, MouseButton, ResizeEdge as Edge};

    // Paint above the title bar and the scrollable panes. The compositor owns
    // the drag and enforces the window's minimum size and tiling constraints.
    let edge = px(5.);
    let corner = px(11.);
    let handle = |side: Edge, cursor| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(side);
            },
        )
    };
    root.when(!tiled.top, |r| {
        r.child(
            handle(Edge::Top, Cursor::ResizeUpDown)
                .top_0()
                .left_0()
                .right_0()
                .h(edge),
        )
    })
    .when(!tiled.bottom, |r| {
        r.child(
            handle(Edge::Bottom, Cursor::ResizeUpDown)
                .bottom_0()
                .left_0()
                .right_0()
                .h(edge),
        )
    })
    .when(!tiled.left, |r| {
        r.child(
            handle(Edge::Left, Cursor::ResizeLeftRight)
                .left_0()
                .top_0()
                .bottom_0()
                .w(edge),
        )
    })
    .when(!tiled.right, |r| {
        r.child(
            handle(Edge::Right, Cursor::ResizeLeftRight)
                .right_0()
                .top_0()
                .bottom_0()
                .w(edge),
        )
    })
    .when(!tiled.top && !tiled.left, |r| {
        r.child(
            handle(Edge::TopLeft, Cursor::ResizeUpLeftDownRight)
                .top_0()
                .left_0()
                .size(corner),
        )
    })
    .when(!tiled.top && !tiled.right, |r| {
        r.child(
            handle(Edge::TopRight, Cursor::ResizeUpRightDownLeft)
                .top_0()
                .right_0()
                .size(corner),
        )
    })
    .when(!tiled.bottom && !tiled.left, |r| {
        r.child(
            handle(Edge::BottomLeft, Cursor::ResizeUpRightDownLeft)
                .bottom_0()
                .left_0()
                .size(corner),
        )
    })
    .when(!tiled.bottom && !tiled.right, |r| {
        r.child(
            handle(Edge::BottomRight, Cursor::ResizeUpLeftDownRight)
                .bottom_0()
                .right_0()
                .size(corner),
        )
    })
}

#[cfg(target_os = "linux")]
fn titlebar(window: &Window) -> Div {
    use gpui::MouseButton;

    let controls = window.window_controls();
    let button_width = 42.;
    let controls_width =
        button_width * (1 + controls.minimize as u8 + controls.maximize as u8) as f32;
    let control = |id: &'static str, path: &str, hover| {
        row()
            .id(id)
            .w(px(button_width))
            .h_full()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(hover)))
            .child(icon(path, 17., TEXT))
    };
    let maximize = if window.is_maximized() {
        "M4 8h12v12H4ZM8 8V4h12v12h-4"
    } else {
        "M5 5h14v14H5Z"
    };
    row()
        .w_full()
        .h(px(36.))
        .flex_shrink_0()
        .gap_0()
        .bg(rgb(RAIL))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
            row()
                .flex_1()
                .h_full()
                .pl(px(controls_width))
                .justify_center()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(SUB))
                .child("DumbAgent")
                .on_mouse_down(MouseButton::Left, move |event, window, _| {
                    if event.click_count == 2 && controls.maximize {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .when(controls.window_menu, |bar| {
                    bar.on_mouse_down(MouseButton::Right, |event, window, _| {
                        window.show_window_menu(event.position);
                    })
                }),
        )
        .when(controls.minimize, |bar| {
            bar.child(
                control("window-minimize", "M5 17h14", HOVER)
                    .on_click(|_, window, _| window.minimize_window()),
            )
        })
        .when(controls.maximize, |bar| {
            bar.child(
                control("window-maximize", maximize, HOVER)
                    .on_click(|_, window, _| window.zoom_window()),
            )
        })
        .child(
            control("window-close", CLOSE, 0x4a2c32)
                .on_click(|_, window, _| window.remove_window()),
        )
}

impl Desktop {
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        #[cfg(windows)]
        if let Some(manual) = &self.manual {
            return self.manual_panel(manual, cx);
        }
        self.rich.release(window);
        if self.rich.viewer.is_some() {
            return self.photo_viewer(cx);
        }
        let panel = self.setup.is_none() && self.agenda.is_none() && self.pane != Pane::Closed;
        let width = window.viewport_size().width;
        let narrow = width < px(if panel { 1100. } else { 780. });
        let sidebar = !narrow || self.sidebar_open;
        let single = width < px(840.);
        let show_pane = panel && !(narrow && self.sidebar_open);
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
                .child(self.header(narrow, cx))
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
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if this.busy() || this.setup.is_some() || this.agenda.is_some() {
                    return;
                }
                if let [path] = paths.0.as_slice() {
                    this.apply_path(Pick::Attachment, path.clone(), window, cx);
                } else if this.config.rich_content {
                    this.choose_photos(paths.0.to_vec(), cx);
                } else {
                    this.message = Some(("한 번에 파일 하나를 첨부하세요.".into(), true));
                    cx.notify();
                }
            }))
            .when(sidebar, |root| root.child(self.sidebar(cx)))
            .when(
                !(single && show_pane) && !(narrow && self.sidebar_open),
                |root| root.child(center.child(div().flex_1().min_h(px(0.)).child(main))),
            )
            .when(show_pane, |root| {
                root.child(self.inspector(cx).when(single, |p| p.flex_1()))
            })
    }
}

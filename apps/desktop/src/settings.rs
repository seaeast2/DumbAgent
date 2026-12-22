use crate::{Desktop, Input, Pane, Pick, Request, theme::*};
use dumbagent_runtime::{Config, LOCAL_SEARXNG_ENDPOINT};
use gpui::{App, Div, Entity, Focusable, FontWeight, Window, div, prelude::*, px};

pub struct Settings {
    pub worker: Option<Box<crate::worker::Report>>,
    pub review: Option<crate::worker::Action>,
    attach: bool,
    exe: Entity<Input>,
    file: Entity<Input>,
    endpoint: Entity<Input>,
    model: Entity<Input>,
    web: bool,
    agent_loop: bool,
    rich_content: bool,
    search: Entity<Input>,
}

impl Settings {
    pub fn new(config: &Config, cx: &mut Context<Desktop>) -> Self {
        let mut field = |value, hint| cx.new(|cx| Input::new(value, hint, false, cx));
        let runner = &config.runner;
        Self {
            worker: None,
            review: None,
            attach: runner.endpoint.is_some(),
            exe: field(
                runner.exe.display().to_string(),
                if cfg!(windows) {
                    "DumbRunner.exe"
                } else {
                    "DumbRunner"
                },
            ),
            file: field(
                runner.config.display().to_string(),
                "서버 모델 설정 파일 (.json)",
            ),
            endpoint: field(
                runner
                    .endpoint
                    .clone()
                    .unwrap_or_else(|| "http://127.0.0.1:1234".into()),
                "로컬 서버 주소",
            ),
            model: field(
                runner.model.clone().unwrap_or_default(),
                "비워 두면 텍스트 모델 자동 선택",
            ),
            web: config.web,
            agent_loop: config.agent_loop,
            rich_content: config.rich_content,
            search: field(
                config.search_endpoint.clone().unwrap_or_default(),
                "검색 서버 주소",
            ),
        }
    }

    fn apply(&self, mut config: Config, cx: &App) -> Config {
        let text = |field: &Entity<Input>| field.read(cx).text().trim().to_owned();
        let optional = |value: String| (!value.is_empty()).then_some(value);
        config.runner.exe = text(&self.exe).into();
        config.runner.config = text(&self.file).into();
        config.runner.endpoint = self.attach.then(|| text(&self.endpoint));
        config.runner.model = optional(text(&self.model));
        config.web = self.web;
        config.agent_loop = self.agent_loop;
        config.rich_content = self.rich_content;
        config.search_endpoint = optional(text(&self.search));
        config
    }
}

impl Desktop {
    pub fn settings(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.pane = Pane::Closed;
        self.sidebar_open = false;
        self.agenda = None;
        self.setup = Some(Settings::new(&self.config, cx));
        cx.notify();
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup = None;
        self.agenda = None;
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    fn display_only(&self, setup: &Settings, cx: &App) -> bool {
        if !self.ready || self.config.rich_content == setup.rich_content {
            return false;
        }
        let mut config = setup.apply(self.config.clone(), cx);
        config.rich_content = self.config.rich_content;
        matches!((serde_json::to_value(config),serde_json::to_value(&self.config)),(Ok(a),Ok(b)) if a==b)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if let Some(setup) = &self.setup {
            let config = setup.apply(self.config.clone(), cx);
            if self.display_only(setup, cx) {
                self.open(config, self.session.clone(), true, cx);
                return;
            }
            self.request(
                Request::Configure(Box::new(config), self.session.clone()),
                "러너 연결 및 시험 추론 중",
                cx,
            );
        }
    }

    pub fn render_settings(&self, setup: &Settings, cx: &mut Context<Self>) -> Div {
        let field = |name: &'static str, input: &Entity<Input>, browse: Option<&'static str>| {
            let input = input.clone();
            column().gap(px(6.)).child(label(name)).child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .rounded(px(8.))
                            .px(px(12.))
                            .py(px(8.))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(RAIL))
                            .child(input.clone()),
                    )
                    .when_some(browse, |row, id| {
                        row.child(button(id, "찾기").bg(rgb(CONTROL)).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.pick(Pick::Field(input.clone()), window, cx)
                            },
                        )))
                    }),
            )
        };
        let connection = row().gap(px(4.)).children(
            [(false, "직접 실행"), (true, "기존 서버 연결")]
                .into_iter()
                .map(|(attach, name)| {
                    button(name, name)
                        .when(attach == setup.attach, |b| {
                            b.bg(rgb(TINT)).text_color(rgb(MINT))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.attach = attach;
                            }
                            cx.notify();
                        }))
                }),
        );
        let editor = column()
            .gap(px(18.))
            .w_full()
            .max_w(px(700.))
            .px(px(36.))
            .py(px(24.))
            .child(
                row().child(icon(CHIP, 20., MINT)).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(19.))
                        .child("DumbRunner"),
                ),
            )
            .child(connection)
            .when(setup.attach, |col| {
                col.child(field("서버 주소 · 루프백 전용", &setup.endpoint, None))
            })
            .when(!setup.attach, |col| {
                col.child(field("실행 파일", &setup.exe, Some("exe")))
                    .child(field("러너 설정 파일", &setup.file, Some("runner-config")))
            })
            .child(field("모델 ID", &setup.model, None))
            .child(
                row().justify_between().child(
                    column().gap(px(4.)).child("사진과 웹 출처 카드")
                        .child(label("선택한 사진과 출처를 대화에 표시합니다. 사진 보관은 별도로 선택합니다.")),
                ).child(
                    button("rich-content", if setup.rich_content { "켜짐" } else { "꺼짐" })
                        .bg(rgb(if setup.rich_content { TINT } else { CONTROL }))
                        .text_color(rgb(if setup.rich_content { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.rich_content = !setup.rich_content;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(
                row().justify_between().child(
                    column().gap(px(4.)).child("Agent Loop · 실험 기능")
                        .child(label("도구 결과가 부족하면 다른 방법을 시도합니다. 재검색은 매번 승인합니다.")),
                ).child(
                    button("agent-loop", if setup.agent_loop { "켜짐" } else { "꺼짐" })
                        .bg(rgb(if setup.agent_loop { TINT } else { CONTROL }))
                        .text_color(rgb(if setup.agent_loop { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.agent_loop = !setup.agent_loop;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(
                row()
                    .justify_between()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        column()
                            .gap(px(4.))
                            .child("웹 검색과 원문 조회")
                            .child(label("외부 전송 전 목적지와 내용을 검토합니다.")),
                    )
                    .child(
                        button("web", if setup.web { "허용" } else { "꺼짐" })
                            .bg(rgb(if setup.web { TINT } else { CONTROL }))
                            .text_color(rgb(if setup.web { MINT } else { SUB }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(setup) = &mut this.setup {
                                    setup.web = !setup.web;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .when(setup.web, |col| {
                col.child(field("검색 서버", &setup.search, None)).child(
                    button("local-searxng", "로컬 SearXNG 주소 사용").on_click(cx.listener(
                        |this, _, window, cx| {
                            if let Some(setup) = &this.setup {
                                setup.search.update(cx, |input, cx| {
                                    input.set(LOCAL_SEARXNG_ENDPOINT, window, cx);
                                });
                            }
                        },
                    )),
                )
            })
            .child(
                column()
                    .gap(px(4.))
                    .child(label("현재 프로젝트"))
                    .child(self.config.workspace.display().to_string()),
            )
            .child(
                column()
                    .gap(px(4.))
                    .child(label("데이터 폴더"))
                    .child(self.config.data_dir.display().to_string()),
            )
            .when(self.ready, |col| col.child(self.worker_panel(cx)))
            .when_some(self.diagnosis.clone(), |col, report| {
                col.child(
                    column()
                        .gap(px(6.))
                        .bg(rgb(TINT))
                        .text_color(rgb(MINT))
                        .rounded(px(10.))
                        .p(px(14.))
                        .child("최근 시험 결과")
                        .child(div().text_color(rgb(TEXT)).child(report)),
                )
            });
        column()
            .size_full()
            .child(
                row()
                    .h(px(58.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .px(px(22.))
                    .justify_between()
                    .child("설정 및 진단")
                    .child(
                        button("close-settings", "닫기")
                            .child(icon(CLOSE, 15., SUB))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("setup-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(div().flex().justify_center().child(editor)),
            )
            .child(
                row()
                    .px(px(22.))
                    .py(px(14.))
                    .justify_end()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .when(self.busy(), |row| {
                        row.child(label(self.status.clone())).child(
                            button("cancel-test", "취소")
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                    })
                    .when(!self.busy(), |row| {
                        row.child(
                            primary(
                                "test",
                                if self.display_only(setup, cx) {
                                    "표시 설정 저장"
                                } else {
                                    "모델 시험 후 저장"
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        )
                    }),
            )
    }
}

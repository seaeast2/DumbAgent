pub(crate) mod catalog;
mod models;
use crate::{Desktop, Input, Pane, Pick, Request, theme::*};
use dumbagent_runtime::{Config, LOCAL_SEARXNG_ENDPOINT};
use gpui::{App, Div, Entity, Focusable, FontWeight, Window, div, prelude::*, px};
use models::Models;

pub struct Settings {
    pub worker: Option<Box<crate::worker::Report>>,
    pub review: Option<crate::worker::Action>,
    attach: bool,
    llama_cpp: bool,
    llama_server: Entity<Input>,
    llama_gguf: Entity<Input>,
    manual: bool,
    models: Models,
    load_error: Option<String>,
    exe: Entity<Input>,
    file: Entity<Input>,
    endpoint: Entity<Input>,
    model: Entity<Input>,
    web: bool,
    auto_web: bool,
    agent_loop: bool,
    knowledge_engine: bool,
    rich_content: bool,
    web_images: bool,
    search: Entity<Input>,
}

impl Settings {
    pub fn new(config: &Config, cx: &mut Context<Desktop>) -> Self {
        let (root, load_error) = match catalog::load(&config.runner.config) {
            Ok(root) => (root, None),
            Err(error) => (
                serde_json::json!({}),
                Some(format!(
                    "모델 목록을 읽지 못했습니다. {error:#} 원본을 유지하고 새 목록을 만들 수 있습니다."
                )),
            ),
        };
        let models = Models::new(root, config.runner.model.as_deref(), cx);
        let mut field = |value, hint| cx.new(|cx| Input::new(value, hint, false, cx));
        let runner = &config.runner;
        Self {
            worker: None,
            review: None,
            attach: runner.endpoint.is_some(),
            llama_cpp: runner.llama_cpp,
            llama_server: field(
                runner.llama_server.display().to_string(),
                "llama-server / llama-server.exe",
            ),
            llama_gguf: field(
                runner.llama_gguf.display().to_string(),
                "텍스트 모델 (.gguf)",
            ),
            manual: false,
            models,
            load_error,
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
            auto_web: config.desktop_auto_web,
            agent_loop: config.agent_loop,
            knowledge_engine: config.knowledge_engine,
            rich_content: config.rich_content,
            web_images: config.web_images,
            search: field(
                config.search_endpoint.clone().unwrap_or_default(),
                "검색 서버 주소",
            ),
        }
    }

    fn apply(&self, mut config: Config, cx: &App) -> Config {
        let text = |field: &Entity<Input>| field.read(cx).text().trim().to_owned();
        let optional = |value: String| (!value.is_empty()).then_some(value);
        config.runner.llama_cpp = self.llama_cpp;
        config.runner.llama_server = text(&self.llama_server).into();
        config.runner.llama_gguf = text(&self.llama_gguf).into();
        config.runner.exe = text(&self.exe).into();
        if !self.attach {
            config.runner.config = text(&self.file).into();
        }
        config.runner.endpoint = self.attach.then(|| text(&self.endpoint));
        if self.llama_cpp {
            config.runner.model = None;
        } else if self.manual || self.attach {
            config.runner.model = optional(text(&self.model));
        }
        config.web = self.web;
        config.desktop_auto_web = self.web && self.auto_web;
        config.agent_loop = self.agent_loop;
        config.knowledge_engine = self.knowledge_engine;
        config.rich_content = self.rich_content;
        config.web_images = self.web_images && self.web && self.rich_content;
        config.search_endpoint = optional(text(&self.search));
        config
    }
}

fn text(input: &Entity<Input>, cx: &App) -> String {
    input.read(cx).text().trim().to_owned()
}

fn field(
    name: &'static str,
    input: &Entity<Input>,
    browse: Option<(&'static str, Pick)>,
    cx: &mut Context<Desktop>,
) -> Div {
    column().gap(px(5.)).child(label(name)).child(
        row()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .rounded(px(8.))
                    .px(px(12.))
                    .py(px(7.))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(RAIL))
                    .child(input.clone()),
            )
            .when_some(browse, |row, (id, target)| {
                row.child(button(id, "찾기").bg(rgb(CONTROL)).on_click(
                    cx.listener(move |this, _, window, cx| this.pick(target.clone(), window, cx)),
                ))
            }),
    )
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
        if !self.ready
            || (self.config.rich_content == setup.rich_content
                && self.config.web_images == setup.web_images)
            || (!setup.llama_cpp && !setup.attach && !setup.manual && !setup.models.unchanged(cx))
        {
            return false;
        }
        let mut config = setup.apply(self.config.clone(), cx);
        config.rich_content = self.config.rich_content;
        config.web_images = self.config.web_images;
        matches!((serde_json::to_value(config),serde_json::to_value(&self.config)),(Ok(a),Ok(b)) if a==b)
    }

    fn save(&mut self, test: bool, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if let Some(setup) = &self.setup {
            let mut config = setup.apply(self.config.clone(), cx);
            if self.display_only(setup, cx) {
                self.open(config, self.session.clone(), true, cx);
                return;
            }
            let mut models = None;
            if !setup.llama_cpp && !setup.attach && !setup.manual {
                let editor = &setup.models;
                let import = config.runner.config.parent()
                    != Some(Config::path().with_file_name("runner").as_path());
                match editor.changes(import, cx) {
                    Ok((json, model)) => {
                        if !editor.unchanged(cx)
                            || config.runner.config != self.config.runner.config
                            || config.runner.model.is_some()
                            || self.config.runner.endpoint.is_some()
                        {
                            config.runner.model = model;
                        }
                        models = json;
                    }
                    Err(err) => {
                        self.message = Some((err.to_string(), true));
                        cx.notify();
                        return;
                    }
                }
            }
            self.request(
                Request::Configure {
                    config: Box::new(config),
                    session: self.session.clone(),
                    models,
                    test,
                },
                if test {
                    "모델 확인 및 시험 추론 중"
                } else {
                    "모델 확인 및 저장 중"
                },
                cx,
            );
        }
    }

    fn connection_fields(&self, setup: &Settings, cx: &mut Context<Self>) -> Div {
        let fields = column().gap(px(16.));
        if setup.attach {
            return fields
                .child(field("서버 주소 · 루프백 전용", &setup.endpoint, None, cx))
                .when(!setup.llama_cpp, |b| b.child(field("모델 ID", &setup.model, None, cx)))
                .when(setup.llama_cpp, |b| b.child(label("단일 GGUF를 로드한 llama-server의 주소를 입력하세요. /v1 경로는 제외합니다.")));
        }
        if setup.llama_cpp {
            return fields
                .child(field(
                    "llama-server 실행 파일",
                    &setup.llama_server,
                    Some(("llama-server", Pick::Field(setup.llama_server.clone()))),
                    cx,
                ))
                .child(field(
                    "GGUF 모델 파일",
                    &setup.llama_gguf,
                    Some(("llama-gguf", Pick::Field(setup.llama_gguf.clone()))),
                    cx,
                ))
                .child(label(
                    "텍스트 전용 · 문맥 16,384 토큰 · 답변 최대 8,192 토큰 · Thinking 켜짐",
                ));
        }
        fields
            .when_some(setup.load_error.clone(), |col, err| {
                col.child(label(err).text_color(rgb(RED)))
            })
            .when(!setup.manual, |col| col.child(setup.models.render(cx)))
            .when(setup.manual, |col| {
                col.child(field(
                    "러너 설정 파일",
                    &setup.file,
                    Some(("runner-config", Pick::Field(setup.file.clone()))),
                    cx,
                ))
                .child(field("모델 ID", &setup.model, None, cx))
            })
            .child(
                button(
                    "use-json",
                    if setup.manual {
                        "모델 목록으로 열기"
                    } else {
                        "JSON 직접 지정"
                    },
                )
                .self_start()
                .bg(rgb(CONTROL))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(setup) = &mut this.setup {
                        let path = std::path::PathBuf::from(text(&setup.file, cx));
                        if setup.manual
                            && (path != this.config.runner.config || setup.load_error.is_some())
                        {
                            match catalog::load(&path) {
                                Ok(root) => {
                                    setup.models =
                                        Models::new(root, Some(&text(&setup.model, cx)), cx);
                                    setup.load_error = None;
                                }
                                Err(err) => {
                                    setup.load_error = Some(err.to_string());
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                        setup.manual = !setup.manual;
                        cx.notify();
                    }
                })),
            )
            .child(field(
                "실행 파일",
                &setup.exe,
                Some(("exe", Pick::Field(setup.exe.clone()))),
                cx,
            ))
    }

    pub fn render_settings(&self, setup: &Settings, cx: &mut Context<Self>) -> Div {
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
                        .child("로컬 추론 엔진"),
                ),
            )
            .child(row().gap(px(4.)).children([(false,"DumbRunner"),(true,"llama.cpp")].into_iter().map(|(llama,name)| {
                button(name,name).when(llama == setup.llama_cpp, |b| b.bg(rgb(TINT)).text_color(rgb(MINT)))
                    .on_click(cx.listener(move |this,_,_,cx| {
                        if let Some(setup) = &mut this.setup { setup.llama_cpp = llama; }
                        cx.notify();
                    }))
            })))
            .child(connection)
            .child(self.connection_fields(setup,cx))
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
            .when(setup.rich_content && setup.web, |col| col.child(
                row().justify_between().child(
                    column().gap(px(4.)).child("웹 출처 대표 이미지")
                        .child(label("새 답변에서 원문이 지정한 외부 이미지 서버에 추가 요청합니다."))
                        .child(label("최대 3장 · 대화 기록에 저장하지 않음")),
                ).child(
                    button("web-images", if setup.web_images { "켜짐" } else { "꺼짐" })
                        .bg(rgb(if setup.web_images { TINT } else { CONTROL }))
                        .text_color(rgb(if setup.web_images { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(setup) = &mut this.setup { setup.web_images = !setup.web_images; }
                            cx.notify();
                        })),
                ),
            ))
            .child(
                row().justify_between().child(
                    column().gap(px(4.)).child("Agent Loop · 실험 기능")
                        .child(label("도구 결과가 부족하면 다른 방법을 시도합니다.")),
                ).child(
                    button("agent-loop", if setup.agent_loop { "켜짐" } else { "꺼짐" })
                        .bg(rgb(if setup.agent_loop { TINT } else { CONTROL }))
                        .text_color(rgb(if setup.agent_loop { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.agent_loop = !setup.agent_loop;
                                if !setup.agent_loop { setup.knowledge_engine = false; }
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(
                row().justify_between().child(
                    column().gap(px(4.)).child("지식 조사 엔진 · 실험 기능")
                        .child(label("조회 모드에서 원문 구절을 검색합니다. Agent Loop가 필요합니다.")),
                ).child(
                    button("knowledge-engine", if setup.knowledge_engine { "켜짐" } else { "꺼짐" })
                        .bg(rgb(if setup.knowledge_engine { TINT } else { CONTROL }))
                        .text_color(rgb(if setup.knowledge_engine { MINT } else { SUB }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(setup) = &mut this.setup {
                                setup.knowledge_engine = !setup.knowledge_engine;
                                if setup.knowledge_engine { setup.agent_loop = true; }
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
                            .child(label("검색어와 원문 주소가 외부로 전송됩니다.")),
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
                col.child(row().justify_between()
                    .child(column().gap(px(4.)).flex_1().child("웹 자동 승인 · 조회 모드")
                        .child(label("검색어와 검색 결과의 원문 주소를 매번 묻지 않고 전송합니다. 재검색도 포함됩니다.")))
                    .child(button("auto-web", if setup.auto_web {"켜짐"} else {"꺼짐"})
                        .bg(rgb(if setup.auto_web {TINT}else{CONTROL}))
                        .text_color(rgb(if setup.auto_web {MINT}else{SUB}))
                        .on_click(cx.listener(|this,_,_,cx|{
                            if let Some(s)=&mut this.setup {s.auto_web=!s.auto_web;}
                            cx.notify();
                        }))))
                .child(field("검색 서버", &setup.search, None,cx)).child(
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
        let display_only = self.display_only(setup, cx);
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
                        let can_test = setup.llama_cpp
                            || setup.attach
                            || setup.manual
                            || setup.models.has_chat();
                        row.when(
                            !setup.llama_cpp && !setup.attach && !setup.manual && !display_only,
                            |r| {
                                r.child(
                                    button("model-save", "저장").bg(rgb(CONTROL)).on_click(
                                        cx.listener(|this, _, _, cx| this.save(false, cx)),
                                    ),
                                )
                            },
                        )
                        .when(can_test || display_only, |r| {
                            r.child(
                                primary(
                                    "test",
                                    if display_only {
                                        "표시 설정 저장"
                                    } else {
                                        "모델 시험 후 저장"
                                    },
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.save(true, cx))),
                            )
                        })
                    }),
            )
    }
}

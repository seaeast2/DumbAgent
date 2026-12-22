use super::{
    catalog::{BACKENDS, ROLES},
    field, text,
};
use crate::{Desktop, Input, Pick, theme::*};
use anyhow::{Result, ensure};
use gpui::{App, Div, Entity, ScrollHandle, div, prelude::*, px};
use serde_json::{Value, json};
use std::path::Path;

struct Form {
    original: Value,
    missing: bool,
    role: &'static str,
    id: Entity<Input>,
    path: Entity<Input>,
    hash: Entity<Input>,
    backend: String,
    limit: Entity<Input>,
    thinking: bool,
    thinking_tokens: Entity<Input>,
    revision: Entity<Input>,
}

fn number(input: &Entity<Input>, label: &str, min: u32, max: u32, cx: &App) -> Result<Value> {
    let value = text(input, cx)
        .parse::<u32>()
        .ok()
        .filter(|v| (min..=max).contains(v));
    Ok(json!(value.ok_or_else(|| anyhow::anyhow!(
        "{label}에 {min}~{max} 사이의 정수를 입력하세요."
    ))?))
}

impl Form {
    fn new(role: &'static str, item: Value, cx: &mut Context<Desktop>) -> Self {
        let mut input = |s, hint| cx.new(|cx| Input::new(s, hint, false, cx));
        let value = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
        let (key, default) = if role == "vision" {
            ("max_pixels", 65536)
        } else {
            ("context", 8192)
        };
        let form = Self {
            role,
            id: input(value("id"), "파일을 선택하면 이름을 자동으로 채웁니다"),
            path: input(value("path"), "모델 파일의 절대 경로"),
            hash: input(value("sha256"), "비워 두면 저장 시 자동 계산"),
            backend: item["backend"].as_str().unwrap_or("auto").to_owned(),
            limit: input(item[key].as_u64().unwrap_or(default).to_string(), ""),
            thinking: item["thinking_tokens"].as_u64() != Some(0),
            thinking_tokens: input(
                item["thinking_tokens"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .unwrap_or(256)
                    .to_string(),
                "256",
            ),
            revision: input(value("revision"), "선택 사항"),
            missing: item["path"]
                .as_str()
                .is_some_and(|path| !Path::new(path).is_file()),
            original: item,
        };
        cx.observe(&form.id, |_, _, cx| cx.notify()).detach();
        cx.observe(&form.path, |_, _, cx| cx.notify()).detach();
        form
    }

    fn chat(&self) -> bool {
        matches!(self.role, "text" | "radio")
    }

    fn entry(&self, cx: &App) -> Result<Value> {
        let mut item = self.original.clone();
        let id = text(&self.id, cx);
        let path = text(&self.path, cx);
        let mut hash = text(&self.hash, cx);
        ensure!(!id.is_empty(), "모델 이름을 입력하세요.");
        ensure!(
            Path::new(&path).is_absolute(),
            "{id} · 모델 파일을 선택하거나 절대 경로를 입력하세요."
        );
        if item["path"] != path {
            let extension = Path::new(&path)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            ensure!(
                ["gguf", "safetensors", "json"]
                    .iter()
                    .any(|e| extension.eq_ignore_ascii_case(e)),
                "{id} · GGUF 또는 Safetensors 모델 파일을 선택하세요."
            );
            if item["sha256"] == hash {
                hash.clear();
            }
            if item.get("shard_sha256").is_some()
                && Path::new(&path).file_name()
                    != item["path"].as_str().and_then(|p| Path::new(p).file_name())
            {
                item.as_object_mut().unwrap().remove("shard_sha256");
            }
            ensure!(
                Path::new(&path).is_file(),
                "{id} · 모델 파일을 찾을 수 없습니다."
            );
        }
        item["id"] = json!(id);
        item["path"] = json!(path);
        item["sha256"] = json!(hash);
        item["backend"] = json!(self.backend);
        if self.role == "vision" {
            item["max_pixels"] = number(&self.limit, "최대 픽셀 수", 1024, 1048576, cx)?;
        } else if self.chat() {
            item["context"] = number(&self.limit, "문맥 길이", 128, 262144, cx)?;
        }
        if self.role == "text" {
            let tokens = if self.thinking {
                number(&self.thinking_tokens, "추론 토큰 상한", 1, 4096, cx)?
            } else {
                json!(0)
            };
            if item.get("thinking_tokens").is_some() || tokens != 256 {
                item["thinking_tokens"] = tokens;
            }
        }
        let revision = text(&self.revision, cx);
        if !revision.is_empty() || item.get("revision").is_some() {
            item["revision"] = json!(revision);
        }
        Ok(item)
    }
}

// Runner-wide settings, in display order. Only the first pair is shown by default.
const COMMON: [(&str, &str, u32, u32, u32); 7] = [
    ("threads", "CPU 스레드", 4, 1, 64),
    ("reserve_mib", "VRAM 여유분 (MiB)", 512, 0, 1048576),
    ("max_resident_models", "최대 상주 모델 수", 4, 1, 64),
    (
        "resident_vram_mib",
        "상주 VRAM 한도 (MiB) · 0은 제한 없음",
        0,
        0,
        1048576,
    ),
    ("max_waiting", "최대 대기 요청 수", 4, 1, 16),
    (
        "result_ttl_seconds",
        "분석 결과 보관 시간 (초)",
        600,
        1,
        86400,
    ),
    (
        "analysis_timeout_seconds",
        "분석 제한 시간 (초)",
        1800,
        1,
        86400,
    ),
];

pub struct Models {
    base: Value,
    forms: Vec<Form>,
    selected: usize,
    active: Option<usize>,
    common: [Entity<Input>; COMMON.len()],
    advanced: bool,
    scroll: ScrollHandle,
    initial: Option<(Value, Option<String>)>,
}

impl Models {
    pub fn new(mut base: Value, model: Option<&str>, cx: &mut Context<Desktop>) -> Self {
        let obj = base.as_object_mut().unwrap();
        let mut forms = Vec::new();
        if let Some(item) = obj.remove("text") {
            forms.push(Form::new("text", item, cx));
        }
        if let Some(Value::Array(items)) = obj.remove("languages") {
            forms.extend(items.into_iter().map(|item| Form::new("text", item, cx)));
        }
        for role in &ROLES[1..] {
            if let Some(item) = obj.remove(*role) {
                forms.push(Form::new(role, item, cx));
            }
        }
        let active = forms
            .iter()
            .position(|f| f.chat() && Some(f.id.read(cx).text()) == model)
            .or_else(|| forms.iter().position(Form::chat));
        let mut numeric = |key: &str, default| {
            cx.new(|cx| {
                Input::new(
                    base[key].as_u64().unwrap_or(default).to_string(),
                    "",
                    false,
                    cx,
                )
            })
        };
        let mut models = Self {
            forms,
            selected: active.unwrap_or(0),
            active,
            common: COMMON.map(|(key, _, default, _, _)| numeric(key, default.into())),
            advanced: false,
            scroll: ScrollHandle::new(),
            base,
            initial: None,
        };
        models.initial = models.snapshot(cx).ok();
        models.scroll.scroll_to_item(models.selected);
        models
    }

    fn snapshot(&self, cx: &App) -> Result<(Value, Option<String>)> {
        let mut root = self.base.clone();
        let mut languages = vec![];
        for form in &self.forms {
            let item = form.entry(cx)?;
            if form.role == "text" && root.get("text").is_some() {
                languages.push(item);
            } else {
                ensure!(
                    root.get(form.role).is_none(),
                    "음성, 비전, 라디오 모델은 역할별로 하나만 등록할 수 있습니다."
                );
                root[form.role] = item;
            }
        }
        if !languages.is_empty() {
            root["languages"] = Value::Array(languages);
        }
        for ((key, name, default, min, max), input) in COMMON.iter().zip(&self.common) {
            let value = number(input, name, *min, *max, cx)?;
            if root.get(*key).is_some() || value != *default {
                root[*key] = value;
            }
        }
        Ok((
            root,
            self.active.map(|index| text(&self.forms[index].id, cx)),
        ))
    }

    pub fn changes(&self, import: bool, cx: &App) -> Result<(Option<Value>, Option<String>)> {
        let (root, id) = self.snapshot(cx)?;
        let changed = (import && !self.forms.is_empty())
            || self
                .forms
                .iter()
                .any(|f| f.hash.read(cx).text().trim().is_empty())
            || self
                .initial
                .as_ref()
                .is_none_or(|(initial, _)| initial != &root);
        Ok((changed.then_some(root), id))
    }

    pub fn unchanged(&self, cx: &App) -> bool {
        self.initial.is_some() && self.snapshot(cx).ok() == self.initial
    }

    pub fn has_chat(&self) -> bool {
        self.active.is_some()
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        if self.forms.get(index).is_some_and(Form::chat) {
            self.active = Some(index);
        }
    }

    fn delete(&mut self) {
        if self.selected >= self.forms.len() {
            return;
        }
        self.forms.remove(self.selected);
        self.active = match self.active {
            Some(i) if i == self.selected => self.forms.iter().position(Form::chat),
            Some(i) if i > self.selected => Some(i - 1),
            active => active,
        };
        self.selected = self.active.unwrap_or(0);
        self.scroll.scroll_to_item(self.selected);
    }

    pub fn render(&self, cx: &mut Context<Desktop>) -> Div {
        let header = row()
            .justify_between()
            .child(format!("등록된 모델  {}", self.forms.len()))
            .child(
                row()
                    .child(
                        button("model-add", "추가")
                            .child(icon(ADD, 14., MINT))
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edit_models(cx, |m, cx| {
                                    m.forms.push(Form::new("text", json!({}), cx));
                                    m.select(m.forms.len() - 1);
                                    m.scroll.scroll_to_bottom();
                                })
                            })),
                    )
                    .when(!self.forms.is_empty(), |r| {
                        r.child(
                            button("model-delete", "삭제")
                                .text_color(rgb(RED))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.edit_models(cx, |m, _| m.delete())
                                })),
                        )
                    }),
            );
        let list = column()
            .id("model-list")
            .track_scroll(&self.scroll)
            .max_h(px(150.))
            .overflow_y_scroll()
            .bg(rgb(RAIL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(9.))
            .p(px(4.))
            .when(self.forms.is_empty(), |c| {
                c.child(label("추가를 눌러 모델 파일을 등록하세요.").p(px(12.)))
            })
            .children(self.forms.iter().enumerate().map(|(i, form)| {
                let id = form.id.read(cx).text().trim();
                row()
                    .id(("registered-model", i))
                    .h(px(35.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px(px(10.))
                    .cursor_pointer()
                    .when(i == self.selected, |r| {
                        r.bg(rgb(TINT)).text_color(rgb(MINT))
                    })
                    .when(i != self.selected, |r| r.hover(|s| s.bg(rgb(HOVER))))
                    .child(label(role_name(form.role)).w(px(48.)))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .child(if id.is_empty() {
                                "새 모델".to_owned()
                            } else {
                                id.to_owned()
                            }),
                    )
                    .when(
                        form.missing && form.original["path"] == form.path.read(cx).text(),
                        |r| r.child(badge("파일 없음", GOLD, CONTROL)),
                    )
                    .child(label(form.backend.clone()))
                    .when(self.active == Some(i), |r| {
                        r.child(badge("대화에 사용", MINT, TINT))
                    })
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.edit_models(cx, |m, _| m.select(i))),
                    )
            }));
        let mut panel = column().gap(px(10.)).child(header).child(list).child(label(
            "대화 모델을 선택하고 저장하면 적용됩니다. 삭제해도 원본 파일은 유지됩니다.",
        ));
        if let Some(f) = self.forms.get(self.selected) {
            if f.original.get("id").is_none() {
                panel = panel.child(row().child(label("모델 종류")).children(
                    ROLES.into_iter().enumerate().map(|(i, role)| {
                        button(("role", i), role_name(role))
                            .when(role == f.role, |b| b.bg(rgb(TINT)).text_color(rgb(MINT)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_models(cx, |m, _| {
                                    m.forms[m.selected].role = role;
                                    m.active = if m.forms[m.selected].chat() {
                                        Some(m.selected)
                                    } else {
                                        m.forms.iter().position(Form::chat)
                                    };
                                })
                            }))
                    }),
                ));
            }
            let pick = Pick::Model {
                path: f.path.clone(),
                id: f.id.clone(),
                hash: f.hash.clone(),
            };
            panel = panel
                .child(
                    row()
                        .child(
                            field("모델 이름 · ID", &f.id, None, cx)
                                .flex_1()
                                .min_w(px(0.)),
                        )
                        .when(f.chat() || f.role == "vision", |r| {
                            r.child(
                                field(
                                    if f.chat() {
                                        "문맥 길이 · 토큰"
                                    } else {
                                        "최대 픽셀 수"
                                    },
                                    &f.limit,
                                    None,
                                    cx,
                                )
                                .w(px(162.)),
                            )
                        }),
                )
                .child(field(
                    "모델 파일 경로",
                    &f.path,
                    Some(("model-file", pick)),
                    cx,
                ))
                .child(
                    row().child(label("실행 방식")).children(
                        BACKENDS
                            .into_iter()
                            .zip(["자동", "CPU", "CUDA", "Scalar"])
                            .map(|(backend, name)| {
                                button(name, name)
                                    .bg(rgb(if f.backend == backend { TINT } else { CONTROL }))
                                    .when(f.backend == backend, |b| b.text_color(rgb(MINT)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_models(cx, |m, _| {
                                            m.forms[m.selected].backend = backend.to_owned()
                                        })
                                    }))
                            }),
                    ),
                )
                .when(f.role == "text", |panel| {
                    panel.child(
                        row()
                            .child(label("Qwen3.5 Thinking"))
                            .children([(true, "ON"), (false, "OFF")].map(|(enabled, name)| {
                                button(name, name)
                                    .bg(rgb(if f.thinking == enabled { TINT } else { CONTROL }))
                                    .when(f.thinking == enabled, |b| b.text_color(rgb(MINT)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_models(cx, |m, _| {
                                            m.forms[m.selected].thinking = enabled
                                        })
                                    }))
                            }))
                            .when(f.thinking, |r| {
                                r.child(
                                    field("추론 토큰 상한", &f.thinking_tokens, None, cx)
                                        .w(px(146.)),
                                )
                            }),
                    )
                })
                .child(
                    button("model-more", "고급 옵션")
                        .child(icon(if self.advanced { DOWN } else { RIGHT }, 14., SUB))
                        .self_start()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit_models(cx, |m, _| m.advanced = !m.advanced)
                        })),
                )
                .when(self.advanced, |c| {
                    c.child(field("리비전", &f.revision, None, cx)).child(field(
                        "SHA-256 · 비워 두면 저장 시 계산",
                        &f.hash,
                        None,
                        cx,
                    ))
                });
        }
        panel = panel.child(label("모든 모델에 적용").pt(px(4.)));
        let count = if self.advanced { COMMON.len() } else { 2 };
        for (pair, inputs) in self.common[..count].chunks(2).enumerate() {
            panel = panel.child(row().children(inputs.iter().enumerate().map(|(i, input)| {
                field(COMMON[pair * 2 + i].1, input, None, cx)
                    .flex_1()
                    .min_w(px(0.))
            })));
        }
        panel
    }
}

fn role_name(role: &str) -> &'static str {
    match role {
        "speech" => "음성",
        "vision" => "비전",
        "radio" => "라디오",
        _ => "텍스트",
    }
}

impl Desktop {
    fn edit_models(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Models, &mut Context<Self>),
    ) {
        if !self.busy()
            && let Some(setup) = self.setup.as_mut()
        {
            edit(&mut setup.models, cx);
            cx.notify();
        }
    }
}

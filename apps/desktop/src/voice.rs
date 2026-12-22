//! Explicit local dictation and hands-free, tool-free voice turns.
mod audio;
use crate::{Desktop, Request, Update, theme::*};
pub(crate) use audio::Speaker;
use gpui::{Context, Div, Focusable, Window, prelude::*, px};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub enum Action {
    Listen {
        finish: CancellationToken,
        dialogue: bool,
        session: Option<String>,
    },
    Read(String),
}
#[derive(Clone, Copy, Default)]
pub enum Phase {
    #[default]
    Starting,
    Listening(usize, bool),
    Transcribing,
    Answering,
    Speaking,
}
#[derive(Default)]
pub struct Voice {
    pub menu: bool,
    pub active: bool,
    dialogue: bool,
    pub phase: Phase,
    pub again: bool,
    finish: Option<CancellationToken>,
}

pub async fn listen(
    rt: &dumbagent_runtime::Runtime,
    tx: &mpsc::Sender<Update>,
    finish: CancellationToken,
    cancel: CancellationToken,
) -> anyhow::Result<String> {
    use std::time::Duration;
    use tokio::time::timeout;
    rt.check_microphone_model().await?;
    tx.send(Update::Voice(Phase::Listening(0, false))).await?;
    let data = timeout(Duration::from_secs(47), audio::record(finish, tx)).await??;
    tx.send(Update::Voice(Phase::Transcribing)).await?;
    timeout(Duration::from_secs(60), rt.dictate(data, cancel)).await?
}

impl Desktop {
    pub fn read_answer(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(text) = self.log.iter().find_map(|event| match &event.data {
            agent_core::EventData::AnswerReady { text, .. } if event.seq == seq => {
                Some(text.clone())
            }
            _ => None,
        }) else {
            return;
        };
        window.focus(&self.composer.focus_handle(cx), cx);
        self.request(Request::Voice(Action::Read(text)), "음성 준비 중", cx);
        self.voice = Voice {
            active: self.busy(),
            phase: Phase::Speaking,
            ..Default::default()
        };
    }

    pub fn begin_voice(&mut self, dialogue: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready
            || self.busy()
            || self.setup.is_some()
            || self.agenda.is_some()
            || self.rich.viewer.is_some()
        {
            return;
        }
        if dialogue
            && (!self.composer.read(cx).text().trim().is_empty()
                || self.attachment.is_some()
                || !self.rich.files.is_empty())
        {
            self.message = Some(("음성 대화 전에 입력창과 첨부를 비워 주세요.".into(), true));
            cx.notify();
            return;
        }
        window.focus(&self.composer.focus_handle(cx), cx);
        let finish = CancellationToken::new();
        let action = Action::Listen {
            finish: finish.clone(),
            dialogue,
            session: self.session.clone(),
        };
        self.request(Request::Voice(action), "음성 모델 확인 중", cx);
        self.voice = Voice {
            active: self.busy(),
            dialogue,
            finish: Some(finish),
            ..Default::default()
        };
    }

    pub fn dictate_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.composer.read(cx).text();
        let draft = if draft.is_empty() {
            text
        } else {
            format!("{draft} {text}")
        };
        self.draft(&draft, window, cx);
        self.message = Some((
            "받아쓰기를 마쳤습니다. 내용을 확인하고 전송하세요.".into(),
            false,
        ));
    }

    pub fn voice_row(&self, cx: &mut Context<Self>) -> Div {
        let voice = &self.voice;
        let mut bar = row().gap(px(6.)).flex_wrap();
        if !voice.active {
            return bar
                .child(label(
                    "이 PC에서만 음성 처리 · 연속 대화는 자동 전송 후 대화에 저장합니다.",
                ))
                .child(button("dictate", "받아쓰기").on_click(
                    cx.listener(|this, _, window, cx| this.begin_voice(false, window, cx)),
                ))
                .child(primary("talk", "연속 대화 시작").on_click(
                    cx.listener(|this, _, window, cx| this.begin_voice(true, window, cx)),
                ))
                .child(
                    button("close-voice", "닫기").on_click(cx.listener(|this, _, _, cx| {
                        this.voice.menu = false;
                        cx.notify();
                    })),
                );
        }
        let status = match voice.phase {
            Phase::Starting => "음성 모델 확인 중".to_string(),
            Phase::Listening(sec, heard) => {
                format!("{} · {sec}초", if heard { "녹음 중" } else { "듣는 중" })
            }
            Phase::Transcribing => "음성 인식 중".into(),
            Phase::Answering => "답변 생성 중".into(),
            Phase::Speaking => "읽는 중".into(),
        };
        if voice.dialogue {
            bar = bar.child(label("연속 대화 · 도구 꺼짐").text_color(rgb(MINT)));
        }
        bar = bar.child(label(status).text_color(rgb(GOLD)));
        if matches!(voice.phase, Phase::Listening(..)) {
            bar = bar.child(
                primary("finish-record", "말하기 완료").on_click(cx.listener(|this, _, _, _| {
                    if let Some(finish) = &this.voice.finish {
                        finish.cancel();
                    }
                })),
            );
        } else if voice.dialogue && matches!(voice.phase, Phase::Speaking | Phase::Answering) {
            bar = bar.child(button("interrupt-speech", "끼어들기").on_click(cx.listener(
                |this, _, _, cx| {
                    this.cancel(cx);
                    this.voice.again = true;
                },
            )));
        }
        bar.child(
            button("end-voice", "중지  Esc")
                .text_color(rgb(RED))
                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
        )
    }
}

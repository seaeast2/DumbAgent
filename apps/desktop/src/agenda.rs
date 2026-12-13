//! Read-only schedules share their state and run log with the CLI worker.
use crate::{
    Desktop, Input, Pane, Request,
    bridge::{ScheduleRequest, Snapshot},
    theme::*,
};
use anyhow::{Context as _, Result, ensure};
use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeDelta, TimeZone};
use dumbagent_runtime::schedule::{Job, State};
use gpui::{App, ClipboardItem, Div, Entity, FontWeight, div, prelude::*, px};

const CLOCK: &str = "%Y-%m-%d %H:%M";

fn display_time(time: DateTime<FixedOffset>) -> String {
    time.with_timezone(&Local).format(CLOCK).to_string()
}

fn date(text: &str) -> Result<String> {
    let time = NaiveDateTime::parse_from_str(text.trim(), CLOCK)
        .context("날짜와 시간을 YYYY-MM-DD HH:MM 형식으로 입력하세요.")?;
    Ok(Local
        .from_local_datetime(&time)
        .single()
        .context("현지 시간대에서 유효한 시간을 선택하세요.")?
        .to_rfc3339())
}

fn job_badge(state: State) -> Div {
    let (label, color) = match state {
        State::Ready => ("예약됨", BLUE),
        State::Paused => ("일시 정지", GOLD),
        State::Running => ("실행 중", MINT),
        State::Waiting => ("입력 필요", GOLD),
        State::Cancelled => ("취소됨", MUTED),
        State::Completed => ("완료", MINT),
        State::Expired => ("만료", MUTED),
        State::Failed => ("실패", RED),
        State::Interrupted => ("중단됨", GOLD),
    };
    badge(label, color, CONTROL)
}

fn cadence(job: &Job) -> String {
    let step = match job.every_secs {
        None => return "한 번".into(),
        Some(3600) => "매시간".into(),
        Some(86400) => "매일".into(),
        Some(604800) => "매주".into(),
        Some(s) if s % 60 == 0 => format!("{}분마다", s / 60),
        Some(s) => format!("{s}초마다"),
    };
    let runs = job.max_runs.map_or_else(
        || format!("{}회 실행", job.runs),
        |limit| format!("{}/{}회", job.runs, limit),
    );
    format!("{step}  ·  {runs}")
}

pub struct Agenda {
    data: Snapshot,
    form: Option<Form>,
    confirming: bool,
}

struct Form {
    prompt: Entity<Input>,
    at: Entity<Input>,
    every: Option<u32>,
    count: Entity<Input>,
    until: Entity<Input>,
}

impl Form {
    fn new(cx: &mut Context<Desktop>) -> Self {
        let start = (Local::now() + TimeDelta::minutes(10))
            .format(CLOCK)
            .to_string();
        Self {
            prompt: cx.new(|cx| {
                Input::new(
                    String::new(),
                    "프로젝트에서 확인할 내용을 입력하세요.",
                    true,
                    cx,
                )
            }),
            at: cx.new(|cx| Input::new(start, "YYYY-MM-DD HH:MM", false, cx)),
            every: None,
            count: cx.new(|cx| Input::new(String::new(), "제한 없음", false, cx)),
            until: cx.new(|cx| Input::new(String::new(), "YYYY-MM-DD HH:MM", false, cx)),
        }
    }

    fn request(&self, cx: &App) -> Result<ScheduleRequest> {
        let prompt = self.prompt.read(cx).text().trim().to_owned();
        ensure!(!prompt.is_empty(), "작업 내용을 입력하세요.");
        let at = date(self.at.read(cx).text())?;
        let count = self.count.read(cx).text().trim();
        let until = self.until.read(cx).text().trim();
        Ok(ScheduleRequest::Add {
            prompt,
            at,
            interval: self.every,
            count: if self.every.is_none() || count.is_empty() {
                None
            } else {
                Some(
                    count
                        .parse()
                        .context("최대 실행 횟수는 양의 정수로 입력하세요.")?,
                )
            },
            until: if self.every.is_none() || until.is_empty() {
                None
            } else {
                Some(date(until)?)
            },
        })
    }
}

impl Agenda {
    pub fn show(data: Snapshot) -> Self {
        Self {
            data,
            form: None,
            confirming: false,
        }
    }
}

fn field(name: impl Into<gpui::SharedString>, input: &Entity<Input>) -> Div {
    column().gap(px(7.)).min_w(px(0.)).child(label(name)).child(
        div()
            .bg(rgb(RAIL))
            .border_1()
            .border_color(rgb(BORDER))
            .p(px(12.))
            .rounded(px(9.))
            .child(input.clone()),
    )
}

impl Desktop {
    pub fn show_schedule(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.setup = None;
        self.sidebar_open = false;
        self.pane = Pane::Closed;
        self.request(
            Request::Schedule(ScheduleRequest::List(id)),
            "예약 불러오는 중",
            cx,
        );
    }

    fn agenda_form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let mut frequency = row();
        for (name, span) in [
            ("한 번", None),
            ("매시간", Some(3600)),
            ("매일", Some(86400)),
            ("매주", Some(604800)),
        ] {
            frequency = frequency.child(
                button(name, name)
                    .when(span == form.every, |b| {
                        b.bg(rgb(TINT)).text_color(rgb(MINT))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.agenda.as_mut().and_then(|a| a.form.as_mut()) {
                            form.every = span;
                        }
                        cx.notify();
                    })),
            );
        }
        column()
            .gap(px(17.))
            .child(
                row()
                    .child(icon(FOLDER, 17., BLUE))
                    .child(self.config.workspace.display().to_string()),
            )
            .child(field("작업 내용", &form.prompt))
            .child(field(
                format!("첫 실행   ·   현지 시각  UTC{}", Local::now().format("%:z")),
                &form.at,
            ))
            .child(frequency)
            .when(form.every.is_some(), |c| {
                c.child(
                    row()
                        .child(field("최대 실행 횟수", &form.count).flex_1())
                        .child(field("종료 시각 (선택)", &form.until).flex_1()),
                )
            })
            .child(
                row()
                    .justify_end()
                    .child(
                        button("discard", "취소")
                            .on_click(cx.listener(|this, _, _, cx| this.show_schedule(None, cx))),
                    )
                    .child(primary("schedule-add", "예약 등록").on_click(cx.listener(
                        |this, _, _, cx| {
                            let Some(form) = this.agenda.as_ref().and_then(|a| a.form.as_ref())
                            else {
                                return;
                            };
                            match form.request(cx) {
                                Ok(request) => {
                                    this.request(Request::Schedule(request), "예약 등록 중", cx)
                                }
                                Err(err) => {
                                    this.message = Some((err.to_string(), true));
                                    cx.notify();
                                }
                            }
                        },
                    ))),
            )
    }

    fn agenda_detail(&self, agenda: &Agenda, job: &Job, cx: &mut Context<Self>) -> Div {
        let id = job.id.clone();
        let mut panel = column()
            .gap(px(14.))
            .child(row().child(job_badge(job.state)).child(cadence(job)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child(job.prompt.clone()),
            )
            .child(label(job.workspace.display().to_string()))
            .child(label(format!("예약 시각   {}", display_time(job.due))))
            .when_some(job.until, |c, until| {
                c.child(label(format!("종료 시각   {}", display_time(until))))
            });
        if matches!(
            job.state,
            State::Ready | State::Paused | State::Running | State::Waiting
        ) {
            let mut cancel = row();
            if !agenda.confirming && matches!(job.state, State::Ready | State::Paused) {
                let pause = job.state == State::Ready;
                let selected = job.id.clone();
                cancel = cancel.child(
                    button(
                        "pause-job",
                        if pause {
                            "일시 정지"
                        } else {
                            "예약 재개"
                        },
                    )
                    .bg(rgb(CONTROL))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request(
                            Request::Schedule(ScheduleRequest::Pause(selected.clone(), pause)),
                            "예약 설정 변경 중",
                            cx,
                        );
                    })),
                );
            }
            if agenda.confirming {
                cancel = cancel
                    .child("이 예약을 취소할까요?")
                    .child(
                        button("back", "유지")
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(a) = &mut this.agenda {
                                    a.confirming = false;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        button("confirm-cancel", "취소 확정")
                            .text_color(rgb(RED))
                            .bg(rgb(0x43292e))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request(
                                    Request::Schedule(ScheduleRequest::Cancel(id.clone())),
                                    "예약 취소 중",
                                    cx,
                                )
                            })),
                    );
            } else {
                cancel = cancel.child(
                    button("cancel-job", "예약 취소")
                        .bg(rgb(CONTROL))
                        .text_color(rgb(RED))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(a) = &mut this.agenda {
                                a.confirming = true;
                            }
                            cx.notify();
                        })),
                );
            }
            panel = panel.child(cancel);
        }
        panel = panel.child(
            label("최근 실행 기록")
                .pt(px(14.))
                .border_t_1()
                .border_color(rgb(BORDER)),
        );
        for (index, entry) in agenda.data.entries.iter().rev().enumerate() {
            let session = entry
                .session_id
                .clone()
                .filter(|id| self.sessions.iter().any(|s| s.id == *id));
            panel = panel.child(
                row()
                    .items_start()
                    .gap(px(12.))
                    .child(job_badge(entry.state))
                    .child(
                        column()
                            .flex_1()
                            .gap(px(5.))
                            .child(entry.message.clone())
                            .child(label(display_time(entry.timestamp))),
                    )
                    .when_some(session, |r, id| {
                        r.child(
                            button(("run", index), "결과 보기")
                                .text_color(rgb(BLUE))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_session(id.clone(), cx)
                                })),
                        )
                    }),
            );
        }
        panel
    }

    fn agenda_list(&self, agenda: &Agenda, cx: &mut Context<Self>) -> Div {
        let mut list = column().gap(px(10.));
        if agenda.data.jobs.is_empty() {
            list = list.child(
                column()
                    .items_center()
                    .gap(px(14.))
                    .py(px(56.))
                    .child(icon(HISTORY, 36., MUTED))
                    .child("아직 예약한 작업이 없습니다."),
            );
        }
        for (index, job) in agenda.data.jobs.iter().enumerate().rev() {
            let id = job.id.clone();
            let folder = job
                .workspace
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            list = list.child(
                row()
                    .id(("job", index))
                    .p(px(16.))
                    .gap(px(14.))
                    .rounded(px(12.))
                    .bg(rgb(PANEL))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(CONTROL)))
                    .child(job_badge(job.state))
                    .child(
                        column()
                            .min_w(px(0.))
                            .flex_1()
                            .gap(px(5.))
                            .child(div().truncate().child(ellipsis(&job.prompt, 128)))
                            .child(
                                label(format!(
                                    "{}   ·   {}   ·   {folder}",
                                    display_time(job.due),
                                    cadence(job)
                                ))
                                .truncate(),
                            ),
                    )
                    .child(icon(RIGHT, 16., SUB))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.show_schedule(Some(id.clone()), cx)),
                    ),
            );
        }
        list
    }

    pub fn render_agenda(&self, agenda: &Agenda, cx: &mut Context<Self>) -> Div {
        let selected = agenda.data.selected.clone();
        let detail = agenda
            .data
            .jobs
            .iter()
            .find(|j| Some(&j.id) == selected.as_ref());
        let creating = agenda.form.is_some();
        let section = if let Some(form) = &agenda.form {
            self.agenda_form(form, cx)
        } else if let Some(job) = detail {
            self.agenda_detail(agenda, job, cx)
        } else {
            self.agenda_list(agenda, cx)
        };
        let scroll_id = if creating {
            "new-job".to_owned()
        } else {
            selected
                .clone()
                .unwrap_or_else(|| "schedule-list".to_owned())
        };
        column()
            .size_full()
            .child(
                row()
                    .h(px(58.))
                    .px(px(22.))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("예약 작업"),
                    )
                    .when(creating || detail.is_some(), |r| {
                        r.child(
                            button("jobs", "목록").on_click(
                                cx.listener(|this, _, _, cx| this.show_schedule(None, cx)),
                            ),
                        )
                    })
                    .when(!creating, |r| {
                        r.child(
                            button("sync-jobs", "")
                                .child(icon(REFRESH, 16., SUB))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.show_schedule(selected.clone(), cx)
                                })),
                        )
                    })
                    .child(
                        button("close-jobs", "")
                            .child(icon(CLOSE, 17., SUB))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .id(scroll_id)
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(
                        div().flex().justify_center().child(
                            column()
                                .w_full()
                                .max_w(px(782.))
                                .p(px(32.))
                                .gap(px(22.))
                                .child(
                                    row()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(21.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(if creating {
                                                    "새 예약"
                                                } else if detail.is_some() {
                                                    "작업 상세"
                                                } else {
                                                    "모든 예약"
                                                }),
                                        )
                                        .when(!creating && detail.is_none(), |r| {
                                            r.child(
                                                primary("create-job", "새 예약")
                                                    .child(icon(ADD, 15., RAIL))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            if this.busy() {
                                                                return;
                                                            }
                                                            if let Some(agenda) = &mut this.agenda {
                                                                let form = Form::new(cx);
                                                                window.focus(
                                                                    &gpui::Focusable::focus_handle(
                                                                        &form.prompt,
                                                                        cx,
                                                                    ),
                                                                    cx,
                                                                );
                                                                agenda.form = Some(form);
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                            )
                                        }),
                                )
                                .child(section),
                        ),
                    ),
            )
            .child(
                row()
                    .px(px(22.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(badge("조회 전용", MINT, TINT))
                    .child(label("실행 시 별도 CLI 워커 필요"))
                    .child(
                        button("copy-worker", "dumbagent schedule worker")
                            .font_family("Consolas")
                            .bg(rgb(PANEL))
                            .child(icon(COPY, 14., SUB))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    "dumbagent schedule worker".into(),
                                ));
                                this.message =
                                    Some(("워커 실행 명령을 복사했습니다.".into(), false));
                                cx.notify();
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_round_trips_and_rejects_invalid_dates() {
        let local = "2026-12-15 09:30";
        assert_eq!(
            display_time(DateTime::parse_from_rfc3339(&date(local).unwrap()).unwrap()),
            local
        );
        assert!(date("2026-02-30 09:00").is_err());
    }
}

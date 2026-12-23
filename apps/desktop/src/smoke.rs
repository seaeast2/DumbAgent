//! Native window smoke test. The probe owns an isolated project and never
//! reads the user's settings, starts a model or grants an approval.
use crate::{Config, Desktop, EventData, Mode};
use agent_core::Status;
use anyhow::{Result, ensure};
use gpui::{Context, EntityInputHandler, Focusable, Keystroke, Window};
use std::{
    cell::Cell,
    fs,
    rc::Rc,
    time::{Duration, Instant},
};

pub struct Probe {
    pub config: Config,
    pub outcome: Rc<Cell<bool>>,
    pub long_history: bool,
    _root: tempfile::TempDir,
}

impl Probe {
    pub fn from_args() -> Result<Option<Self>> {
        let long_history = std::env::args_os().any(|arg| arg == "--smoke-test-long-history");
        let rich_content = std::env::args_os().any(|arg| arg == "--smoke-test-rich");
        if !rich_content && !long_history && !std::env::args_os().any(|arg| arg == "--smoke-test") {
            return Ok(None);
        }
        let root = tempfile::tempdir()?;
        let config = Config {
            rich_content,
            workspace: root.path().join("프로젝트"),
            data_dir: root.path().join("data"),
            ..Config::default()
        };
        fs::create_dir(&config.workspace)?;
        fs::write(config.workspace.join("sample.txt"), "한글 입력 확인")?;
        if rich_content {
            let samples = image::RgbImage::from_fn(512, 256, |x, y| {
                image::Rgb([(x / 2) as u8, y as u8, 160])
            });
            samples.save(config.workspace.join("한글 이미지.png"))?;
            samples.save(config.workspace.join("색상표.jpg"))?;
        }
        if long_history {
            seed_long_history(&config)?;
        }
        Ok(Some(Self {
            config,
            outcome: Rc::default(),
            long_history,
            _root: root,
        }))
    }

    pub fn verify(&self) -> Result<()> {
        ensure!(self.outcome.get(), "GPUI smoke test failed");
        ensure!(
            !self.config.workspace.join("cancelled.txt").exists(),
            "취소한 쓰기 작업이 실행되었습니다."
        );
        Ok(())
    }
}

const EVENTS: u64 = 10_000;
const LARGE: u64 = 100;

// Only called for the temporary project above, before the GUI clock starts.
// Exercise the real event encoder, artifact storage and desktop history path.
fn seed_long_history(config: &Config) -> Result<()> {
    use agent_core::{SessionStore, id};
    let store = dumbagent_store::Store::open(&config.data_dir)?;
    for index in 1..=2 {
        let session = id();
        let turn = id();
        let _lease = store.acquire(&session, &config.workspace)?;
        store.append(
            &session,
            &turn,
            EventData::TurnStarted {
                prompt: format!("긴 이력 {index}"),
                mode: Mode::Chat,
                contract: None,
            },
        )?;
        for seq in 2..=EVENTS {
            let mut text = format!("세션 {index} 항목 {seq}");
            if seq > EVENTS - LARGE {
                text.push_str(&" 본문".repeat(3000));
            }
            let event = if seq == EVENTS {
                EventData::TurnEnded {
                    status: Status::Success,
                    message: text,
                    outcome: None,
                }
            } else {
                EventData::Note { text }
            };
            ensure!(
                store.append(&session, &turn, event)?.seq == seq,
                "이력 순번 오류"
            );
        }
        ensure!(
            matches!(store.history_event(&session, EVENTS)?.data,
            EventData::TurnEnded { message, .. } if message.len() > 16 * 1024),
            "긴 본문 저장 실패"
        );
        eprintln!("GPUI fixture {index} · {EVENTS} events · {LARGE} large bodies");
    }
    Ok(())
}

fn deferred_tail(app: &Desktop, session: &str) -> bool {
    app.log.len() == LARGE as usize
        && app.log.iter().enumerate().all(|(i, event)| {
            event.session_id == session
                && event.seq == EVENTS - LARGE + 1 + i as u64
                && crate::history::deferred(event)
        })
}

pub fn run(
    window: &Window,
    cx: &mut Context<Desktop>,
    outcome: Rc<Cell<bool>>,
    long_history: bool,
) {
    let begin = Instant::now();
    let mut stage = 0;
    let mut progress = begin;
    let mut switched = begin;
    let mut input_samples = Vec::new();
    let mut switch_samples = Vec::new();
    let painted = Rc::new(Cell::new(None::<Duration>));
    // A window can paint while GPUI's active animation clock is suspended.
    // Measure the composer's own canvas paint, after text layout and glyphs.
    let measure = move |app: &Desktop,
                        started: Instant,
                        sample: Rc<Cell<Option<Duration>>>,
                        cx: &mut Context<Desktop>| {
        app.composer.update(cx, |input, cx| {
            input.after_paint = Some(Box::new(move || sample.set(Some(started.elapsed()))));
            cx.notify();
        });
        cx.notify();
    };
    let mut target = String::new();
    let mut warmups = if long_history { 2 } else { 0 };
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(if stage>=20 {10} else {150})).await;
            let next = this.update_in(cx, |app, window, cx| {
                if progress.elapsed().as_secs() > 30 || begin.elapsed().as_secs() > 180 || matches!(&app.message, Some((_, true))) {
                    eprintln!("GPUI smoke test stage {stage} failed after {:?}, busy={}, session={}, input chars={}, error={:?}",
                        begin.elapsed(), app.busy(), app.session.is_some(), app.composer.read(cx).text().chars().count(), app.message);
                    window.remove_window();
                    return false;
                }
                let current = stage;
                match stage {
                    0 if app.config.rich_content && app.ready && !app.busy() => {
                        app.choose_photos(vec![app.config.workspace.join("한글 이미지.png"),app.config.workspace.join("색상표.jpg")],cx);
                        app.rich.keep=true;
                        app.show_selection(cx);
                        switched=Instant::now();
                        stage=30;
                    }
                    30 if !app.busy() && app.rich.loaded(false)==2 => {
                        eprintln!("GPUI PNG + JPEG · first two thumbnails ready in {:?}",switched.elapsed());
                        let seq=app.log.iter().find(|e|matches!(e.data,EventData::AnswerReady{presentation:Some(_),..})).unwrap().seq;
                        app.open_photo(seq,0,window,cx);
                        stage=31;
                    }
                    31 if app.rich.loaded(true)==1 => {
                        window.defer(cx,|window,cx|{window.dispatch_keystroke(Keystroke::parse("right").unwrap(),cx);});
                        stage=32;
                    }
                    32 if app.rich.viewer.is_some_and(|(_,index)|index==1) && app.rich.loaded(true)==1 => {
                        window.defer(cx,|window,cx|{window.dispatch_keystroke(Keystroke::parse("escape").unwrap(),cx);});
                        stage=33;
                    }
                    33 if app.rich.viewer.is_none() && !app.busy() => {
                        app.choose_session(app.session.clone().unwrap(),cx);
                        stage=34;
                    }
                    34 if !app.busy() && app.rich.loaded(false)==2 => {
                        app.config.rich_content=false;
                        cx.notify();
                        stage=35;
                    }
                    35 if app.log.iter().any(|e|matches!(&e.data,EventData::AnswerReady{text,..} if text=="선택한 사진 2장")) => {
                        app.config.rich_content=true;
                        target=app.session.clone().unwrap();
                        app.request(crate::Request::Fork(target.clone(),None),"분기 확인",cx);
                        stage=36;
                    }
                    36 if !app.busy() && app.rich.loaded(false)==2 && app.session.as_ref()!=Some(&target) => {
                        app.request(crate::Request::Delete(app.session.clone().unwrap()),"분기 삭제 확인",cx);
                        stage=37;
                    }
                    37 if !app.busy() && app.session.is_none() && app.sessions.len()==1 => {
                        app.choose_session(target.clone(),cx);
                        stage=38;
                    }
                    38 if !app.busy() && app.rich.loaded(false)==2 => {
                        // A missing item before a valid one must not shift its saved reference.
                        app.start_blank(window,cx);
                        app.choose_photos(vec![app.config.workspace.join("missing.png"),app.config.workspace.join("색상표.jpg")],cx);
                        app.rich.keep=true;
                        app.show_selection(cx);
                        stage=39;
                    }
                    39 if !app.busy() && app.rich.loaded(false)==1 && app.log.iter().any(|e|matches!(&e.data,EventData::TurnEnded{status:Status::Failed,..})) => {
                        app.start_blank(window,cx);
                        app.choose_photos(vec![app.config.workspace.join("한글 이미지.png")],cx);
                        app.show_selection(cx);
                        switched=Instant::now();
                        stage=40;
                    }
                    40 if !app.busy() && app.rich.loaded(false)==1 => {
                        eprintln!("GPUI temporary photo ready in {:?}",switched.elapsed());
                        // Exercise the same late delivery as a CDN without network access.
                        let image = "https://cdn.example.org/album.png".to_owned();
                        let (seq, photo) = app.log.iter_mut().find_map(|event| {
                            let EventData::AnswerReady { presentation: Some(p), .. } = &mut event.data else { return None };
                            // Search cards arrive with live pixels and no deferred image URL.
                            p.sources.push(agent_core::SourceCard {
                                url: "https://photos.example.org/winter".into(),
                                title: "서울 겨울 사진".into(),
                                excerpt: "사진 검색 결과".into(),
                                at: "2026-12-23".into(), verified: false, image_url: None, photo_index: Some(0),
                            });
                            p.sources.push(agent_core::SourceCard {
                                url: "https://music.example.org/album".into(),
                                title: "앨범 · 미리보기 시험".into(),
                                excerpt: "발매일과 대표곡을 확인한 원문입니다.".into(),
                                at: "2026-12-23".into(), verified: true, image_url: Some(image.clone()), photo_index: None,
                            });
                            Some((event.seq,p.photos[0].clone()))
                        }).unwrap();
                        app.config.web=true;
                        app.config.web_images=true;
                        app.receive(crate::Update::SourcePhoto {session:app.session.clone().unwrap(),seq,url:image,photo},window,cx);
                        stage=42;
                    }
                    42 if app.rich.loaded(false)==2 && app.at_page_bottom() => {
                        eprintln!("GPUI web card thumbnail loaded inline");
                        app.config.web=false;
                        app.config.web_images=false;
                        app.choose_session(app.session.clone().unwrap(),cx);
                        stage=41;
                    }
                    41 if !app.busy() && app.rich.loaded(false)==0 && app.log.iter().any(|e|matches!(&e.data,EventData::AnswerReady{presentation:None,..})) => {
                        eprintln!("GPUI rich content · viewer, keyboard, session reload, fork, delete, missing file, temporary photo and text fallback OK");
                        outcome.set(true);
                        window.remove_window();
                        return false;
                    }
                    0 if app.config.rich_content=>{}
                    0 if long_history && app.ready && !app.busy() && app.sessions.len() == 2 => {
                        target = app.sessions[0].id.clone();
                        switched = Instant::now();
                        app.choose_session(target.clone(),cx);
                        stage = 22;
                    }
                    0 if long_history => {}
                    0 if app.ready && !app.busy() && app.composer.focus_handle(cx).is_rendered(window) => {
                        app.composer.update(cx, |input, cx| {
                            input.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
                            input.replace_and_mark_text_in_range(None, "하", None, window, cx);
                        });
                        window.defer(cx, |window, cx| {
                            window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
                        });
                        stage = 10;
                    }
                    10 if !app.busy() && app.session.is_none() && !app.composer.read(cx).composing() && app.composer.read(cx).text() == "하" => {
                        app.composer.update(cx, |input,cx| {
                            input.replace_text_in_range(Some(0..1), "한글\r\n시험", window, cx);
                        });
                        stage = 1;
                    }
                    1 if app.composer.read(cx).text() == "한글\n시험" => {
                        app.draft(r#"/tool search_text {"query":"한글"}"#, window, cx);
                        window.defer(cx, |window, cx| {
                            window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
                        });
                        stage = 2;
                    }
                    2 if !app.busy() && app.log.iter().any(|event| matches!(&event.data,
                        EventData::ToolFinished { result, .. } if result.success && result.output.contains("sample.txt:1:"))) => {
                        app.mode = Mode::Edit;
                        app.draft(r#"/tool create_file {"path":"cancelled.txt","content":"test"}"#, window, cx);
                        app.submit(window, cx);
                        stage = 3;
                    }
                    3 if app.approval.is_some() => {
                        app.cancel(cx);
                        stage = 4;
                    }
                    4 if !app.busy() && matches!(app.log.last().map(|event| &event.data),
                        Some(EventData::TurnEnded { status: Status::Cancelled, .. })) => {
                        app.choose_session(app.session.clone().unwrap(),cx);
                        stage = 5;
                    }
                    5 if !app.busy() && app.approval.is_none() && app.control.is_none() => {
                        if let Some(seq)=app.log.iter().find(|event|matches!(event.data,EventData::ApprovalRequested{..})).map(|event|event.seq) {
                            app.toggle(crate::Pane::Event(seq),cx);
                            crate::theme::toggle_light();
                            window.resize(gpui::size(gpui::px(620.),gpui::px(650.)));
                            stage = 6;
                        }
                    }
                    6 if window.viewport_size().width < gpui::px(840.) && app.approval.is_none() => {
                        app.start_blank(window,cx);
                        app.draft("/tool list_files {}",window,cx);
                        app.submit(window,cx);
                        stage = 19;
                    }
                    19 if !app.busy() && app.sessions.len()==2 => {
                        // On a narrow screen the automatic result inspector
                        // occupies the entire window. Return to the composer.
                        app.pane = crate::Pane::Closed;
                        app.sidebar_open = false;
                        cx.notify();
                        stage=20;
                    }
                    20 if !app.busy() && app.composer.focus_handle(cx).is_rendered(window) => {
                        let started=Instant::now();
                        app.draft(&format!("한글 입력 {}",input_samples.len()),window,cx);
                        measure(app, started, painted.clone(), cx);
                        stage=21;
                    }
                    21 if painted.get().is_some() => {
                        input_samples.push(painted.take().unwrap());
                        target=app.sessions.iter().find(|s|Some(&s.id)!=app.session.as_ref()).unwrap().id.clone();
                        switched=Instant::now();
                        app.choose_session(target.clone(),cx);
                        stage=22;
                    }
                    22 if !app.busy() && app.session.as_ref()==Some(&target) && app.approval.is_none() => {
                        if long_history && !deferred_tail(app, &target) {
                            eprintln!("GPUI invalid history page · entries={} · deferred={}", app.log.len(),
                                app.log.iter().filter(|e| crate::history::deferred(e)).count());
                            window.remove_window();
                            return false;
                        }
                        measure(app, switched, painted.clone(), cx);
                        stage=23;
                    }
                    23 if warmups > 0 && painted.get().is_some() => {
                        painted.take();
                        warmups -= 1;
                        if warmups == 0 {
                            stage=20;
                        } else {
                            target = app.sessions[1].id.clone();
                            switched = Instant::now();
                            app.choose_session(target.clone(),cx);
                            stage=22;
                        }
                    }
                    23 if painted.get().is_some() => {
                        switch_samples.push(painted.take().unwrap());
                        if switch_samples.len()<20 {
                            stage=20;
                        } else {
                            input_samples.sort_unstable();
                            switch_samples.sort_unstable();
                            let scope = if long_history { "2 x 10000 events, 100 deferred per page" } else { "two short sessions" };
                            eprintln!("GPUI {scope} · visible={} · scale={} · n=20 · input-to-paint p95 {:?} · switch-to-paint p95 {:?}",window.is_visible(),window.scale_factor(),input_samples[18],switch_samples[18]);
                            if long_history {
                                app.request(crate::Request::Earlier(target.clone(),app.log[0].seq),"earlier",cx);
                                stage=50;
                            } else {
                                app.settings(cx);
                                stage=7;
                            }
                        }
                    }
                    50 if !app.busy() && !app.page.at_latest(app.log.len()) => {
                        app.mode=Mode::ReadOnly;
                        app.draft("/tool list_files {}",window,cx);
                        app.submit(window,cx);
                        stage=51;
                    }
                    51 if !app.busy() && app.log.last().is_some_and(|e| e.seq>EVENTS)
                        && app.page.following(app.log.len()) && app.at_page_bottom() => {
                        eprintln!("GPUI submit from earlier history reached latest page and bottom");
                        app.settings(cx);
                        stage=7;
                    }
                    7 if app.setup.is_some() => {
                        outcome.set(true);
                        window.remove_window();
                        return false;
                    }
                    _ => {}
                }
                if current != stage || (stage>=30 && !window.is_visible()) {
                    if current!=stage {progress = Instant::now();}
                    // GPUI stops requesting frames for a hidden HWND. The
                    // packaged probe must still exercise layout and painting.
                    if !window.is_visible() {
                        window.defer(cx, |window, cx| {
                            window.refresh();
                            window.draw(cx).clear(cx);
                        });
                    }
                }
                true
            });
            if !matches!(next, Ok(true)) { break; }
        }
    }).detach();
}

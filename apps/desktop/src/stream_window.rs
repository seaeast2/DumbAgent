//! Run in a dedicated test process on a Windows desktop with an explicitly
//! selected local runner. No user settings, project, endpoint or approvals.
use super::*;
use agent_core::{SessionStore, Status};
use anyhow::{Context as _, Result, ensure};
use std::{
    cell::Cell,
    fs,
    rc::Rc,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires a Windows desktop and a local streaming DumbRunner"]
fn stop_then_close_during_generation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut config = Config {
        workspace: root.path().join("project"),
        data_dir: root.path().join("state"),
        runner: dumbagent_runtime::RunnerConfig {
            exe: PathBuf::from(
                std::env::var_os("DUMBAGENT_TEST_RUNNER").context("set DUMBAGENT_TEST_RUNNER")?,
            )
            .canonicalize()?,
            config: PathBuf::from(
                std::env::var_os("DUMBAGENT_TEST_CONFIG").context("set DUMBAGENT_TEST_CONFIG")?,
            )
            .canonicalize()?,
            model: Some(std::env::var("DUMBAGENT_TEST_MODEL")?),
            ..Default::default()
        },
        ..Config::default()
    };
    config.runner.features.stream_text = true;
    fs::create_dir(&config.workspace)?;
    let closing = Rc::new(Cell::new(None));
    let stamp = closing.clone();
    run_desktop(Ok(config.clone()), move |window, cx| {
        let mut stage = 0u8;
        let started = Instant::now();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let next = this.update_in(cx, |app, window, cx| {
                    if started.elapsed() > Duration::from_secs(180)
                        || matches!(app.message, Some((_, true)))
                        || (matches!(stage, 1 | 3) && !app.busy())
                    {
                        eprintln!("stream probe failed at {stage}: {:?}", app.message);
                        window.remove_window();
                        return false;
                    }
                    match stage {
                        0 | 2 if app.ready && !app.busy() => {
                            if stage == 2
                                && !matches!(
                                    app.log.last().map(|event| &event.data),
                                    Some(EventData::TurnEnded {
                                        status: Status::Cancelled,
                                        ..
                                    })
                                )
                            {
                                eprintln!("first turn was not cancelled");
                                window.remove_window();
                                return false;
                            }
                            app.mode = Mode::Chat;
                            app.draft(
                                "1부터 100까지 각 숫자를 한글로 한 줄씩 적어 줘.",
                                window,
                                cx,
                            );
                            app.submit(window, cx);
                            stage += 1;
                        }
                        1 | 3
                            if app.streaming && !app.stream.is_empty() && app.control.is_some() =>
                        {
                            eprintln!(
                                "stage {stage} received {} bytes after {:?}",
                                app.stream.len(),
                                started.elapsed()
                            );
                            if stage == 3 {
                                stamp.set(Some(Instant::now()));
                                window.remove_window();
                                return false;
                            }
                            app.cancel(cx);
                            stage = 2;
                        }
                        _ => {}
                    }
                    true
                });
                if !matches!(next, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    })?;
    let elapsed = closing
        .get()
        .context("did not close on the second live response")?
        .elapsed();
    let store = dumbagent_store::Store::open(&config.data_dir)?;
    let sessions = store.sessions()?;
    ensure!(sessions.len() == 1);
    let id = &sessions[0].id;
    let log = store.history(id, 0)?;
    ensure!(log.len() == 6, "expected six events, saw {}", log.len());
    for (index, event) in log.iter().enumerate() {
        ensure!(event.seq == (index + 1) as u64);
    }
    let (turns, remainder) = log.as_chunks::<3>();
    ensure!(turns.len() == 2 && remainder.is_empty());
    for [start, request, end] in turns {
        ensure!(
            matches!(
                start.data,
                EventData::TurnStarted {
                    mode: Mode::Chat,
                    ..
                }
            ) && matches!(request.data, EventData::ModelStarted { .. })
                && matches!(
                    end.data,
                    EventData::TurnEnded {
                        status: Status::Cancelled,
                        ..
                    }
                )
                && start.turn_id == request.turn_id
                && request.turn_id == end.turn_id
        );
    }
    ensure!(turns[0][0].turn_id != turns[1][0].turn_id);
    let _lease = store.acquire(id, &config.workspace.canonicalize()?)?;
    ensure!(fs::read_dir(&config.workspace)?.next().is_none());
    eprintln!(
        "two cancelled turns, {} events, window removal to worker join {elapsed:?}",
        log.len()
    );
    Ok(())
}

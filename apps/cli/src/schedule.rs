use anyhow::Result;
use dumbagent_runtime::{
    Config,
    schedule::{Entry, Job, Scheduler, State},
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, clap::Subcommand)]
pub enum Schedule {
    /// Retain every log entry, report only changed results or failures.
    Notifications {
        id: String,
        #[arg(long)]
        changed_only: bool,
    },
    /// Schedule a read-only task in the current workspace.
    Add {
        /// RFC3339 first run with a fixed offset, e.g. 2026-12-13T09:00:00+09:00.
        #[arg(long)]
        at: String,
        /// Repeat at a fixed second interval. Omit to run once.
        #[arg(long)]
        every_secs: Option<u32>,
        /// Repeat on the computer's local wall clock. Month end clamps to the last day.
        #[arg(long,conflicts_with="every_secs",value_parser=["daily","weekly","monthly"])]
        calendar: Option<String>,
        /// Maximum number of runs. Defaults to no limit for repeating tasks.
        #[arg(long)]
        max_runs: Option<u32>,
        /// RFC3339 end of the allowed execution window, inclusive.
        #[arg(long)]
        until: Option<String>,
        prompt: String,
    },
    /// Show schedules, including completed and suspended jobs.
    List,
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    Edit {
        id: String,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        prompt: Option<String>,
    },
    Preview {
        id: String,
        #[arg(long, default_value_t = 5)]
        limit: u32,
    },
    Status,
    /// Request a graceful stop for the worker using this data directory.
    Stop,
    /// Keep a worker-owned runner warm for up to 86400 seconds. Zero releases it after every job.
    Idle {
        seconds: u32,
    },
    /// Cancel an active schedule or a job awaiting input.
    Cancel {
        id: String,
    },
    /// Stay in the foreground and run due jobs while the desktop app is closed.
    Worker {
        /// Process currently due jobs once, then exit.
        #[arg(long)]
        once: bool,
    },
    /// Show recent events, optionally filtered by schedule ID.
    Logs {
        id: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
}

fn print_job(job: &Job, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string(job)?);
    } else {
        println!(
            "{}  {:?}  {}  {}회  {}\n  {}",
            job.id,
            job.state,
            job.due.to_rfc3339(),
            job.runs,
            job.workspace.display(),
            job.prompt
        );
    }
    Ok(())
}

fn print_entry(entry: &Entry, json: bool) {
    if json {
        println!("{}", serde_json::json!(entry));
    } else {
        println!(
            "{}  {}  {:?}  {}  세션 {}",
            entry.timestamp.to_rfc3339(),
            entry.id,
            entry.state,
            entry.message,
            entry.session_id.as_deref().unwrap_or("-")
        );
    }
}

pub async fn run(command: Schedule, config: Config, json: bool) -> Result<u8> {
    let scheduler = Scheduler::open(config)?;
    match command {
        Schedule::Notifications { id, changed_only } => {
            print_entry(&scheduler.notifications(&id, changed_only)?, json)
        }
        Schedule::Pause { id } => {
            print_entry(&scheduler.change(&id, Some(true), None, None)?, json)
        }
        Schedule::Resume { id } => {
            print_entry(&scheduler.change(&id, Some(false), None, None)?, json)
        }
        Schedule::Edit { id, at, prompt } => {
            print_entry(&scheduler.change(&id, None, at.as_deref(), prompt)?, json)
        }
        Schedule::Preview { id, limit } => {
            for at in scheduler.preview(&id, limit)? {
                if json {
                    println!("{}", serde_json::json!({"id":id,"at":at}));
                } else {
                    println!("{}", at.to_rfc3339());
                }
            }
        }
        Schedule::Stop => {
            let requested = scheduler.request_stop()?;
            if json {
                println!("{}", serde_json::json!({"requested":requested}));
            } else {
                println!(
                    "{}",
                    if requested {
                        "워커 중지 요청됨"
                    } else {
                        "실행 중인 워커가 없습니다."
                    }
                );
            }
        }
        Schedule::Idle { seconds } => {
            scheduler.set_idle_seconds(seconds)?;
            if json {
                println!("{}", serde_json::json!({"idle_seconds":seconds}));
            } else {
                println!("유휴 러너 유지 {seconds}초");
            }
        }
        Schedule::Status => {
            let status = scheduler.worker_status()?;
            if json {
                println!("{}", serde_json::to_string(&status)?);
            } else {
                let state = if status.stopping {
                    "중지 요청됨"
                } else if status.running {
                    "실행 중"
                } else {
                    "중지됨"
                };
                println!(
                    "예약 워커 {state} · 유휴 유지 {}초 · {}",
                    status.idle_seconds,
                    status.ledger.display()
                );
                if let Some(entry) = status.last_error {
                    println!("최근 오류 {} · {}", entry.timestamp, entry.message);
                }
            }
        }
        Schedule::Add {
            calendar,
            at,
            every_secs,
            max_runs,
            until,
            prompt,
        } => {
            print_job(
                &scheduler.add_with_calendar(
                    prompt,
                    &at,
                    every_secs,
                    max_runs,
                    until.as_deref(),
                    calendar,
                )?,
                json,
            )?;
            if !json {
                eprintln!("예약 시간에 dumbagent schedule worker 프로세스가 실행 중이어야 합니다.");
            }
        }
        Schedule::List => {
            for job in scheduler.list()? {
                print_job(&job, json)?;
            }
        }
        Schedule::Cancel { id } => print_entry(&scheduler.cancel(&id)?, json),
        Schedule::Logs { id, limit } => {
            for entry in scheduler.logs(id.as_deref(), limit)? {
                print_entry(&entry, json);
            }
        }
        Schedule::Worker { once } => {
            let stop = CancellationToken::new();
            let signal = stop.clone();
            let listener = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    signal.cancel();
                }
            });
            let mut code = 0;
            let result = scheduler
                .worker(once, stop.clone(), |entry| {
                    print_entry(entry, json);
                    if once {
                        match entry.state {
                            State::Waiting if code == 0 => code = 3,
                            State::Failed | State::Interrupted => code = 1,
                            _ => (),
                        }
                    }
                })
                .await;
            listener.abort();
            result?;
            return Ok(if stop.is_cancelled() { 130 } else { code });
        }
    }
    Ok(0)
}

use anyhow::Result;
use dumbagent_runtime::{
    Config,
    schedule::{Entry, Job, Scheduler, State},
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, clap::Subcommand)]
pub enum Schedule {
    /// Schedule a read-only task in the current workspace.
    Add {
        /// RFC3339 first run with a fixed offset, e.g. 2026-12-13T09:00:00+09:00.
        #[arg(long)]
        at: String,
        /// Repeat at a fixed second interval. Omit to run once.
        #[arg(long)]
        every_secs: Option<u32>,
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
    /// Cancel an active schedule or a job awaiting input.
    Cancel { id: String },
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
        Schedule::Add {
            at,
            every_secs,
            max_runs,
            until,
            prompt,
        } => {
            print_job(
                &scheduler.add(prompt, &at, every_secs, max_runs, until.as_deref())?,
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

mod schedule;
use agent_core::{EventData, Mode, Status};
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use dumbagent_runtime::{Config, Runtime};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};
use tokio::io::{AsyncBufReadExt, BufReader, Lines, Stdin};

#[derive(Parser)]
#[command(name = "dumbagent", version, about = "DumbRunner 로컬 에이전트")]
struct Options {
    #[command(subcommand)]
    action: Command,
    #[arg(long, global = true)]
    workspace: Option<PathBuf>,
    /// Use a running loopback server instead of launching DumbRunner.
    #[arg(long, global = true, conflicts_with = "runner")]
    endpoint: Option<String>,
    #[arg(long, global = true)]
    runner: Option<PathBuf>,
    #[arg(long, global = true)]
    runner_config: Option<PathBuf>,
    #[arg(long, global = true)]
    model: Option<String>,
    /// Text only. No tools are available in this mode.
    #[arg(long,global=true,conflicts_with_all=["edit","read_only"])]
    chat_only: bool,
    #[arg(long, global = true, conflicts_with = "edit")]
    read_only: bool,
    /// Request review before modifying files or starting a program. Unattended exec denies unreviewed changes.
    #[arg(long, global = true)]
    edit: bool,
    #[arg(long, global = true)]
    json: bool,
}
#[derive(Subcommand)]
enum Command {
    /// Check the runner and run a small inference.
    Doctor,
    /// Interactive conversation. Type /help for shortcuts.
    Chat,
    /// Single noninteractive turn.
    Exec {
        prompt: String,
        #[arg(long)]
        session: Option<String>,
        /// Approve one previously reviewed file diff under --edit. Never authorizes programs.
        #[arg(long, requires = "edit")]
        allow_change: Option<String>,
    },
    Resume {
        session: String,
    },
    Sessions,
    History {
        session: String,
        #[arg(long, default_value_t = 0)]
        after: u64,
    },
    Export {
        session: String,
    },
    Fork {
        session: String,
        #[arg(long)]
        through: Option<u64>,
    },
    Delete {
        session: String,
        #[arg(long)]
        confirm: bool,
    },
    Restore {
        checkpoint: String,
        #[arg(long)]
        confirm: bool,
    },
    Tools,
    /// Add, inspect and run read-only schedules.
    #[command(subcommand)]
    Schedule(schedule::Schedule),
    /// Show user configuration or save supplied connection options.
    Config {
        #[arg(long)]
        save: bool,
    },
}

fn print_json(value: impl serde::Serialize) -> Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &value)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(())
}
fn untrusted(text: &str) -> String {
    text.chars()
        .filter(|c| {
            (!c.is_control() || matches!(c, '\n' | '\t'))
                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect()
}

struct Client {
    rt: Runtime,
    json: bool,
    mode: Mode,
    session: Option<String>,
    lines: Lines<BufReader<Stdin>>,
    allow_change: Option<String>,
}
impl Client {
    async fn line(&mut self, prompt: &str) -> Result<Option<String>> {
        eprint!("{prompt}");
        io::stderr().flush()?;
        Ok(self.lines.next_line().await?)
    }
    async fn run_turn(&mut self, prompt: String, interactive: bool) -> Result<u8> {
        let mut handle = tokio::select! {
            _=tokio::signal::ctrl_c()=>return Ok(130),
            r=self.rt.start(self.session.clone(),prompt,self.mode)=>r?,
        };
        self.session = Some(handle.session_id.clone());
        let mut missing_input = false;
        loop {
            let event = tokio::select! {
                _=tokio::signal::ctrl_c()=>{handle.control.cancel();continue},
                e=handle.events.recv()=>e.context("작업이 종료 기록 없이 중단되었습니다")?,
            };
            if self.json {
                print_json(&event)?;
            }
            match event.data {
                EventData::TurnStarted { .. } if !self.json => {
                    eprintln!("세션 {}", event.session_id)
                }
                EventData::ModelStarted { model } if !self.json => {
                    eprintln!("추론 · {}", untrusted(&model))
                }
                EventData::Note { text } if !self.json => eprintln!("{}", untrusted(&text)),
                EventData::ToolStarted { call, .. } if !self.json => {
                    eprintln!("실행 · {}", untrusted(&call.name))
                }
                EventData::ToolFinished { name, result, .. } if !self.json => {
                    eprintln!(
                        "{} · {} · 종료 코드 {:?}{}",
                        untrusted(&name),
                        if result.success { "성공" } else { "실패" },
                        result.exit_code,
                        if result.truncated {
                            " · 일부 출력"
                        } else {
                            ""
                        }
                    );
                    if let Some(id) = result.checkpoint {
                        eprintln!("복원 ID {id}")
                    }
                    if interactive || !result.success {
                        eprintln!("{}", untrusted(&result.output))
                    }
                }
                EventData::QuestionAsked { question_id, text } => {
                    if interactive {
                        let question = format!("{}\n> ", untrusted(&text));
                        let answer = tokio::select! {
                            _=tokio::signal::ctrl_c()=>None,
                            r=self.line(&question)=>r?,
                        };
                        if let Some(answer) = answer {
                            handle.control.answer(question_id, answer)
                        } else {
                            handle.control.cancel()
                        }
                    } else {
                        missing_input = true;
                        handle.control.cancel();
                    }
                }
                EventData::ApprovalRequested {
                    approval_id,
                    change_id,
                    preview,
                    risk,
                    call,
                    ..
                } => {
                    let scoped = !interactive
                        && self.mode == Mode::Edit
                        && risk == agent_core::Risk::Write
                        && matches!(call.name.as_str(), "apply_patch" | "create_file")
                        && change_id.is_some()
                        && change_id == self.allow_change;
                    let allow = if scoped {
                        self.allow_change.take();
                        true
                    } else if interactive {
                        eprintln!(
                            "승인 요청 · {:?} · {}\n{}\n{}",
                            risk,
                            untrusted(&call.name),
                            untrusted(&call.args.to_string()),
                            untrusted(&preview)
                        );
                        tokio::select! {
                            _=tokio::signal::ctrl_c()=>{handle.control.cancel();continue},
                            r=self.line("이번 한 번만 허용하시겠습니까? [y/N] ")=>r?.is_some_and(|s|s.trim().eq_ignore_ascii_case("y")),
                        }
                    } else {
                        if !self.json
                            && let Some(id) = change_id
                        {
                            eprintln!("{}\n검토용 변경 ID {id}", untrusted(&preview));
                        }
                        false
                    };
                    handle.control.approve(approval_id, allow);
                }
                EventData::AnswerReady { text } if !self.json => println!("{}", untrusted(&text)),
                EventData::TurnEnded { status, message } => {
                    if !self.json && status != Status::Success {
                        eprintln!("{}", untrusted(&message))
                    }
                    return Ok(if missing_input {
                        3
                    } else {
                        match status {
                            Status::Success => 0,
                            Status::Denied => 3,
                            Status::Cancelled => 130,
                            _ => 1,
                        }
                    });
                }
                _ => {}
            }
        }
    }
    async fn chat(&mut self) -> Result<u8> {
        if let Some(key) = &self.session {
            for e in self.rt.history(key)? {
                if self.json {
                    print_json(&e)?;
                    continue;
                }
                match e.data {
                    EventData::TurnStarted { prompt, .. } => eprintln!("> {}", untrusted(&prompt)),
                    EventData::AnswerReady { text } => println!("{}", untrusted(&text)),
                    EventData::TurnEnded { status, message } if status != Status::Success => {
                        eprintln!("{}", untrusted(&message))
                    }
                    _ => {}
                }
            }
        }
        eprintln!("/help 명령 안내 · /exit 종료 · 모드 {:?}", self.mode);
        loop {
            let line =
                tokio::select! {_=tokio::signal::ctrl_c()=>return Ok(130),l=self.line("> ")=>l?};
            let Some(line) = line else { return Ok(0) };
            match line.trim() {
                "" => continue,
                "/exit" | "/quit" => return Ok(0),
                "/help" => eprintln!(
                    "/chat 대화 · /read 조회 · /edit 승인 후 편집 · /tools 도구 목록 · /tool 이름 {{JSON}} · /new 새 대화 · /exit 종료"
                ),
                "/chat" => self.mode = Mode::Chat,
                "/read" => self.mode = Mode::ReadOnly,
                "/edit" => self.mode = Mode::Edit,
                "/new" => self.session = None,
                "/tools" => {
                    for spec in self.rt.specs() {
                        eprintln!("{:?} {} {}", spec.risk, spec.name, spec.description)
                    }
                }
                _ => {
                    if let Err(e) = self.run_turn(line, true).await {
                        eprintln!("{e:#}")
                    }
                }
            }
        }
    }
    async fn execute(&mut self, action: Command) -> Result<u8> {
        match action {
            Command::Doctor => {
                let report = self.rt.diagnose().await?;
                if self.json {
                    print_json(serde_json::json!({"ok":true,"report":report}))?
                } else {
                    println!("{report}")
                }
            }
            Command::Exec { prompt, .. } => return self.run_turn(prompt, false).await,
            Command::Chat | Command::Resume { .. } => return self.chat().await,
            Command::Sessions => {
                for s in self.rt.sessions()? {
                    if self.json {
                        print_json(&s)?
                    } else {
                        println!(
                            "{}\t{}\t{}",
                            s.id,
                            untrusted(&s.title),
                            s.workspace.display()
                        )
                    }
                }
            }
            Command::History { session, after } => {
                for e in self.rt.history_after(&session, after)? {
                    print_json(e)?
                }
            }
            Command::Export { session } => println!("{}", self.rt.export(&session)?),
            Command::Fork { session, through } => println!("{}", self.rt.fork(&session, through)?),
            Command::Delete { session, confirm } => {
                ensure!(confirm, "세션 삭제는 --confirm이 필요합니다");
                self.rt.delete(&session)?
            }
            Command::Restore {
                checkpoint,
                confirm,
            } => {
                ensure!(confirm, "파일 복원은 --confirm이 필요합니다");
                println!("{}", self.rt.restore(&checkpoint)?)
            }
            Command::Tools => {
                for spec in self.rt.specs() {
                    if self.json {
                        print_json(&spec)?
                    } else {
                        println!("{:?} {} {}", spec.risk, spec.name, spec.description)
                    }
                }
            }
            Command::Config { .. } | Command::Schedule(_) => unreachable!(),
        }
        Ok(0)
    }
}

async fn run(opts: Options) -> Result<u8> {
    let mut config = Config::load()?;
    if let Some(exe) = opts.runner {
        config.runner.exe = exe.canonicalize()?;
        config.runner.endpoint = None;
    }
    if let Some(path) = opts.runner_config {
        config.runner.config = path.canonicalize()?
    }
    if let Some(endpoint) = opts.endpoint {
        config.runner.endpoint = Some(endpoint)
    }
    if let Some(model) = opts.model {
        config.runner.model = Some(model)
    }
    config.workspace = opts.workspace.clone().unwrap_or(std::env::current_dir()?);
    if let Command::Schedule(command) = opts.action {
        return schedule::run(command, config, opts.json).await;
    }
    if let Command::Config { save } = opts.action {
        if save {
            config.save()?
        }
        eprintln!("{}", Config::path().display());
        if opts.json {
            print_json(config)?
        } else {
            println!("{}", toml::to_string_pretty(&config)?)
        }
        return Ok(0);
    }
    let session = match &opts.action {
        Command::Exec { session, .. } => session.clone(),
        Command::Resume { session } => Some(session.clone()),
        _ => None,
    };
    if let Some(id) = &session
        && opts.workspace.is_none()
    {
        let store = dumbagent_store::Store::open(&config.data_dir)?;
        config.workspace = store
            .sessions()?
            .into_iter()
            .find(|s| s.id == *id)
            .context("세션을 찾을 수 없습니다")?
            .workspace;
    }
    let rt = Runtime::open(config)?;
    let mut client = Client {
        rt,
        json: opts.json,
        session,
        mode: if opts.edit {
            Mode::Edit
        } else if opts.chat_only {
            Mode::Chat
        } else {
            Mode::ReadOnly
        },
        lines: BufReader::new(tokio::io::stdin()).lines(),
        allow_change: match &opts.action {
            Command::Exec { allow_change, .. } => allow_change.clone(),
            _ => None,
        },
    };
    let result = client.execute(opts.action).await;
    client.rt.shutdown().await;
    result
}

#[tokio::main]
async fn main() -> ExitCode {
    let opts = Options::parse();
    let config_error =
        Config::load().is_err() || opts.workspace.as_ref().is_some_and(|p| !p.is_dir());
    match run(opts).await {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("{}", untrusted(&format!("{err:#}")));
            ExitCode::from(if config_error { 2 } else { 1 })
        }
    }
}

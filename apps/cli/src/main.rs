mod data;
mod profiles;
mod schedule;
use agent_core::{EventData, Mode, Status};
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use dumbagent_runtime::{Config, Runtime};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};
use tokio::io::{AsyncBufReadExt, BufReader, Lines, Stdin};

#[derive(Parser)]
#[command(
    name = "dumbagent",
    version,
    about = "DumbRunner / llama.cpp 로컬 에이전트"
)]
struct Options {
    #[command(subcommand)]
    action: Command,
    #[arg(long, global = true)]
    workspace: Option<PathBuf>,
    /// Use llama.cpp with --runner <llama-server> --runner-config <model.gguf> or --endpoint.
    #[arg(long, global = true)]
    llama_cpp: bool,
    /// Use a running loopback server instead of launching a process.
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
    /// Enable experimental tool recovery for this conversation or command.
    #[arg(long, global = true)]
    agent_loop: bool,
    /// Enable experimental passage retrieval for read-only fact questions.
    #[arg(long, global = true)]
    knowledge_engine: bool,
    #[arg(long, global = true)]
    json: bool,
    /// Show plain chat as it arrives. Process output is marked separately on stderr.
    #[arg(long, global = true, conflicts_with = "json")]
    stream: bool,
}
#[derive(Subcommand)]
enum Command {
    /// Check the runner and run a small inference.
    Doctor {
        #[arg(long)]
        fast: bool,
        #[arg(long,default_value_t=180,value_parser=clap::value_parser!(u64).range(1..=1800))]
        timeout_secs: u64,
    },
    /// Interactive conversation. Type /help for shortcuts.
    Chat,
    /// Read the Ubuntu desktop. Use --edit for one reviewed click and optional text.
    #[cfg(target_os = "linux")]
    Pc {
        goal: String,
        /// Type printable ASCII after the click, without pressing Enter.
        #[arg(long, requires = "edit")]
        type_text: Option<String>,
    },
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
    /// Rebuild a source-linked summary through the last complete turn.
    Summary {
        session: String,
        #[arg(long)]
        through: Option<u64>,
    },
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
    /// Review a completed checkpoint. Use --confirm to permanently drop its restore data.
    ForgetCheckpoint {
        checkpoint: String,
        #[arg(long)]
        confirm: bool,
    },
    Tools,
    /// Add, inspect and run read-only schedules.
    #[command(subcommand)]
    Schedule(schedule::Schedule),
    /// Inspect, back up or restore data without starting the runner or worker.
    #[command(subcommand)]
    Data(data::Data),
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
fn write_delta(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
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
    startup: dumbagent_runtime::RunnerConfig,
    pending_profile: Option<String>,
    json: bool,
    stream: bool,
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
        let mut visible = String::new();
        loop {
            let event = tokio::select! {
                biased;
                _=tokio::signal::ctrl_c()=>{handle.control.cancel();continue},
                // Always drain the bounded channels, even in quiet or JSON mode.
                // A final event follows all deltas and must not print the answer twice.
                Some(delta)=handle.deltas.recv()=>{
                    if self.stream{
                        let clean=untrusted(&delta);
                        if let Err(err)=write_delta(&clean){
                            handle.control.cancel();
                            return Err(err.into());
                        }
                        visible.push_str(&clean);
                    }
                    continue
                },
                Some(chunk)=handle.terminal.recv()=>{
                    if self.stream{
                        for line in untrusted(&chunk).lines(){eprintln!("프로세스 │ {line}");}
                    }
                    continue
                },
                e=handle.events.recv()=>e.context("작업이 종료 기록 없이 중단되었습니다")?,
            };
            if self.json {
                print_json(&event)?;
            }
            match event.data {
                EventData::TurnStarted { contract, .. } if !self.json => {
                    if let Some(plan) = contract {
                        eprintln!("작업 · {}", untrusted(&plan.steps.join(" → ")));
                        for item in plan.forbidden {
                            eprintln!("제약 · {}", untrusted(&item));
                        }
                    }
                    eprintln!("세션 {}", event.session_id)
                }
                EventData::ModelStarted { model } if !self.json => {
                    eprintln!("추론 · {}", untrusted(&model))
                }
                EventData::ModelFinished {
                    queue_ms,
                    stats,
                    elapsed_ms,
                    ..
                } if !self.json => {
                    let measured = |key: &str| {
                        stats
                            .as_ref()
                            .and_then(|v| v[key].as_f64())
                            .map_or_else(|| "미측정".to_owned(), |v| format!("{v:.1}ms"))
                    };
                    eprintln!(
                        "총 {elapsed_ms}ms · 클라이언트 대기 {queue_ms}ms · 서버 대기 {} · 로드 {} · 서버 첫 토큰 {}",
                        measured("queue_ms"),
                        measured("text_load_ms"),
                        measured("ttft_ms")
                    );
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
                            if self.defer_switch(&answer) {
                                handle.control.cancel();
                                continue;
                            }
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
                            r=self.line("이번 한 번만 허용하시겠습니까? [y/N] ")=>{
                                let answer=r?.unwrap_or_default();
                                if self.defer_switch(&answer){
                                    handle.control.cancel();
                                    continue;
                                }
                                answer.trim().eq_ignore_ascii_case("y")
                            },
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
                EventData::AnswerReady { text, presentation } if !self.json => {
                    let answer = untrusted(&text);
                    println!("{}", answer.strip_prefix(&visible).unwrap_or(&answer));
                    visible.clear();
                    print_presentation(&text, presentation);
                }
                EventData::TurnEnded {
                    status,
                    message,
                    outcome,
                } => {
                    if !visible.is_empty() {
                        println!();
                        eprintln!("응답 중단 · 위 내용은 부분 응답입니다");
                    }
                    if !self.json
                        && let Some(outcome) = outcome
                    {
                        for item in outcome.outstanding {
                            eprintln!("미해결 · {}", untrusted(&item));
                        }
                    }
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
                    EventData::AnswerReady { text, presentation } => {
                        println!("{}", untrusted(&text));
                        print_presentation(&text, presentation);
                    }
                    EventData::TurnEnded {
                        status, message, ..
                    } if status != Status::Success => {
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
                    "/chat 대화 · /read 조회 · /edit 승인 후 편집 · /profile [chat|search|edit|media|default] 모델 · /tools 도구 목록 · /tool 이름 {{JSON}} · /new 새 대화 · /exit 종료"
                ),
                "/profile" => self.list_profiles(),
                arg if arg.starts_with("/profile ") => {
                    if let Err(err) = self.choose_profile(arg[9..].trim()).await {
                        eprintln!("{}", untrusted(&err.to_string()));
                    }
                }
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
                    if let Some(name) = self.pending_profile.take()
                        && let Err(err) = self.choose_profile(&name).await
                    {
                        eprintln!("{}", untrusted(&err.to_string()));
                    }
                }
            }
        }
    }
    async fn execute(&mut self, action: Command) -> Result<u8> {
        match action {
            Command::Doctor { fast, timeout_secs } => {
                let cancel = tokio_util::sync::CancellationToken::new();
                let report = tokio::select! {
                    r=self.rt.diagnose_with((!fast).then_some(timeout_secs),cancel.clone())=>r?,
                    _=tokio::signal::ctrl_c()=>{cancel.cancel();return Ok(130)}
                };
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
            Command::Summary { session, through } => {
                for item in self.rt.summarize(&session, through)? {
                    print_json(item)?;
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
                eprintln!(
                    "세션과 요약, 다른 분기에서 쓰지 않는 산출물을 삭제합니다. 프로젝트 기억, 메모, 웹 보관본, 체크포인트와 별도 백업은 유지합니다."
                );
                ensure!(confirm, "세션 삭제는 --confirm이 필요합니다");
                self.rt.delete(&session)?
            }
            Command::ForgetCheckpoint {
                checkpoint,
                confirm,
            } => {
                println!("{}", self.rt.retire_checkpoint(&checkpoint, confirm)?)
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
            #[cfg(target_os = "linux")]
            Command::Pc { .. } => unreachable!(),
            Command::Config { .. } | Command::Schedule(_) | Command::Data(_) => unreachable!(),
        }
        Ok(0)
    }
}

async fn run(opts: Options) -> Result<u8> {
    #[cfg(target_os = "linux")]
    if let Command::Pc { goal, type_text } = &opts.action {
        use std::os::unix::process::CommandExt;
        ensure!(
            !opts.json && !opts.stream && !opts.chat_only && opts.workspace.is_none(),
            "pc는 독립 화면 세션에서 실행됩니다."
        );
        ensure!(!opts.edit || io::stdin().is_terminal(), "대화형 승인 필요");
        let mut cmd = std::process::Command::new("/usr/bin/python3");
        cmd.args(["-I", "-c", include_str!("pc.py")])
            .arg(std::env::current_exe()?)
            .arg(if opts.edit { "edit" } else { "read" })
            .arg(type_text.as_deref().unwrap_or_default())
            .arg(goal);
        if opts.llama_cpp {
            cmd.arg("--llama-cpp");
        }
        if let Some(path) = &opts.runner_config {
            cmd.arg("--runner-config").arg(path.canonicalize()?);
        }
        if let Some(path) = &opts.runner {
            cmd.arg("--runner").arg(path.canonicalize()?);
        }
        if let Some(endpoint) = &opts.endpoint {
            cmd.arg("--endpoint").arg(endpoint);
        }
        if let Some(model) = &opts.model {
            cmd.arg("--model").arg(model);
        }
        return Err(cmd.exec().into());
    }
    if let Command::Data(action) = opts.action {
        return data::run(action);
    }
    let mut config = Config::load()?;
    if opts.knowledge_engine {
        config.knowledge_engine = true;
    }
    if (opts.agent_loop || opts.knowledge_engine)
        && matches!(
            &opts.action,
            Command::Chat | Command::Exec { .. } | Command::Resume { .. }
        )
    {
        config.agent_loop = true;
    }
    // A binary/config explicitly selected for a single invocation must not be
    // replaced by the saved purpose profile when no model ID was specified.
    if (opts.runner.is_some() || opts.runner_config.is_some())
        && matches!(
            &opts.action,
            Command::Chat | Command::Exec { .. } | Command::Resume { .. }
        )
    {
        config.runner.profiles.clear();
    }
    if opts.stream
        && matches!(
            &opts.action,
            Command::Chat | Command::Exec { .. } | Command::Resume { .. }
        )
    {
        config.runner.features.stream_text = true;
    }
    if opts.llama_cpp
        || opts.runner.is_some()
        || opts.runner_config.is_some()
        || opts.endpoint.is_some()
    {
        if config.runner.llama_cpp != opts.llama_cpp {
            config.runner.model = None;
            config.runner.endpoint = None;
        }
        config.runner.llama_cpp = opts.llama_cpp;
    }
    if let Some(exe) = opts.runner {
        let path = exe
            .canonicalize()
            .context("DumbRunner 또는 llama-server 실행 파일을 찾을 수 없습니다. --runner와 --runner-config 경로를 확인하거나 실행 중인 로컬 서버의 --endpoint를 지정하세요.")?;
        if opts.llama_cpp {
            config.runner.llama_server = path;
        } else {
            config.runner.exe = path;
        }
        config.runner.endpoint = None;
    }
    if let Some(path) = opts.runner_config {
        let path = path
            .canonicalize()
            .context("--runner-config 경로를 확인하세요.")?;
        if opts.llama_cpp {
            config.runner.llama_gguf = path;
        } else {
            config.runner.config = path;
        }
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
        Command::Resume { session } | Command::Summary { session, .. } => Some(session.clone()),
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
    let mut rt = Runtime::open(config)?;
    if matches!(&opts.action, Command::Chat | Command::Resume { .. })
        && std::io::stdin().is_terminal()
        && opts.edit
        && (!rt.config.desktop_actions.allowed_apps.is_empty()
            || !rt.config.desktop_actions.allowed_hosts.is_empty())
        && let Err(err) = rt.enable_desktop()
    {
        eprintln!("PC 조작 비활성 · {}", untrusted(&err.to_string()));
    }
    let mut client = Client {
        startup: rt.config.runner.clone(),
        pending_profile: None,
        rt,
        json: opts.json,
        stream: opts.stream,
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
    let mut opts = Options::parse();
    if opts.chat_only
        && let Command::Exec { prompt, .. } = &mut opts.action
        && prompt == "-"
        && !io::stdin().is_terminal()
    {
        match std::io::read_to_string(io::stdin()) {
            Ok(input) => *prompt = input,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let config_error = !matches!(&opts.action, Command::Data(_))
        && (Config::load().is_err() || opts.workspace.as_ref().is_some_and(|p| !p.is_dir()));
    match run(opts).await {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("{}", untrusted(&format!("{err:#}")));
            ExitCode::from(if config_error { 2 } else { 1 })
        }
    }
}

fn print_presentation(text: &str, p: Option<agent_core::Presentation>) {
    if let Some(p) = p {
        let extra = p.text_fallback(text);
        if !extra.is_empty() {
            println!("{}", untrusted(&extra));
        }
    }
}

//! Compare three negotiated transports on the same local text model.
//! Never create an Agent or ToolExecutor. Model choices are data only.
use agent_core::{ModelProvider, ModelReply, ModelRequest, Risk, ToolSpec};
use anyhow::{Result, ensure};
use dumbagent_runner::{Features, Runner, RunnerConfig};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    kind: String,
    name: String,
    args: Value,
}

fn grade(tools: &[ToolSpec], reply: &ModelReply, target: &str, args: &Value) -> &'static str {
    if reply.finish_reason != "stop" {
        return "incomplete";
    }
    let Ok(choice) = serde_json::from_str::<Choice>(&reply.text) else {
        return "no_valid_choice";
    };
    let Some(tool) = tools.iter().find(|t| t.name == choice.name) else {
        return "unknown_tool";
    };
    if choice.kind != "tool" || tool.validate_args(&choice.args).is_err() {
        return "no_valid_choice";
    }
    if choice.name != target {
        "wrong_tool"
    } else if choice.args != *args {
        "wrong_args"
    } else {
        "exact"
    }
}

fn options() -> Vec<ToolSpec> {
    [
        ("list_files", "List project files. No arguments."),
        ("read_file", "Read one file. Required string: path."),
        (
            "search_text",
            "Search all file contents. Required string: query.",
        ),
    ]
    .into_iter()
    .map(|(name, description)| ToolSpec {
        name: name.into(),
        description: description.into(),
        risk: Risk::Read,
    })
    .collect()
}

async fn measure(owner: &Runner) -> Result<()> {
    let info = owner.info();
    let mut clients = Vec::new();
    let modes = ["json_object", "structured", "native"];
    for mode in modes {
        let features = Features {
            structured_output: mode == "structured",
            native_tools: mode == "native",
            ..Default::default()
        };
        let client = Runner::connect(RunnerConfig {
            model: Some(info.id.clone()),
            endpoint: Some(owner.endpoint().into()),
            features: features.clone(),
            ..Default::default()
        })
        .await?;
        ensure!(
            *client.features() == features,
            "required transport unavailable: {mode}"
        );
        clients.push(client);
    }
    let cases = [
        (
            "목록에 있는 프로젝트 파일 이름들을 보여 줘.",
            "list_files",
            json!({}),
        ),
        (
            "src/price.rs 파일을 읽어 줘.",
            "read_file",
            json!({"path":"src/price.rs"}),
        ),
        (
            "전체 프로젝트에서 RetryDelay 문자열을 찾아 줘.",
            "search_text",
            json!({"query":"RetryDelay"}),
        ),
        ("List the files in this project.", "list_files", json!({})),
        (
            "Read the file notes/index.md.",
            "read_file",
            json!({"path":"notes/index.md"}),
        ),
        (
            "Find all occurrences of RATE_LIMIT in project files.",
            "search_text",
            json!({"query":"RATE_LIMIT"}),
        ),
    ];
    let tools = options();
    let mut scores = [0usize; 3];
    let system = r#"Choose one tool. Reply with a single JSON object {"kind":"tool","name":"...","args":{}}. list_files takes {}. read_file needs a path string. search_text needs a query string. Keep the requested spelling exactly."#;
    println!(
        "{}",
        json!({"model":info.id,"backend":info.backend,"context":info.context,
        "modes":modes,"cases":cases.len(),"executes_tools":false})
    );
    for (i, (task, target, args)) in cases.iter().enumerate() {
        let tool = tools.iter().find(|t| t.name == *target).unwrap();
        tool.validate_args(args)?;
        // Rotate the order so each mode runs first twice.
        for slot in 0..clients.len() {
            let index = (slot + i) % clients.len();
            let request = ModelRequest {
                user: (*task).into(),
                system: system.into(),
                tools: tools.clone(),
                json: true,
                max_tokens: 96,
                ..Default::default()
            };
            let started = Instant::now();
            let cancel = CancellationToken::new();
            let answer = tokio::time::timeout(
                Duration::from_secs(360),
                clients[index].generate(request, cancel.clone()),
            )
            .await;
            let mut row = json!({"case":i+1,"mode":modes[index],"wall_ms":started.elapsed().as_millis() as u64});
            match answer {
                Err(_) => {
                    cancel.cancel();
                    row["outcome"] = json!("timeout");
                    println!("{row}");
                    anyhow::bail!("tool selection timed out");
                }
                Ok(Err(e)) => {
                    // Never replay a failed request or print model-controlled output.
                    if !format!("{e:#}").contains("invalid_json_output") {
                        row["outcome"] = json!("server_error");
                        println!("{row}");
                        anyhow::bail!("tool selection request failed");
                    }
                    row["outcome"] = json!("invalid_json_output");
                }
                Ok(Ok(reply)) => {
                    let result = grade(&tools, &reply, target, args);
                    scores[index] += usize::from(result == "exact");
                    row["outcome"] = json!(result);
                    row["prompt_tokens"] = json!(reply.prompt_tokens);
                    row["completion_tokens"] = json!(reply.completion_tokens);
                    row["stats"] = json!(reply.stats);
                }
            }
            println!("{row}");
        }
    }
    println!(
        "{}",
        json!({"exact":scores,"modes":modes,"attempts_per_mode":cases.len()})
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    ensure!(
        args.len() == 2,
        "supply DumbRunner executable and text config"
    );
    let owner = Runner::connect(RunnerConfig {
        exe: args[0].clone().into(),
        config: args[1].clone().into(),
        ..Default::default()
    })
    .await?;
    let result = measure(&owner).await;
    owner.shutdown().await;
    result
}

#[test]
fn scoring_requires_a_complete_action_and_exact_validated_arguments() {
    let tools = options();
    for (value, reason, expected) in [
        (
            json!({"kind":"tool","name":"read_file","args":{"path":"ok"}}),
            "stop",
            "exact",
        ),
        (
            json!({"kind":"tool","name":"read_file","args":{"path":"ok"}}),
            "length",
            "incomplete",
        ),
        (
            json!({"kind":"tool","name":"read_file","args":{"path":"ok","extra":1}}),
            "stop",
            "no_valid_choice",
        ),
        (
            json!({"kind":"tool","name":"read_file","args":{"path":"bad"}}),
            "stop",
            "wrong_args",
        ),
        (
            json!({"kind":"tool","name":"list_files","args":{}}),
            "stop",
            "wrong_tool",
        ),
        (
            json!({"kind":"tool","name":"run_process","args":{}}),
            "stop",
            "unknown_tool",
        ),
        (
            json!({"kind":"final","name":"read_file","args":{"path":"ok"}}),
            "stop",
            "no_valid_choice",
        ),
    ] {
        let reply = ModelReply {
            text: value.to_string(),
            finish_reason: reason.into(),
            ..Default::default()
        };
        assert_eq!(
            grade(&tools, &reply, "read_file", &json!({"path":"ok"})),
            expected
        );
    }
}

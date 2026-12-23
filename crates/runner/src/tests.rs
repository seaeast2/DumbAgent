use super::*;
mod compatibility;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

#[test]
fn endpoints_are_loopback_only() {
    assert_eq!(
        protocol::loopback("http://localhost:1234/").unwrap(),
        "http://127.0.0.1:1234"
    );
    assert_eq!(
        protocol::loopback("http://[::1]:9000").unwrap(),
        "http://[::1]:9000"
    );
    for invalid in [
        "https://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:1/path",
        "http://127.0.0.1?query",
        "http://localhost@invalid.example/",
        "http://user:secret@localhost",
        "http://0.0.0.0",
        "http://[::]",
        "http://localhost.invalid",
        "http://192.168.0.1",
    ] {
        assert!(protocol::loopback(invalid).is_err(), "{invalid}");
    }
}

fn registry() -> Value {
    json!({"data":[
        {"id":"radio","role":"radio","ready":true,"resident":true,"backend":"auto","context":8192},
        {"id":"local","role":"text","ready":true,"resident":false,"backend":"cpu","context":4096},
        {"id":"speech-ko","role":"speech","ready":true,"resident":false,"backend":"cpu","context":8192}
    ]})
}

#[tokio::test]
async fn mixed_registry_preserves_chat_without_deserializing_generators_as_chat() {
    let mock = Mock::new().await;
    let mut mixed = registry();
    mixed["data"].as_array_mut().unwrap().extend([
        json!({"id":"paint","role":"image","backend":"cpu","ready":true}),
        json!({"id":"unknown","role":"future"}),
    ]);
    let (runner, _) = tokio::join!(Runner::connect(mock.config()), async {
        mock.reply("GET /health", 200, json!({"ready":true,"status":"ok"}))
            .await;
        mock.reply("GET /v1/models", 200, mixed).await;
    });
    assert_eq!(runner.unwrap().info().id, "local");
}

#[test]
fn model_selection_checks_role_and_availability() {
    let mut models: Vec<RunnerModel> = serde_json::from_value(registry()["data"].clone()).unwrap();
    assert_eq!(protocol::choose(&models, None).unwrap().id, "local");
    assert_eq!(
        protocol::choose(&models, Some("radio")).unwrap().id,
        "radio"
    );
    assert!(protocol::choose(&models, Some("speech-ko")).is_err());
    models[1].ready = false;
    assert!(protocol::choose(&models, None).is_err());
    assert!(protocol::choose(&models[..1], None).is_err());
}

struct Mock(TcpListener);

impl Mock {
    async fn new() -> Self {
        Self(TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    fn config(&self) -> RunnerConfig {
        RunnerConfig {
            endpoint: Some(format!("http://{}", self.0.local_addr().unwrap())),
            ..Default::default()
        }
    }

    async fn accept(&self, method_path: &str) -> (tokio::net::TcpStream, Vec<u8>) {
        let (stream, _) = timeout(Duration::from_secs(5), self.0.accept())
            .await
            .unwrap()
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert_eq!(line, format!("{method_path} HTTP/1.1\r\n"));
        let mut size = 0;
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            let header = line.to_ascii_lowercase();
            assert!(!header.starts_with("transfer-encoding:"));
            if let Some(n) = header.strip_prefix("content-length:") {
                size = n.trim().parse::<usize>().unwrap();
            }
        }
        let mut bytes = vec![0; size];
        reader.read_exact(&mut bytes).await.unwrap();
        (reader.into_inner(), bytes)
    }

    async fn reply(&self, method_path: &str, status: u16, data: Value) -> Vec<u8> {
        let (mut stream, bytes) = self.accept(method_path).await;
        let body = data.to_string();
        let response = format!(
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).await.unwrap();
        bytes
    }

    async fn connect(&self) -> Runner {
        let (runner, _) = tokio::join!(Runner::connect(self.config()), async {
            self.reply("GET /health", 200, json!({"ready":true,"status":"ok"}))
                .await;
            self.reply("GET /v1/models", 200, registry()).await;
        });
        runner.unwrap()
    }
}

const CHAT: &str = "POST /v1/chat/completions";
fn request() -> ModelRequest {
    ModelRequest {
        system: "JSON".into(),
        user: "한글 질문".into(),
        json: true,
        max_tokens: 256,
        ..Default::default()
    }
}

fn completion(text: &str, reason: &str) -> Value {
    json!({"model":"local","choices":[{"finish_reason":reason,"message":{"role":"assistant","content":text}}],
        "usage":{"prompt_tokens":12,"completion_tokens":3}})
}

#[tokio::test]
async fn chat_contract_and_retry() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    let (reply, bytes) = tokio::join!(
        runner.generate(request(), CancellationToken::new()),
        async {
            mock.reply(CHAT, 429, json!({"error":{"code":"queue_full"}}))
                .await;
            mock.reply(CHAT, 200, completion(r#"{"ok":true}"#, "stop"))
                .await
        }
    );
    let reply = reply.unwrap();
    assert_eq!((reply.prompt_tokens, reply.completion_tokens), (12, 3));
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({
            "messages":[{"role":"system","content":"JSON"},{"role":"user","content":"한글 질문"}],
            "temperature":0, "model":"local", "max_tokens":256, "response_format":{"type":"json_object"}
        })
    );
    runner.shutdown().await;
    assert!(
        runner
            .generate(request(), CancellationToken::new())
            .await
            .is_err()
    );
    // An attached server remains reachable after this client disconnects.
    mock.connect().await.shutdown().await;
}

#[tokio::test]
async fn truncated_and_invalid_responses_do_not_look_complete() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    let (reply, _) = tokio::join!(
        runner.generate(request(), CancellationToken::new()),
        mock.reply(CHAT, 200, completion("{", "length"))
    );
    assert_eq!(reply.unwrap().finish_reason, "length");
    for (code, data, expected) in [
        (
            400,
            json!({"error":{"code":"context_length_exceeded"}}),
            "context_length_exceeded",
        ),
        (
            422,
            json!({"error":{"code":"invalid_json_output"}}),
            "invalid_json_output",
        ),
        (200, completion("[]", "stop"), "invalid_json_output"),
    ] {
        let (reply, _) = tokio::join!(
            runner.generate(request(), CancellationToken::new()),
            mock.reply(CHAT, code, data)
        );
        assert!(reply.unwrap_err().to_string().contains(expected));
    }
}

#[tokio::test]
async fn cancellation_drops_http_connection_and_releases_worker() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    let cancel = CancellationToken::new();
    let (reply, _) = tokio::join!(runner.generate(request(), cancel.clone()), async {
        let (mut stream, _) = mock.accept(CHAT).await;
        cancel.cancel();
        let mut buf = [0u8; 1];
        let eof = timeout(Duration::from_secs(3), stream.read(&mut buf))
            .await
            .unwrap();
        assert!(matches!(eof, Ok(0) | Err(_)));
    });
    assert!(reply.is_err());
    let (reply, _) = tokio::join!(
        runner.generate(request(), CancellationToken::new()),
        mock.reply(CHAT, 200, completion("{}", "stop"))
    );
    reply.unwrap();
}

#[tokio::test]
async fn media_uses_sized_parts_and_releases_results() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    let (transcript, bytes) = tokio::join!(
        runner.media_bytes("transcribe", vec![1, 2], "", CancellationToken::new()),
        mock.reply(
            "POST /v1/audio/transcriptions",
            200,
            json!({"text":"안녕","segments":[]})
        )
    );
    assert!(transcript.unwrap().contains("안녕"));
    let body = String::from_utf8_lossy(&bytes);
    assert!(body.contains("speech-ko") && body.contains("verbose_json"));
    let id = "0123456789abcdef0123456789abcdef";
    for cancel_early in [false, true] {
        let token = CancellationToken::new();
        let (analysis, _) = tokio::join!(
            runner.media_bytes("analyze", vec![1, 2], "언제?", token.clone()),
            async {
                let bytes = mock
                    .reply("POST /dr/v1/analyses", 202, json!({"id":id}))
                    .await;
                assert!(String::from_utf8_lossy(&bytes).contains("언제?"));
                let poll = format!("GET /dr/v1/analyses/{id}");
                if cancel_early {
                    mock.reply(&poll, 200, json!({"status":"running"})).await;
                    token.cancel();
                } else {
                    mock.reply(
                        &poll,
                        200,
                        json!({"status":"succeeded","result":{"answer":"오후"}}),
                    )
                    .await;
                }
                mock.reply(&format!("DELETE /dr/v1/analyses/{id}"), 200, json!({}))
                    .await;
            }
        );
        if cancel_early {
            assert!(analysis.is_err());
        } else {
            assert!(analysis.unwrap().contains("오후"));
        }
    }
}

#[tokio::test]
#[ignore = "Uses the installed DumbRunner binary and local model weights"]
async fn real_runner_start_attach_diagnose_and_shutdown() {
    let mut config = RunnerConfig::default();
    if let Some(exe) = std::env::var_os("DUMBAGENT_TEST_RUNNER") {
        config.exe = exe.into();
    }
    if let Some(path) = std::env::var_os("DUMBAGENT_TEST_CONFIG") {
        config.config = path.into();
    }
    let owner = Runner::connect(config).await.unwrap();
    let other = Runner::connect(RunnerConfig {
        endpoint: Some(owner.endpoint().to_owned()),
        ..Default::default()
    })
    .await
    .unwrap();
    other.shutdown().await;
    let url = format!("{}/health", owner.endpoint());
    let client = owner.client.clone();
    println!("{}", owner.diagnose().await.unwrap());
    if owner.models().iter().any(|m| m.role == "speech" && m.ready) {
        // A second of 16 kHz, mono PCM silence. No user recordings required.
        let mut wav = b"RIFF".to_vec();
        wav.extend(32_036u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(16_000u32.to_le_bytes());
        wav.extend(32_000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(32_000u32.to_le_bytes());
        wav.resize(32_044, 0);
        let transcript = owner
            .media_bytes("transcribe", wav.clone(), "", CancellationToken::new())
            .await
            .unwrap();
        let value: Value = serde_json::from_str(&transcript).unwrap();
        assert_eq!(value["segments"], json!([]));
        let analysis = owner
            .media_bytes("analyze", wav, "", CancellationToken::new())
            .await
            .unwrap();
        let value: Value = serde_json::from_str(&analysis).unwrap();
        assert_eq!(value["speech"], json!([]));
        println!("DumbRunner 무음 전사 및 비동기 분석 성공");
    }
    owner.shutdown().await;
    assert!(client.get(url).send().await.is_err());
}

#[test]
fn explicit_runner_paths_and_attach_mode_override_package_defaults() {
    let cfg: RunnerConfig = serde_json::from_value(json!({
        "exe": "/custom/server",
        "config": "/custom/settings.json",
        "endpoint": "http://127.0.0.1:1234",
        "profiles": {"chat": {"exe": "/other/server"}}
    }))
    .unwrap();
    let selected = cfg.for_task("chat");
    assert_eq!(selected.exe, PathBuf::from("/custom/server"));
    assert_eq!(selected.config, PathBuf::from("/custom/settings.json"));
    assert_eq!(selected.endpoint.as_deref(), Some("http://127.0.0.1:1234"));
}

#[tokio::test]
async fn thinking_is_negotiated_and_bounded_before_each_request() {
    let mock = Mock::new().await;
    let mut runner = mock.connect().await;
    for (configured, remaining, expected) in [
        (256, None, Some(256)),
        (256, Some(7), Some(7)),
        (0, None, None),
    ] {
        runner
            .models
            .iter_mut()
            .find(|m| m.id == "local")
            .unwrap()
            .thinking_tokens = configured;
        let mut req = request();
        req.thinking_limit = remaining;
        let mut answer = completion(r#"{"ok":true}"#, "stop");
        answer["dr_metrics"] =
            json!({"thinking_tokens":expected.unwrap_or(0),"reasoning_content":"private"});
        let (reply, bytes) = tokio::join!(
            runner.generate(req, CancellationToken::new()),
            mock.reply(CHAT, 200, answer)
        );
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["dr_thinking_tokens"].as_u64(), expected);
        assert_eq!(
            reply.unwrap().stats.unwrap(),
            json!({"thinking_tokens":expected.unwrap_or(0)})
        );
    }
}

#[tokio::test]
async fn decision_grammar_requires_an_advertised_text_model() {
    use agent_core::DecisionFormat::{Knowledge, Replan};
    let mock = Mock::new().await;
    let mut runner = mock.connect().await;
    for (supported, kind, expected) in [
        (false, Knowledge, "json_object"),
        (true, Knowledge, "knowledge_v1"),
        (true, Replan, "replan_v1"),
    ] {
        runner
            .models
            .iter_mut()
            .find(|m| m.id == "local")
            .unwrap()
            .decision_v1 = supported;
        let mut req = request();
        req.decision = Some(kind);
        let (reply, bytes) = tokio::join!(
            runner.generate(req, CancellationToken::new()),
            mock.reply(CHAT, 200, completion(r#"{"knowledge":false}"#, "stop"))
        );
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["response_format"]["type"], expected);
        assert_eq!(reply.unwrap().stats.unwrap()["decision_format"], expected);
    }
}

#[tokio::test]
async fn llama_server_uses_slot_context_and_only_standard_json() {
    for metadata in [true, false] {
        let mock = Mock::new().await;
        let mut cfg = mock.config();
        cfg.llama_cpp = true;
        cfg.features = Features {
            native_tools: true,
            structured_output: true,
            stream_text: true,
            prefix_cache: true,
        };
        let (runner, _) = tokio::join!(Runner::connect(cfg), async {
            mock.reply("GET /health", 200, json!({"status":"ok"})).await;
            let mut entry =
                json!({"id":"local","owned_by":"llamacpp","meta":{"n_ctx_train":131072}});
            if metadata {
                entry["meta"]["n_ctx"] = json!(8192);
            }
            mock.reply("GET /v1/models", 200, json!({"data":[entry]}))
                .await;
            if !metadata {
                mock.reply(
                    "GET /props",
                    200,
                    json!({"default_generation_settings":{"n_ctx":8192}}),
                )
                .await;
            }
        });
        let runner = runner.unwrap();
        assert_eq!(runner.info().context, 8192);
        assert_eq!(runner.info().backend, "llama.cpp");
        assert_eq!(runner.features(), &Features::default());
        let mut answer = completion(r#"{"ok":true}"#, "stop");
        answer["timings"] = json!({"predicted_per_second":50.0,"predicted_ms":60.0});
        answer["choices"][0]["message"]["reasoning_content"] = json!("private");
        let (reply, body) = tokio::join!(
            runner.generate(request(), CancellationToken::new()),
            mock.reply(CHAT, 200, answer)
        );
        let reply = reply.unwrap();
        assert_eq!(reply.text, r#"{"ok":true}"#);
        assert_eq!(reply.stats.unwrap()["decode_tps"], 50.0);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["response_format"], json!({"type":"json_object"}));
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
        assert!(
            !body
                .as_object()
                .unwrap()
                .keys()
                .any(|k| k.starts_with("dr_"))
        );
        let mut req = request();
        req.thinking_limit = Some(2048);
        let mut answer = completion(r#"{"kind":"final","text":"ok"}"#, "stop");
        answer["choices"][0]["message"]["reasoning_content"] = json!("private");
        let (reply, bytes) = tokio::join!(
            runner.generate(req, CancellationToken::new()),
            mock.reply(CHAT, 200, answer)
        );
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], true);
        assert_eq!(body["reasoning_format"], "deepseek");
        assert_eq!(body["reasoning_budget_tokens"], 1024);
        assert_eq!(body["max_tokens"], 1280);
        let reply = reply.unwrap();
        assert!(!format!("{reply:?}").contains("private"));
        assert_eq!(reply.stats.unwrap()["thinking_used"], true);
        for (kind, name, sample) in [
            (
                agent_core::DecisionFormat::Knowledge,
                "knowledge_v1",
                r#"{"knowledge":false}"#,
            ),
            (
                agent_core::DecisionFormat::Replan,
                "replan_v1",
                r#"{"stop":true}"#,
            ),
        ] {
            let mut req = request();
            req.decision = Some(kind);
            let (reply, bytes) = tokio::join!(
                runner.generate(req, CancellationToken::new()),
                mock.reply(CHAT, 200, completion(sample, "stop"))
            );
            assert_eq!(
                reply.unwrap().stats.unwrap()["decision_format"],
                "json_schema"
            );
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            let format = &body["response_format"];
            assert_eq!(format["type"], "json_schema");
            assert_eq!(format["json_schema"]["name"], name);
            let branches = format["json_schema"]["schema"]["anyOf"].as_array().unwrap();
            assert_eq!(branches.len(), 2);
            for branch in branches {
                assert_eq!(branch["additionalProperties"], false);
                let fields: Vec<_> = branch["properties"].as_object().unwrap().keys().collect();
                assert_eq!(branch["required"], json!(fields));
            }
            if kind == agent_core::DecisionFormat::Knowledge {
                assert_eq!(
                    branches[0]["properties"],
                    json!({"knowledge":{"const":false}})
                );
                assert_eq!(branches[1]["properties"]["knowledge"]["const"], true);
                assert_eq!(
                    branches[1]["required"],
                    json!(["knowledge", "answer", "query", "stable", "proposal"])
                );
            } else {
                assert_eq!(branches[0]["required"], json!(["query"]));
                assert_eq!(branches[1]["properties"], json!({"stop":{"const":true}}));
            }
        }
        runner.shutdown().await;
    }
}

#[tokio::test]
async fn llama_server_rejects_incorrect_server_and_model() {
    for (owner, id) in [("other", "local"), ("llamacpp", "different")] {
        let mock = Mock::new().await;
        let mut cfg = mock.config();
        cfg.llama_cpp = true;
        cfg.model = Some("local".into());
        let (runner, _) = tokio::join!(Runner::connect(cfg), async {
            mock.reply("GET /health", 200, json!({"status":"ok"})).await;
            mock.reply(
                "GET /v1/models",
                200,
                json!({"data":[{"id":id,"owned_by":owner,"meta":{"n_ctx":4096}}]}),
            )
            .await;
        });
        assert!(runner.is_err());
    }
}

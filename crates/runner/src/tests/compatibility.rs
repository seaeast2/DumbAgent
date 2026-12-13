use super::*;
mod native_sse;

#[test]
fn reject_invalid_registry_and_ambiguous_model() {
    let mut bad = registry()["data"][1].clone();
    for (field, value) in [
        ("id", json!(" ")),
        ("ready", json!(1)),
        ("backend", json!(null)),
        ("resident", json!(null)),
        ("context", json!(0)),
        ("context", json!(262145)),
    ] {
        let mut item = bad.clone();
        item[field] = value;
        assert!(protocol::parse_registry(&json!([item])).is_err(), "{field}");
    }
    let image = json!({"id":"local","role":"image"});
    assert!(protocol::parse_registry(&json!([bad, image])).is_err());
    let models = protocol::parse_registry(&json!([image])).unwrap();
    assert!(protocol::choose(&models, None).is_err());
    bad["ready"] = json!(false);
    let models = protocol::parse_registry(&json!([bad, registry()["data"][0]])).unwrap();
    assert!(protocol::choose(&models, Some("missing")).is_err());
    assert!(protocol::choose(&models, Some("local")).is_err());
    assert_eq!(
        protocol::choose(&models, Some("radio")).unwrap().id,
        "radio"
    );
}

#[test]
fn profile_selection_does_not_override_explicit_connection() {
    let mut config = RunnerConfig::default();
    config.profiles.insert(
        "edit".into(),
        RunnerProfile {
            model: Some("large".into()),
            config: Some("large.json".into()),
            ..Default::default()
        },
    );
    assert_eq!(config.for_task("edit").model.as_deref(), Some("large"));
    assert_eq!(config.for_task("edit").config, PathBuf::from("large.json"));
    assert!(config.for_task("chat").model.is_none());
    config.endpoint = Some("http://127.0.0.1:12345".into());
    assert!(config.for_task("edit").model.is_none());
    config.endpoint = None;
    config.model = Some("explicit".into());
    assert_eq!(config.for_task("edit").model.as_deref(), Some("explicit"));
}

#[tokio::test]
async fn optional_stats_never_replace_client_queue_or_break_response() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    assert!(runner.speech() && !runner.vision());
    for (raw, expected) in [
        (json!(null), None),
        (json!("invalid"), None),
        (
            json!({"queue_ms":999999,"ttft_ms":7.5,"text_load_ms":-3,"gpu_layers":"unknown","decode_tps":null,"text":"private"}),
            Some(json!({"queue_ms":999999,"ttft_ms":7.5})),
        ),
    ] {
        let mut data = completion("{}", "stop");
        data["dr_metrics"] = raw;
        let (reply, _) = tokio::join!(
            runner.generate(request(), CancellationToken::new()),
            mock.reply(CHAT, 200, data)
        );
        let reply = reply.unwrap();
        assert_eq!(reply.stats, expected);
        assert_eq!(reply.text, "{}");
        assert!(reply.queue_ms < 999999);
    }
}

#[tokio::test]
async fn fast_and_slow_diagnostics_do_not_confuse_readiness_with_inference() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    let fast = runner
        .diagnose_with(None, CancellationToken::new())
        .await
        .unwrap();
    assert!(fast.contains("추론 미실행") && !fast.contains("추론 성공"));
    assert!(
        runner
            .diagnose_with(Some(1801), CancellationToken::new())
            .await
            .is_err()
    );
    let (slow, _) = tokio::join!(
        runner.diagnose_with(Some(10), CancellationToken::new()),
        async {
            for _ in 0..2 {
                mock.reply(CHAT, 200, completion("{}", "stop")).await;
            }
        }
    );
    let slow = slow.unwrap();
    assert!(
        slow.contains("첫 요청 JSON") && slow.contains("재요청 JSON") && slow.contains("미측정")
    );
    let cancel = CancellationToken::new();
    let (stopped, _) = tokio::join!(runner.diagnose_with(Some(1800), cancel.clone()), async {
        let (_io, _) = mock.accept(CHAT).await;
        cancel.cancel();
    });
    assert!(stopped.unwrap_err().to_string().contains("취소"));
}

fn features() -> Features {
    Features {
        stream_text: true,
        native_tools: true,
        structured_output: true,
        prefix_cache: true,
    }
}

fn caps() -> Value {
    json!({"version":1,"models":[{
        "id":"local","max_context":4096,"stream_text":true,"stream_format":"dr_ndjson_v1",
        "multi_message":true,"native_tools":true,"tool_format":"agent_tool_v1",
        "prefix_cache":true,"cache_scope":"session_v1","structured_output":"agent_action_v1"
    }]})
}

async fn negotiate(mock: &Mock, code: u16, response: Value) -> Result<Runner> {
    let (runner, _) = tokio::join!(
        Runner::connect(RunnerConfig {
            features: features(),
            ..mock.config()
        }),
        async {
            mock.reply("GET /health", 200, json!({"ready":true,"status":"ok"}))
                .await;
            mock.reply("GET /v1/models", 200, registry()).await;
            mock.reply("GET /dr/v1/capabilities", code, response).await;
        }
    );
    runner
}

#[tokio::test]
async fn extensions_require_version_model_matching_context_and_consent() {
    let mock = Mock::new().await;
    for (code, response) in [
        (404, json!({})),
        (200, json!({"version":2})),
        (200, json!({"version":1,"models":[]})),
    ] {
        let runner = negotiate(&mock, code, response).await.unwrap();
        assert_eq!(runner.features(), &Features::default());
        let (reply, bytes) = tokio::join!(
            runner.generate(request(), CancellationToken::new()),
            mock.reply(CHAT, 200, completion("{}", "stop"))
        );
        reply.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["response_format"],
            json!({"type":"json_object"})
        );
    }
    assert!(negotiate(&mock, 403, json!({})).await.is_err());
    let runner = negotiate(&mock, 200, caps()).await.unwrap();
    let mut enabled = features();
    enabled.prefix_cache = false; // only with an owned server
    assert_eq!(runner.features(), &enabled);
    let mut bogus = caps();
    bogus["models"][0]["max_context"] = json!(128);
    assert_eq!(
        features().select(&bogus, &runner.info()),
        Features::default()
    );
    let mut unpaired = caps();
    unpaired["models"][0]["multi_message"] = json!(false);
    assert!(!features().select(&unpaired, &runner.info()).native_tools);
}

#[tokio::test]
async fn native_tools_require_action_format_even_when_sse_is_advertised() {
    let mock = Mock::new().await;
    for format in [None, Some("json_object"), Some("agent_action_v2")] {
        let mut advertised = caps();
        let model = advertised["models"][0].as_object_mut().unwrap();
        model.insert("tool_stream_format".into(), json!("openai_sse_v1"));
        model.remove("structured_output");
        if let Some(value) = format {
            model.insert("structured_output".into(), json!(value));
        }
        let runner = negotiate(&mock, 200, advertised).await.unwrap();
        assert!(!runner.features().native_tools && !runner.features().structured_output);
        let text = r#"{"kind":"tool","name":"read_file","args":{"path":"a"}}"#;
        let (reply, bytes) = tokio::join!(
            runner.generate(action(), CancellationToken::new()),
            mock.reply(CHAT, 200, completion(text, "stop"))
        );
        assert_eq!(reply.unwrap().text, text);
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["response_format"], json!({"type":"json_object"}));
        for key in ["tools", "stream", "stream_options", "parallel_tool_calls"] {
            assert!(body.get(key).is_none(), "{key}");
        }
    }
}

#[tokio::test]
async fn plain_stream_requires_ordered_utf8_and_complete_terminal() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, caps()).await.unwrap();
    let first = json!({"id":"same","seq":0,"model":"local","delta":"한"});
    let end = json!({"id":"same","seq":1,"model":"local","finish_reason":"stop","usage":{"prompt_tokens":2,"completion_tokens":1}});
    for (frames, ok) in [
        (vec![first.clone(), end.clone()], true),
        (vec![first.clone(), first.clone()], false),
        (vec![first.clone()], false),
        (vec![end.clone(), first.clone()], false),
        (vec![first.clone(), end.clone(), end.clone()], false),
        (
            vec![
                first.clone(),
                json!({"id":"wrong","seq":1,"model":"local","delta":"글"}),
                end,
            ],
            false,
        ),
    ] {
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let req = ModelRequest {
            json: false,
            delta: Some(tx),
            ..request()
        };
        let (reply, _) = tokio::join!(runner.generate(req, CancellationToken::new()), async {
            let (mut io, _) = mock.accept("POST /dr/v1/chat/stream").await;
            let body = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            io.write_all(header.as_bytes()).await.unwrap();
            for byte in body.bytes() {
                if io.write_all(&[byte]).await.is_err() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        });
        assert_eq!(reply.is_ok(), ok, "{reply:?}");
        if ok {
            assert_eq!(reply.unwrap().text, "한");
            assert_eq!(rx.recv().await.as_deref(), Some("한"));
        }
    }
}

#[tokio::test]
async fn native_content_permits_only_complete_questions_and_final_answers() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, caps()).await.unwrap();
    let native_only = Features {
        native_tools: true,
        ..Default::default()
    };
    assert_eq!(native_only.select(&caps(), &runner.info()), native_only);
    for (text, reason, ok) in [
        (r#"{"kind":"ask","text":"어느 파일인가요?"}"#, "stop", true),
        (r#"{"kind":"final","text":"확인했습니다."}"#, "stop", true),
        (
            r#"{"kind":"tool","name":"read_file","args":{"path":"a"}}"#,
            "stop",
            false,
        ),
        (r#"{"kind":"tool","text":"call"}"#, "stop", false),
        (r#"{"kind":"final","text":" "}"#, "stop", false),
        (
            r#"{"kind":"ask","text":"?","invalid_json_output":true}"#,
            "stop",
            false,
        ),
        (
            r#"{"kind":"tool","kind":"final","text":"x"}"#,
            "stop",
            false,
        ),
        (r#"{"kind":"final","text":"x"}"#, "length", false),
    ] {
        let (reply, _) = tokio::join!(
            runner.generate(action(), CancellationToken::new()),
            mock.reply(CHAT, 200, completion(text, reason))
        );
        if ok {
            assert_eq!(reply.unwrap().text, text);
        } else {
            let err = reply.unwrap_err();
            assert!(!format!("{err:#}").contains("invalid_json_output"));
        }
    }
}

fn action() -> ModelRequest {
    ModelRequest {
        tools: vec![agent_core::ToolSpec {
            name: "read_file".into(),
            description: "read path".into(),
            risk: agent_core::Risk::Read,
        }],
        ..request()
    }
}

#[tokio::test]
async fn native_call_is_adapted_once_only_after_complete_validation() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, caps()).await.unwrap();
    let call = json!({"id":"server-id","type":"function","function":{"name":"read","arguments":"{\"path\":\"a\"}"}});
    let tools = vec![agent_core::ToolSpec {
        name: "read".into(),
        description: "read path".into(),
        risk: agent_core::Risk::Read,
    }];
    let mut malformed = call.clone();
    malformed["function"]["arguments"] = json!("{");
    let mut unknown = call.clone();
    unknown["function"]["name"] = json!("other");
    for (calls, reason, ok) in [
        (json!([call]), "tool_calls", true),
        (json!([call, call]), "tool_calls", false),
        (json!([unknown]), "tool_calls", false),
        (json!([malformed]), "tool_calls", false),
        (json!([call]), "length", false),
        (json!([call]), "stop", false),
    ] {
        let mut data = completion("", reason);
        data["choices"][0]["message"]["tool_calls"] = calls;
        let req = ModelRequest {
            tools: tools.clone(),
            ..request()
        };
        let (reply, bytes) = tokio::join!(
            runner.generate(req, CancellationToken::new()),
            mock.reply(CHAT, 200, data)
        );
        let body = serde_json::from_slice::<Value>(&bytes).unwrap();
        assert_eq!(body["response_format"]["names"], json!(["read"]));
        assert!(body.get("stream").is_none());
        assert_eq!(body["tools"][0]["function"]["name"], "read");
        assert_eq!(reply.is_ok(), ok);
        if ok {
            let reply = reply.unwrap();
            assert_eq!(reply.finish_reason, "stop");
            assert_eq!(
                serde_json::from_str::<Value>(&reply.text).unwrap(),
                json!({"kind":"tool","name":"read","args":{"path":"a"}})
            );
        }
    }
}

#[tokio::test]
async fn cancelled_requests_and_history_deletion_retire_the_cache_scope() {
    let mock = Mock::new().await;
    let mut runner = mock.connect().await;
    // Simulate an owned server with the cache capability.
    runner.features.prefix_cache = true;
    let req = ModelRequest {
        session_id: Some("a".into()),
        ..request()
    };
    let token = CancellationToken::new();
    let (reply, bytes) = tokio::join!(runner.generate(req.clone(), token.clone()), async {
        let (_io, body) = mock.accept(CHAT).await;
        token.cancel();
        body
    });
    assert!(reply.is_err());
    let scope = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes).unwrap()["dr_session"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let mut previous = scope(&bytes);
    for _ in 0..2 {
        let (reply, bytes) = tokio::join!(
            runner.generate(req.clone(), CancellationToken::new()),
            mock.reply(CHAT, 200, completion("{}", "stop"))
        );
        reply.unwrap();
        let next = scope(&bytes);
        assert_ne!(previous, next);
        previous = next;
        runner.invalidate_prefix();
    }
}

#[tokio::test]
async fn cache_scope_is_stable_only_for_successful_turns_on_the_same_connection() {
    let mock = Mock::new().await;
    let mut runner = mock.connect().await;
    runner.features.prefix_cache = true;
    async fn step(runner: &Runner, mock: &Mock, session: &str, reply: Value, ok: bool) -> Value {
        let req = ModelRequest {
            session_id: Some(session.into()),
            ..request()
        };
        let (result, bytes) = tokio::join!(
            runner.generate(req, CancellationToken::new()),
            mock.reply(CHAT, 200, reply)
        );
        assert_eq!(result.is_ok(), ok);
        serde_json::from_slice::<Value>(&bytes).unwrap()["dr_session"].clone()
    }
    let success = || completion("{}", "stop");
    let a = step(&runner, &mock, "a", success(), true).await;
    assert!(a.is_string());
    assert_eq!(a, step(&runner, &mock, "a", success(), true).await);
    assert_ne!(a, step(&runner, &mock, "b", success(), true).await);
    assert_eq!(
        a,
        step(&runner, &mock, "a", completion("{", "length"), true).await
    );
    let b = step(&runner, &mock, "a", completion("{", "stop"), false).await;
    let c = step(&runner, &mock, "a", success(), true).await;
    assert_ne!(a, b);
    assert_ne!(b, c);
    // Drop the generation future as a caller timeout would, without
    // explicitly cancelling the token or receiving a terminal event.
    {
        let req = ModelRequest {
            session_id: Some("a".into()),
            ..request()
        };
        tokio::select! {
            _=runner.generate(req,CancellationToken::new()) => panic!("unexpected response"),
            _=mock.accept(CHAT) => (),
        }
    }
    let d = step(&runner, &mock, "a", success(), true).await;
    assert_ne!(c, d);
    for invalid in ["", "not/a/session", &"s".repeat(129)] {
        assert!(
            step(&runner, &mock, invalid, success(), true)
                .await
                .is_null()
        );
    }
    runner.shutdown().await;
    let mut replacement = mock.connect().await;
    replacement.features.prefix_cache = true;
    let next = step(&replacement, &mock, "a", success(), true).await;
    assert_ne!(next, a);
    assert_ne!(next, d);
}

#[tokio::test]
async fn server_errors_are_bounded_and_oom_blocks_waiting_requests() {
    let mock = Mock::new().await;
    let runner = mock.connect().await;
    for (code, message, n) in [
        (429, "queue_full", 3),
        (504, "deadline_exceeded", 1),
        (503, "model_unavailable", 1),
        (503, "out_of_memory", 1),
    ] {
        let (reply, _) = tokio::join!(
            runner.generate(request(), CancellationToken::new()),
            async {
                for _ in 0..n {
                    mock.reply(CHAT, code, json!({"error":{"code":message}}))
                        .await;
                }
            }
        );
        assert!(reply.unwrap_err().to_string().contains(message));
    }
    let result = timeout(
        Duration::from_secs(1),
        runner.generate(request(), CancellationToken::new()),
    )
    .await
    .unwrap();
    assert!(result.unwrap_err().to_string().contains("큐 중지"));
}

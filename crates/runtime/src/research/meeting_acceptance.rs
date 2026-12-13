//! Deterministic transcript-to-minutes tests. The WAV and Y4M fixtures carry
//! timing markers. Speech recognition and frame descriptions are simulated.
use super::*;
use crate::extensions::Tools;
use agent_core::ToolExecutor;
use std::fs;

fn setup() -> Result<(tempfile::TempDir, Tools)> {
    let dir = tempfile::tempdir()?;
    let workspace = dir.path().join("project");
    fs::create_dir(&workspace)?;
    let runtime = crate::Runtime::open(crate::Config {
        workspace,
        data_dir: dir.path().join("state"),
        ..Default::default()
    })?;
    Ok((dir, Tools(runtime)))
}

async fn run(tools: &Tools, name: &str, args: Value) -> Result<String> {
    let prepared = tools
        .prepare(&ToolCall {
            name: name.into(),
            args,
        })
        .await?;
    let result = tools.execute(prepared, Default::default()).await?;
    ensure!(result.success && !result.truncated, "{name} failed");
    Ok(result.output)
}

// Two seconds, mono 8-bit PCM at 8 kHz and 2x2 YUV420 at 8 fps. Each
// supplied frame index marks a 375 ms tone and one bright video frame.
fn markers(starts: &[usize]) -> (Vec<u8>, Vec<u8>) {
    let mut wav = b"RIFF".to_vec();
    wav.extend(16036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0, 64, 31, 0, 0, 64, 31, 0, 0, 1, 0, 8, 0]);
    wav.extend(b"data");
    wav.extend(16000u32.to_le_bytes());
    wav.resize(16044, 128);
    for &frame in starts {
        for i in 0..3000 {
            wav[44 + frame * 1000 + i] = if i % 16 < 8 { 160 } else { 96 };
        }
    }
    let mut y4m = b"YUV4MPEG2 W2 H2 F8:1 Ip A1:1 C420jpeg\n".to_vec();
    for frame in 0..16 {
        y4m.extend(b"FRAME\n");
        y4m.extend([if starts.contains(&frame) { 235 } else { 16 }; 4]);
        y4m.extend([128, 128]);
    }
    (wav, y4m)
}

fn observe(tools: &Tools, tool: &str, path: &str, bytes: &[u8], mut payload: Value) -> Result<()> {
    fs::write(tools.0.config.workspace.join(path), bytes)?;
    payload["input_sha256"] = json!(hash(bytes));
    tools.0.sources.record(
        &ToolCall {
            name: tool.into(),
            args: json!({"path":path}),
        },
        &mut ToolResult::ok(payload.to_string()),
    )
}

struct Case {
    decision: &'static str,
    task: &'static str,
    owner: &'static str,
    due: &'static str,
    absolute: Option<&'static str>,
    confirmed: bool,
    zone: Option<&'static str>,
}

#[tokio::test]
async fn five_matched_meetings_keep_quotes_times_and_unknown_fields() -> Result<()> {
    let (_dir, tools) = setup()?;
    let cases = [
        Case {
            decision: "결정: 시험 일정 승인 | 확정",
            task: "할 일: 준비 | 담당: 검수팀 | 기한: 내일 10:30 | 확정",
            owner: "검수팀",
            due: "내일 10:30",
            absolute: Some("2028-03-01T10:30"),
            confirmed: true,
            zone: Some("Asia/Seoul"),
        },
        Case {
            decision: "결정: 색상 유지 | 확정",
            task: "TODO: 문서 검토 | 기한: 내일 | 확정 | 미확정",
            owner: "미정",
            due: "내일",
            absolute: None,
            confirmed: false,
            zone: None,
        },
        Case {
            decision: "결정: 범위 축소 | 확정",
            task: "할 일: 표본 점검 | 담당: 북팀 | 담당: 남팀 | 기한: 오늘 25:00 | 검토 중",
            owner: "미정",
            due: "오늘 25:00",
            absolute: None,
            confirmed: false,
            zone: Some("UTC"),
        },
        Case {
            decision: "Decision: freeze layout | 확정",
            task: "Action: revise notes | 담당: | 기한: 2028-03-05 | 확정",
            owner: "미정",
            due: "2028-03-05",
            absolute: Some("2028-03-05"),
            confirmed: true,
            zone: None,
        },
        Case {
            decision: "결정: 표준안 채택 | 확정",
            task: "할 일: 부록 작성 | 담당: 기록팀 | 기한: 오늘 | 기한: 모레 | 확정 | 보류",
            owner: "기록팀",
            due: "미정",
            absolute: None,
            confirmed: false,
            zone: Some("+09:00"),
        },
    ];
    for (i, case) in cases.iter().enumerate() {
        let title = format!("안건-{i}");
        let note = format!("회의 안건\n{}\n\n{}", case.decision, case.task);
        run(&tools, "save_note", json!({"title":title, "text":note})).await?;
        let audio = format!("sample-{i}.wav");
        let video = format!("sample-{i}.y4m");
        let (wav, y4m) = markers(&[i + 1, i + 6]);
        let first = (i + 1) * 125;
        let second = first + 625;
        let transcript = crate::audio::transcribe(wav.clone(), &Default::default(), |part| {
            assert_eq!(part, wav);
            std::future::ready(Ok(json!({
                "text":"결정: 요약만으로 채택 금지",
                "segments":[
                    {"start":first as f64 / 1000.,"end":(first+375) as f64 / 1000.,"text":case.decision},
                    {"start_ms":second,"end_ms":second+375,"text":case.task}
                ]
            }).to_string()))
        }).await?;
        observe(&tools, "transcribe", &audio, &wav, transcript)?;
        // Deliberately return frames in reverse order. Their original indices
        // must survive chronological sorting and citation generation.
        observe(
            &tools,
            "analyze",
            &video,
            &y4m,
            json!({
                "answer":"결정: 요약만으로 채택 금지",
                "frames":[{"pts_ms":second,"observation":case.task},{"pts_ms":first,"observation":case.decision}]
            }),
        )?;
        let sources: BTreeMap<String, Value> = serde_json::from_str(&tools.0.sources.index()?)?;
        let mut claims = vec![];
        let mut locations = vec![];
        for (path, channel, digest) in [
            (&title, "note", hash(note.as_bytes())),
            (&audio, "segments", hash(&wav)),
            (&video, "frames", hash(&y4m)),
        ] {
            let mut args = if channel == "note" {
                json!({"note":path})
            } else {
                let (id, _) = sources
                    .iter()
                    .find(|(_, s)| s["location"] == path.as_str())
                    .unwrap();
                json!({"source":id})
            };
            args["origin"] = json!("2028-02-28T17:00:00Z");
            args["timezone"] = json!(case.zone);
            args["expected_sha256"] = json!(digest);
            let minutes: Value =
                serde_json::from_str(&run(&tools, "meeting_minutes", args).await?)?;
            assert_eq!(minutes["path"], path.as_str());
            assert_eq!(minutes["sha256"], digest);
            let rows = minutes["items"].as_array().unwrap();
            assert_eq!(rows.len(), 2, "{path}");
            assert_eq!(rows[0]["kind"], "decision");
            assert_eq!(rows[0]["owner"], "미정");
            assert_eq!(rows[0]["due"], "미정");
            assert_eq!(rows[0]["confirmed"], true);
            assert_eq!(rows[1]["kind"], "task");
            assert_eq!(rows[1]["owner"], case.owner);
            assert_eq!(rows[1]["due"], case.due);
            assert_eq!(rows[1]["due_absolute"], json!(case.absolute));
            assert_eq!(rows[1]["confirmed"], case.confirmed);
            for (j, row) in rows.iter().enumerate() {
                let quote = [case.decision, case.task][j];
                assert_eq!(row["source_id"], minutes["source_id"]);
                assert_eq!(row["quote"], quote);
                let pos = &row["positions"][0];
                let location = if channel == "note" {
                    let line = [2, 4][j];
                    assert_eq!(pos["line"], line);
                    assert!(pos["segment"].is_null());
                    assert!(row["start_ms"].is_null() && row["end_ms"].is_null());
                    format!("{path}:{line}")
                } else {
                    let start = [first, second][j];
                    let (index, end) = if channel == "frames" {
                        (1 - j, start)
                    } else {
                        (j, start + 375)
                    };
                    assert_eq!(
                        pos["segment"],
                        json!({"channel":channel,"index":index,"start_ms":start,"end_ms":end})
                    );
                    assert_eq!(row["start_ms"], start);
                    assert_eq!(row["end_ms"], end);
                    format!("{path} · {channel} #{} · {start}–{end} ms", index + 1)
                };
                assert_eq!(pos["copy_location"], location);
                locations.push(location);
                claims.push(json!({"source":row["source_id"],"quote":quote}));
            }
        }
        let report = run(&tools, "research_report", json!({"claims":claims})).await?;
        assert_eq!(report.matches("SHA-256").count(), 6);
        for location in locations {
            assert!(report.contains(&location), "missing citation {location}");
        }
        assert!(!report.contains("요약만으로"));
    }
    assert_eq!(tools.0.sources.count("note")?, 5);
    assert_eq!(tools.0.sources.count("media")?, 10);
    Ok(())
}

#[tokio::test]
async fn silence_failed_recognition_and_invalid_timestamps_create_no_evidence() -> Result<()> {
    let (_dir, tools) = setup()?;
    let (wav, y4m) = markers(&[]);
    let silent = crate::audio::transcribe(wav.clone(), &Default::default(), |part| {
        assert!(part[44..].iter().all(|sample| *sample == 128));
        std::future::ready(Ok(json!({"text":"","segments":[]}).to_string()))
    })
    .await?;
    for output in [
        silent,
        json!({"error":"decode","segments":[{"start":0,"end":1,"text":"할 일: 발송"}]}),
        json!({"segments":[{"start":-1,"end":1,"text":"결정: 오류"}]}),
        json!({"segments":[{"start":0.5,"start_ms":42,"end":1,"text":"결정: 오류"}]}),
        json!({"segments":[{"start":1,"end":1,"text":"결정: 오류"}]}),
        json!({"segments":[{"start":0,"text":"결정: 오류"}]}),
    ] {
        observe(&tools, "transcribe", "silent.wav", &wav, output)?;
    }
    for output in [
        json!({"speech":[],"frames":[],"answer":"결정: 요약만 존재"}),
        json!({"success":false,"frames":[{"pts_ms":100,"observation":"결정: 무효"}]}),
        json!({"frames":[{"observation":"결정: 시각 누락"}]}),
        json!({"frames":[{"pts_ms":-50,"observation":"결정: 무효"}]}),
    ] {
        observe(&tools, "analyze", "blank.y4m", &y4m, output)?;
    }
    assert_eq!(tools.0.sources.count("media")?, 0);
    assert!(
        run(&tools, "meeting_minutes", json!({"source":"S1"}))
            .await
            .is_err()
    );
    Ok(())
}

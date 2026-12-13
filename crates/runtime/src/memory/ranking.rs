//! Opt-in retrieval quality measurement on the current project's Rust
//! paths and function names. Uses only temporary, synthetic decisions.
use super::*;
use std::{collections::BTreeSet, fs, path::Path, time::Instant};

fn inventory(root: &Path, dir: &Path, names: &mut BTreeSet<(String, String)>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let path = entry.path();
        if ty.is_dir() {
            inventory(root, &path, names)?;
        } else if ty.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            let rel = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            for line in fs::read_to_string(&path)?.lines() {
                let line = line.trim_start();
                if !["pub ", "pub(", "async fn ", "fn "]
                    .iter()
                    .any(|x| line.starts_with(x))
                {
                    continue;
                }
                let Some((_, suffix)) = line.split_once("fn ") else {
                    continue;
                };
                let name = suffix.split(['(', '<']).next().unwrap_or("");
                if name.len() >= 5 && name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric()) {
                    names.insert((rel.clone(), name.to_owned()));
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "Opt-in search ranking measurement over the workspace inventory"]
fn labelled_project_recall() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut unique = BTreeSet::new();
    for folder in ["apps", "crates"] {
        for entry in fs::read_dir(root.join(folder))? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let src = entry.path().join("src");
            if src.is_dir() && !src.is_symlink() {
                inventory(root, &src, &mut unique)?;
            }
        }
    }
    let labels: Vec<_> = unique.into_iter().collect();
    ensure!(labels.len() >= 100, "workspace inventory too small");
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("fixture");
    fs::create_dir(&workspace)?;
    let rt = Runtime::open(crate::Config {
        workspace,
        data_dir: temp.path().join("home"),
        ..Default::default()
    })?;
    let project = scope(&rt);
    // The bulk seed is not a memory API or a source of authorizations. The
    // read under test uses the same prepare/execute pair as normal user calls.
    let started = Instant::now();
    let mut conn = db(&rt)?;
    let tx = conn.transaction()?;
    let distractors = (10000 / labels.len()).max(2);
    {
        let mut add = tx.prepare("INSERT INTO facts VALUES(?1,?2,?3,?4)")?;
        for (id, (path, symbol)) in labels.iter().enumerate() {
            for n in 0..=distractors {
                let key = format!("decision-{id}-{n}");
                let text = if n == 0 {
                    format!("검토한 함수 {symbol}")
                } else {
                    format!("검토한 함수 {symbol}_variant_{n}")
                };
                let body = json!({"key":key,"text":text,"source":"합성 결정","path":path,"sha256":"expired"});
                add.execute(params![&project, &key, body.to_string(), n as i64])?;
                if n == 0 {
                    add.execute(params!["other", &key, body.to_string(), 999])?;
                }
            }
        }
    }
    tx.commit()?;
    let warmup = started.elapsed();
    let total = labels.len() * (distractors + 1);
    let mut groups = Vec::new();
    for kind in ["plain", "editor", "windows"] {
        let mut top = 0;
        let mut recall = 0;
        let mut timing = vec![];
        for i in 0..12 {
            let id = i * (labels.len() - 1) / 11;
            let (path, symbol) = &labels[id];
            let expected = format!("decision-{id}-0");
            let query = match kind {
                "plain" => format!("{path} {symbol}"),
                "editor" => format!("`{path}:31:4` `{symbol}()`"),
                _ => format!("{}:17 {symbol}()", path.replace('/', "\\")),
            };
            let mark = Instant::now();
            let call = ToolCall {
                name: "recall".into(),
                args: json!({"query":query}),
            };
            let result = execute(&rt, prepare(&rt, &call)?, CancellationToken::new())?;
            timing.push(mark.elapsed().as_millis());
            let rows: Vec<Value> = serde_json::from_str(&result.output)?;
            ensure!(
                rows.len() <= 8
                    && rows
                        .iter()
                        .all(|v| v["project"] == project && v["historical"] == true)
            );
            if let Some(rank) = rows.iter().position(|v| v["key"] == expected) {
                recall += 1;
                top += usize::from(rank == 0);
            }
        }
        timing.sort();
        println!(
            "RANK kind={kind} paths_symbols={} facts={total} foreign={} top1={top}/12 top8={recall}/12 median_ms={} max_ms={} seed_ms={}",
            labels.len(),
            labels.len(),
            (timing[5] + timing[6]) / 2,
            timing[11],
            warmup.as_millis()
        );
        groups.push((top, recall));
    }
    ensure!(
        groups
            .iter()
            .all(|&(top, recall)| top == 12 && recall == 12),
        "incomplete exact lookup {groups:?}"
    );
    Ok(())
}

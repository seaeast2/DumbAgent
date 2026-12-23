//! Per-turn sources. Only exact excerpts of observed originals can be
//! labelled as supporting evidence. Documents never create executable calls.
use agent_core::{ToolCall, ToolResult};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Mutex};

#[cfg(test)]
mod meeting_acceptance;

#[derive(Clone, Serialize)]
struct SourceRef {
    id: String,
    kind: String,
    location: String,
    retrieved_at: String,
    sha256: String,
    truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_sha256: Option<String>,
    stale: bool,
    #[serde(skip)]
    segments: Vec<Segment>,
    #[serde(skip)]
    content: String,
    #[serde(skip)]
    complete_local: bool,
}
impl SourceRef {
    fn new(kind: &str, location: String, retrieved_at: String, content: String) -> Self {
        Self {
            id: String::new(),
            kind: kind.into(),
            location,
            retrieved_at,
            sha256: hash(content.as_bytes()),
            truncated: false,
            input_sha256: None,
            stale: false,
            segments: vec![],
            content,
            complete_local: false,
        }
    }
    fn position(&self, index: usize) -> String {
        if let Some(seg) = self.segments.get(index) {
            format!(
                "{} · {} #{} · {}–{} ms",
                self.location,
                seg.channel,
                seg.index + 1,
                seg.start_ms,
                seg.end_ms
            )
        } else {
            format!("{}:{}", self.location, index + 1)
        }
    }
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone, Serialize)]
struct Segment {
    channel: &'static str,
    index: usize,
    start_ms: u64,
    end_ms: u64,
}

pub(crate) fn timing(segment: &Value, name: &str) -> Result<u64> {
    let ms = segment
        .get(format!("{name}_ms"))
        .map(|v| v.as_u64().context("인식 시각 오류"))
        .transpose()?;
    let seconds = segment
        .get(name)
        .map(|v| v.as_f64().context("인식 시간 오류"))
        .transpose()?;
    let Some(seconds) = seconds else {
        return ms.context("구간 시각 누락");
    };
    ensure!(
        seconds.is_finite() && (0.0..u64::MAX as f64 / 1000.).contains(&seconds),
        "인식 시각 범위 오류"
    );
    let value = (seconds * 1000.).round() as u64;
    ensure!(
        ms.is_none_or(|n| n == value),
        "초와 밀리초 표기가 서로 다릅니다"
    );
    Ok(value)
}

/// Only Runner observations have a location in the original. Its generated
/// answer and transcript summary cannot serve as independent evidence.
fn media_lines(object: &Value) -> Result<(String, Vec<Segment>)> {
    ensure!(
        object["error"].is_null() && object["success"] != false,
        "인식 실패"
    );
    let mut lines = vec![];
    for channel in ["segments", "speech", "frames"] {
        let Some(records) = object.get(channel) else {
            continue;
        };
        let entries = records.as_array().context("잘못된 인식 구간")?;
        for (index, entry) in entries.iter().enumerate() {
            let (start_ms, end_ms, key) = if channel == "frames" {
                let ms = entry["pts_ms"].as_u64().context("프레임 시각 누락")?;
                (ms, ms, "observation")
            } else {
                let start = timing(entry, "start")?;
                let end = timing(entry, "end")?;
                ensure!(start < end, "잘못된 인식 구간");
                (start, end, "text")
            };
            if let Some(text) = entry[key].as_str() {
                for line in text.lines().filter(|s| !s.trim().is_empty()) {
                    ensure!(
                        lines.len() < 20_000,
                        "인식 결과를 더 작은 구간으로 나누세요"
                    );
                    lines.push((
                        Segment {
                            channel,
                            index,
                            start_ms,
                            end_ms,
                        },
                        line,
                    ));
                }
            }
        }
    }
    lines.sort_by_key(|(s, _)| s.start_ms);
    let (segments, text): (Vec<_>, Vec<_>) = lines.into_iter().unzip();
    Ok((text.join("\n"), segments))
}

#[derive(Default)]
pub(crate) struct Sources {
    entries: Mutex<BTreeMap<String, SourceRef>>,
    fetch_attempts: Mutex<usize>,
    pub gallery: Mutex<Option<agent_core::Presentation>>,
    pub images: Mutex<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    claims: Vec<Claim>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    source: String,
    quote: String,
    start: Option<usize>,
    #[serde(default)]
    conflict: bool,
}
impl Claim {
    fn section(&self, text: &str) -> Option<usize> {
        let quote = self.quote.trim();
        if let Some(start) = self.start {
            if !text.get(start..)?.starts_with(quote) {
                return None;
            }
            return Some(text[..start].matches("\n\n").count());
        }
        text.split("\n\n").position(|s| s.contains(quote))
    }
}
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(800)
        .collect::<String>()
        .replace(['<', '>', '[', ']', '\x60'], " ")
}

// Associate the source with its own preceding search, even after another
// independent search has been issued in the same turn.
fn search_query_for(sources: &BTreeMap<String, SourceRef>, original: &SourceRef) -> Option<String> {
    let order = |s: &SourceRef| {
        s.id.strip_prefix('S')
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_default()
    };
    let search = sources
        .values()
        .filter(|source| source.kind == "search_preview" && order(source) < order(original))
        .filter(|source| {
            serde_json::from_str::<Vec<Value>>(&source.content).is_ok_and(|hits| {
                hits.is_empty() || hits.iter().any(|v| v["url"] == original.location)
            })
        })
        .max_by_key(|source| order(source))?;
    reqwest::Url::parse(&search.location)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == "q")
        .map(|(_, query)| query.into_owned())
}

// Search terms rank documents. A quote need not repeat the title or query.
// If a query specifies an exact calendar date, require it in the quoted group.
fn quote_matches_search(query: &str, quote: &str) -> bool {
    let q = query.to_ascii_lowercase();
    let words: Vec<_> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let month = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let date = words.windows(3).find(|w| {
        month.contains(&w[0])
            && w[1].parse::<u8>().is_ok_and(|d| (1..=31).contains(&d))
            && w[2].len() == 4
            && w[2].parse::<u16>().is_ok()
    });
    date.is_none_or(|date| {
        let text = quote.to_ascii_lowercase();
        let tokens: Vec<_> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let month_number = month.iter().position(|m| m == &date[0]).unwrap() + 1;
        let korean = format!("{}년{}월{}일", date[2], month_number, date[1]);
        let flat = text.replace(char::is_whitespace, "");
        tokens.windows(3).any(|w| w == date)
            || flat.contains(&korean)
            || (flat.contains(&format!("{}년", date[2]))
                && flat.contains(&format!("{}월{}일", month_number, date[1])))
    })
}

// The local adapter emits complete files in argument order. Only the prefix
// at the start of a physical row belongs to the adapter. Keep the remainder
// verbatim, even if it looks like another file's numbered row.
fn local_batch(args: &Value, result: &ToolResult, at: &str) -> Option<Vec<SourceRef>> {
    let paths = args["paths"].as_array()?;
    if !(2..=4).contains(&paths.len())
        || result.truncated
        || result.output.len() > 16 * 1024
        || !result.output.ends_with('\n')
        || agent_core::sensitive(&result.output)
    {
        return None;
    }
    let mut unique = std::collections::BTreeSet::new();
    let mut rows = result.output.split_inclusive('\n').peekable();
    let mut batch = Vec::new();
    for path in paths {
        let path = path.as_str()?;
        if path.is_empty()
            || path.contains(':')
            || path.chars().any(char::is_control)
            || agent_core::sensitive(path)
            || !unique.insert(path.replace('\\', "/").to_lowercase())
        {
            return None;
        }
        let prefix = format!("{path}:");
        let mut content = String::new();
        let mut number = 1;
        while let Some(row) = rows.next_if(|row| row.starts_with(&prefix)) {
            let text = row.strip_prefix(&format!("{prefix}{number}: "))?;
            content.push_str(text);
            number += 1;
        }
        if content.trim().is_empty() || agent_core::sensitive(&content) {
            return None;
        }
        let mut source = SourceRef::new("local", path.into(), at.into(), content);
        source.complete_local = true;
        batch.push(source);
    }
    rows.next().is_none().then_some(batch)
}

impl Sources {
    // A fresh Sources belongs to one turn. Previewing a page costs nothing.
    // Once approved, a failed fetch or an unindexable response still counts.
    pub fn check_fetch_limit(&self, reserve: bool) -> Result<()> {
        const MAX: usize = 3;
        let mut attempts = self
            .fetch_attempts
            .lock()
            .map_err(|_| anyhow::anyhow!("웹 조회 잠금 오류"))?;
        ensure!(
            *attempts < MAX && self.count("original")? < MAX,
            "한 턴의 원문 조회 시도와 등록은 각각 3건까지입니다"
        );
        if reserve {
            *attempts += 1;
        }
        Ok(())
    }

    fn insert(&self, source: &mut SourceRef, expected: Option<&str>) -> Result<()> {
        let mut sources = self
            .entries
            .lock()
            .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
        let mut existing = None;
        if let Some(input) = &source.input_sha256 {
            for previous in sources
                .values_mut()
                .filter(|s| s.kind == source.kind && s.location == source.location)
            {
                if previous.input_sha256.as_ref() != Some(input) {
                    previous.stale = true;
                } else if !previous.stale
                    && previous.sha256 == source.sha256
                    && previous.segments.is_empty()
                    && source.segments.is_empty()
                {
                    existing = Some(previous.id.clone());
                }
            }
        }
        ensure!(
            expected.is_none_or(|sha| source.input_sha256.as_deref() == Some(sha)),
            "원본 해시가 다릅니다. 원본을 확인하고 다시 분석하세요"
        );
        if let Some(id) = existing {
            source.id = id;
            return Ok(());
        }
        source.id = format!("S{}", sources.len() + 1);
        sources.insert(source.id.clone(), source.clone());
        Ok(())
    }
    fn get(&self, id: &str) -> Result<SourceRef> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
        let source = entries.get(id).context("현재 턴의 출처 ID가 필요합니다")?;
        ensure!(!source.stale, "원본이 변경되었습니다. 다시 분석하세요");
        Ok(source.clone())
    }
    fn verify(&self, source: &SourceRef, current: Option<&str>) -> Result<()> {
        if source.input_sha256.as_deref() != current || current.is_none() {
            let mut entries = self
                .entries
                .lock()
                .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
            if let Some(old) = entries.get_mut(&source.id) {
                old.stale = true;
            }
            anyhow::bail!("원본이 변경되었거나 확인할 수 없습니다. 다시 분석하세요");
        }
        Ok(())
    }
    pub fn record(&self, call: &ToolCall, result: &mut ToolResult) -> Result<()> {
        if !result.success {
            return Ok(());
        }
        let now = chrono::Utc::now().to_rfc3339();
        let mut truncated = result.truncated;
        let (kind, location, at, content) = match call.name.as_str() {
            "web_search" | "fetch_url" | "web_cache_read" | "desktop_browser_source" => {
                let meta: Value = serde_json::from_str(&result.output)?;
                let kind = if call.name == "web_cache_read" {
                    "cached"
                } else if matches!(call.name.as_str(), "fetch_url" | "desktop_browser_source") {
                    "original"
                } else {
                    "search_preview"
                };
                let url = meta["source"].as_str().context("출처 누락")?.to_owned();
                let at = meta["retrieved_at"]
                    .as_str()
                    .context("수집 시각 누락")?
                    .to_owned();
                let content = meta["content"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| meta["content"].to_string());
                truncated |= meta["truncated"] == true;
                (kind, url, at, content)
            }
            "transcribe" | "analyze" => {
                let location = call.args["path"]
                    .as_str()
                    .context("상대 경로 누락")?
                    .to_owned();
                let Ok(object) = serde_json::from_str::<Value>(&result.output) else {
                    return Ok(());
                };
                let Some(input) = object["input_sha256"].as_str() else {
                    return Ok(());
                };
                let Ok((content, segments)) = media_lines(&object) else {
                    return Ok(());
                };
                if content.is_empty()
                    || content.len() > 1024 * 1024
                    || agent_core::sensitive(&content)
                {
                    return Ok(());
                }
                let mut source = SourceRef::new("media", location, now, content);
                source.input_sha256 = Some(input.to_owned());
                source.segments = segments;
                source.truncated = truncated;
                return self.insert(&mut source, None);
            }
            "read_files" => {
                if let Some(batch) = local_batch(&call.args, result, &now) {
                    let mut entries = self
                        .entries
                        .lock()
                        .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
                    for mut source in batch {
                        source.id = format!("S{}", entries.len() + 1);
                        entries.insert(source.id.clone(), source);
                    }
                }
                return Ok(());
            }
            "read_file" => {
                let path = call.args["path"]
                    .as_str()
                    .context("상대 경로 누락")?
                    .to_owned();
                ("local", path, now, result.output.clone())
            }
            _ => return Ok(()),
        };
        if content.trim().is_empty() || agent_core::sensitive(&content) {
            return Ok(());
        }
        let mut source = SourceRef::new(kind, location, at, content);
        source.truncated = truncated;
        self.insert(&mut source, None)
    }
    pub fn index(&self) -> Result<String> {
        let sources = self
            .entries
            .lock()
            .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
        Ok(serde_json::to_string(&*sources)?)
    }
    pub fn report(&self, input: Value) -> Result<String> {
        let Report { claims } = serde_json::from_value(input)?;
        ensure!((1..=30).contains(&claims.len()), "근거는 1~30개입니다");
        let sources = self
            .entries
            .lock()
            .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?;
        // A line need not restate the date in a nearby caption. Only
        // group exact claims within one source and one section.
        let mut evidence = BTreeMap::new();
        for claim in &claims {
            if let Some(src) = sources.get(&claim.source).filter(|s| s.kind == "original")
                && let Some(query) = search_query_for(&sources, src)
            {
                let quote = claim.quote.trim();
                if quote.is_empty() || quote.len() > 800 || quote.contains(['\n', '\r']) {
                    continue;
                }
                if let Some(section) = claim.section(&src.content) {
                    let (_, group) = evidence
                        .entry((&src.id, section))
                        .or_insert_with(|| (query, String::new()));
                    group.push_str(quote);
                    group.push('\n');
                }
            }
        }
        let mut sections: [Vec<String>; 5] = Default::default();
        for claim in claims {
            let Some(src) = sources.get(&claim.source) else {
                sections[4].push("열어 보지 않은 자료".into());
                continue;
            };
            let quote = claim.quote.trim();
            if src.stale
                || src.kind == "search_preview"
                || quote.is_empty()
                || quote.len() > 800
                || quote.contains(['\n', '\r'])
                || !src.content.contains(quote)
            {
                sections[4].push(format!("{} · 직접 근거 미확인", src.id));
                continue;
            }
            if src.kind == "original"
                && let Some(section) = claim.section(&src.content)
                && evidence
                    .get(&(&src.id, section))
                    .is_some_and(|(query, group)| !quote_matches_search(query, group))
            {
                sections[4].push(format!(
                    "{} · 검색어의 핵심 사실을 직접 뒷받침하지 않는 인용",
                    src.id
                ));
                continue;
            }
            let (idx, line) = if let Some(start) = claim.start {
                ensure!(
                    src.kind == "original"
                        && src
                            .content
                            .get(start..)
                            .is_some_and(|s| s.starts_with(quote)),
                    "원문 인용 위치 불일치"
                );
                let idx = src.content[..start].matches('\n').count();
                (idx, src.content.lines().nth(idx).context("인용 행 누락")?)
            } else {
                src.content
                    .lines()
                    .enumerate()
                    .find(|(_, line)| line.contains(quote))
                    .context("인용 위치 확인 필요")?
            };
            let pos = if src.input_sha256.is_some() || src.complete_local {
                src.position(idx)
            } else if src.kind == "local" {
                line.split_once(": ")
                    .map(|v| v.0.to_owned())
                    .unwrap_or_else(|| format!("{}:{}", src.location, idx + 1))
            } else {
                format!("{} · 본문 {}행", src.location, idx + 1)
            };
            let pos = if src.kind == "cached" {
                format!("{pos} · 저장 시점 자료, 현재 상태 미확인")
            } else {
                pos
            };
            let group = if claim.conflict {
                2
            } else if src.kind == "local" || src.input_sha256.is_some() {
                0
            } else {
                1
            };
            let suffix = if src.truncated {
                " · 발췌 일부"
            } else {
                ""
            };
            sections[group].push(format!(
                "{} · {} · {}{} · SHA-256 {}\n\n> {}",
                src.id,
                clean(&pos),
                src.retrieved_at,
                suffix,
                src.sha256,
                clean(quote)
            ));
        }
        if !sections[2].is_empty() {
            sections[3].push("상충하는 자료의 대상 버전을 구분하고 현재 프로젝트에서 관련 검사를 실행해 확인하세요.".into());
        }
        let mut out = String::from("# 조사 기록\n");
        for (heading, rows) in [
            "현재 코드",
            "확인한 외부 자료",
            "차이와 상충",
            "권장 확인",
            "확인하지 못한 점",
        ]
        .into_iter()
        .zip(sections)
        {
            out.push_str(&format!(
                "\n## {heading}\n\n{}\n",
                if rows.is_empty() {
                    "기록 없음".into()
                } else {
                    rows.join("\n\n")
                }
            ));
        }
        Ok(out)
    }
    pub fn count(&self, kind: &str) -> Result<usize> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| anyhow::anyhow!("출처 잠금 오류"))?
            .values()
            .filter(|s| s.kind == kind)
            .count())
    }
}
#[derive(Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MeetingRequest {
    path: Option<String>,
    pub(crate) note: Option<String>,
    source: Option<String>,
    origin: Option<String>,
    timezone: Option<String>,
    expected_sha256: Option<String>,
}

impl MeetingRequest {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            [&self.path, &self.note, &self.source]
                .iter()
                .filter(|s| s.is_some())
                .count()
                == 1,
            "path, note 또는 source 중 하나만 지정하세요"
        );
        ensure!(
            self.expected_sha256
                .as_deref()
                .is_none_or(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())),
            "원본 SHA-256을 확인하세요"
        );
        local_origin(self)?;
        Ok(())
    }
}

/// A date in the explicitly supplied time zone. No fallback to the host's clock.
fn local_origin(request: &MeetingRequest) -> Result<Option<chrono::NaiveDate>> {
    let (Some(origin), Some(zone)) = (&request.origin, &request.timezone) else {
        return Ok(None);
    };
    let offset = match zone.as_str() {
        "UTC" | "Z" => 0,
        "Asia/Seoul" | "KST" => 9 * 3600,
        z => {
            let b = z.as_bytes();
            ensure!(
                b.len() == 6
                    && matches!(b[0], b'+' | b'-')
                    && b[3] == b':'
                    && b[1..3].iter().chain(&b[4..]).all(u8::is_ascii_digit),
                "시간대는 ±HH:MM 또는 Asia/Seoul 형식이어야 합니다"
            );
            let hour = z[1..3].parse::<i32>()?;
            let minute = z[4..].parse::<i32>()?;
            ensure!(
                minute < 60 && hour * 60 + minute <= 14 * 60 && z != "-00:00",
                "잘못된 시간대"
            );
            (hour * 3600 + minute * 60) * if b[0] == b'-' { -1 } else { 1 }
        }
    };
    let date = if origin.len() == 10 {
        chrono::NaiveDate::parse_from_str(origin, "%Y-%m-%d")?
    } else {
        let instant = chrono::DateTime::parse_from_rfc3339(origin)?;
        instant
            .naive_utc()
            .checked_add_signed(chrono::TimeDelta::seconds(offset.into()))
            .context("기준일 범위 초과")?
            .date()
    };
    Ok(Some(date))
}
fn due_date(raw: &str, origin: Option<chrono::NaiveDate>) -> Option<String> {
    let (raw, clock) = if let Some((part, time)) = raw.rsplit_once(' ')
        && time.contains(':')
    {
        if time.len() != 5 {
            return None;
        }
        (
            part,
            Some(chrono::NaiveTime::parse_from_str(time, "%H:%M").ok()?),
        )
    } else {
        (raw, None)
    };
    let date = if raw.len() == 10
        && let Ok(day) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
    {
        day
    } else {
        let days = match raw {
            "오늘" | "today" => 0,
            "내일" | "tomorrow" => 1,
            "모레" => 2,
            _ => {
                let number = raw.strip_suffix("일 후")?;
                if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                number.parse::<u32>().ok()?
            }
        };
        origin?.checked_add_days(chrono::Days::new(days.into()))?
    };
    Some(if let Some(time) = clock {
        format!("{date}T{}", time.format("%H:%M"))
    } else {
        date.to_string()
    })
}

fn current_media_hash(rt: &crate::Runtime, source: &SourceRef) -> Option<String> {
    rt.local
        .read_attachment(&source.location, 100 * 1024 * 1024)
        .ok()
        .map(|bytes| hash(&bytes))
}

/// Compare only materials referenced by the report, once per source. If a
/// source was deleted, restricted or edited its old text loses citation status.
pub(crate) fn verify_claims(
    rt: &crate::Runtime,
    input: &Value,
    note: impl Fn(&str) -> Result<Option<Value>>,
) -> Result<()> {
    let claims = input["claims"].as_array().context("주장 목록 누락")?;
    ensure!(claims.len() <= 30, "근거는 1~30개입니다");
    let ids: std::collections::BTreeSet<_> =
        claims.iter().filter_map(|c| c["source"].as_str()).collect();
    for id in ids {
        let Ok(source) = rt.sources.get(id) else {
            continue;
        };
        let digest = match source.kind.as_str() {
            "media" => current_media_hash(rt, &source),
            "document" => rt
                .local
                .read_attachment(&source.location, 1024 * 1024)
                .ok()
                .map(|v| hash(&v)),
            "note" => note(&source.location)
                .ok()
                .flatten()
                .and_then(|v| v["text"].as_str().map(|s| hash(s.as_bytes()))),
            _ => continue,
        };
        rt.sources.verify(&source, digest.as_deref())?;
    }
    Ok(())
}

pub(crate) fn meeting(
    rt: &crate::Runtime,
    request: &MeetingRequest,
    note_text: Option<&str>,
) -> Result<String> {
    let origin = local_origin(request)?;
    let mut source = match (&request.path, &request.note, &request.source) {
        (None, None, Some(id)) => {
            let source = rt.sources.get(id)?;
            ensure!(
                source.kind == "media" && !source.truncated,
                "음성 또는 영상의 전체 인식 결과를 선택하세요"
            );
            let current = current_media_hash(rt, &source);
            rt.sources.verify(&source, current.as_deref())?;
            source
        }
        (Some(path), None, None) => {
            let bytes = rt.local.read_attachment(path, 1024 * 1024)?;
            document("document", path, std::str::from_utf8(&bytes)?)?
        }
        (None, Some(title), None) => document("note", title, note_text.context("메모 없음")?)?,
        _ => anyhow::bail!("path, note 또는 source 중 하나만 지정하세요"),
    };
    if source.id.is_empty() {
        rt.sources
            .insert(&mut source, request.expected_sha256.as_deref())?;
    }
    ensure!(
        request
            .expected_sha256
            .as_ref()
            .is_none_or(|expected| source.input_sha256.as_ref() == Some(expected)),
        "원본 해시가 다릅니다. 원본을 확인하고 다시 분석하세요"
    );
    minutes(&source, origin, request)
}

fn document(kind: &str, path: &str, body: &str) -> Result<SourceRef> {
    ensure!(
        body.len() <= 1024 * 1024 && !body.contains('\0') && !agent_core::sensitive(body),
        "크기 또는 민감 자료 확인 필요"
    );
    let mut source = SourceRef::new(
        kind,
        path.to_owned(),
        chrono::Utc::now().to_rfc3339(),
        body.to_owned(),
    );
    source.input_sha256 = Some(source.sha256.clone());
    Ok(source)
}

fn heading(line: &str) -> Option<(&'static str, &str)> {
    let text = line.trim_start_matches(['-', '*', '•', ' ']);
    let first = text.split('|').next()?;
    for (prefix, kind) in [
        ("결정", "decision"),
        ("Decision", "decision"),
        ("할 일", "task"),
        ("TODO", "task"),
        ("Action", "task"),
    ] {
        if let Some(rest) = first.strip_prefix(prefix)
            && rest.starts_with([' ', ':', '：', '\t'])
        {
            let summary = rest.trim_start_matches([' ', ':', '：', '\t']).trim_end();
            if !summary.is_empty() {
                return Some((kind, summary));
            }
        }
    }
    None
}

fn field<'a>(line: &'a str, name: &str) -> &'a str {
    let mut values = line
        .split('|')
        .skip(1)
        .map(str::trim)
        .filter_map(|part| part.strip_prefix(name))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match values.next() {
        Some(first) if values.all(|v| v == first) => first,
        _ => "미정",
    }
}

fn minutes(
    source: &SourceRef,
    origin: Option<chrono::NaiveDate>,
    request: &MeetingRequest,
) -> Result<String> {
    let mut rows = Vec::<Value>::new();
    let mut previous = BTreeMap::<String, (u64, usize)>::new();
    let mut lines = source.content.lines().enumerate().peekable();
    let mut chunks = 0;
    let mut locations = 0;
    while lines.peek().is_some() {
        chunks += 1;
        for (n, line) in lines.by_ref().take(128) {
            let text = line.trim().trim_start_matches('\u{feff}');
            let Some((kind, summary)) = heading(text) else {
                continue;
            };
            ensure!(
                text.len() <= 8192 && locations < 500,
                "회의록 범위를 나누어 주세요"
            );
            locations += 1;
            let owner = field(text, "담당:");
            let due = field(text, "기한:");
            let confirmed = text.split('|').map(str::trim).any(|v| v == "확정")
                && !text
                    .split('|')
                    .map(str::trim)
                    .any(|v| matches!(v, "미확정" | "검토 중" | "보류"));
            let segment = source.segments.get(n);
            let position = json!({"line":n+1,"segment":segment,"copy_location":source.position(n)});
            if let Some(seg) = segment {
                let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((end, index)) = previous.get_mut(&key)
                    && (seg.start_ms < *end || (seg.start_ms == *end && seg.end_ms == *end))
                {
                    rows[*index]["positions"]
                        .as_array_mut()
                        .context("구간 목록 누락")?
                        .push(position);
                    *end = (*end).max(seg.end_ms);
                    continue;
                }
                previous.insert(key, (seg.end_ms, rows.len()));
            }
            ensure!(rows.len() < 100, "회의록 범위를 나누어 주세요");
            rows.push(json!({
                "source":source.location,"source_id":source.id,"source_kind":source.kind,"kind":kind,"summary":summary,
                "line":n+1,"quote":text,"owner":owner,"due":due,"due_absolute":due_date(due,origin),
                "confirmed":confirmed,"positions":[position],
                "start_ms":segment.map(|s|s.start_ms),"end_ms":segment.map(|s|s.end_ms)
            }));
        }
    }
    Ok(json!({"path":source.location,"source_id":source.id,"source_kind":source.kind,"sha256":source.input_sha256,"items":rows,"chunks":chunks,
        "origin":request.origin,"timezone":request.timezone}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_sources_preserve_row_ownership_and_only_quote_file_text() -> Result<()> {
        let sources = Sources::default();
        let call = ToolCall {
            name: "read_files".into(),
            args: json!({"paths":["a","a.js"]}),
        };
        let mut output = ToolResult::ok("a:1: first\na:2: a.js:1: decoy\na.js:1: 둘\n");
        sources.record(&call, &mut output)?;
        assert_eq!(sources.count("local")?, 2);
        assert_eq!(sources.get("S1")?.content, "first\na.js:1: decoy\n");
        assert_eq!(sources.get("S2")?.content, "둘\n");
        let md = sources.report(json!({"claims":[
            {"source":"S1","quote":"decoy"},
            {"source":"S2","quote":"둘"},
            {"source":"S2","quote":"decoy"},
            {"source":"S2","quote":"a.js:1:"}
        ]}))?;
        assert_eq!(md.matches("SHA-256").count(), 2);
        assert!(md.contains("S1 · a:2 ·") && md.contains("S2 · a.js:1 ·"));
        Ok(())
    }

    #[test]
    fn web_report_rejects_an_exact_but_irrelevant_quote() -> Result<()> {
        let sources = Sources::default();
        let query = "Billboard Hot 100 chart date March 5, 1983 Michael Jackson Billie Jean";
        let mut search = ToolResult::ok(json!({
            "source":"http://127.0.0.1:18080/search?q=Billboard+Hot+100+chart+date+March+5%2C+1983+Michael+Jackson+Billie+Jean",
            "retrieved_at":"now",
            "content":[],
            "truncated":true,
        }).to_string());
        sources.record(
            &ToolCall {
                name: "web_search".into(),
                args: json!({"query":query}),
            },
            &mut search,
        )?;
        let text = "MICHAEL JACKSON WAS 24 WHEN HE MADE Billboard chart history with what is arguably his most iconic song. When ‘Billie Jean’ ascended to No. 1 on the Billboard Hot 100 dated March 5, 1983.";
        let mut original = ToolResult::ok(
            json!({
                "source":"https://www.billboard.com/charts/example",
                "retrieved_at":"now",
                "content":text,
                "truncated":false,
            })
            .to_string(),
        );
        sources.record(
            &ToolCall {
                name: "fetch_url".into(),
                args: json!({"url":"https://www.billboard.com/charts/example"}),
            },
            &mut original,
        )?;

        let unrelated = sources.report(json!({"claims":[{
            "source":"S2",
            "quote":"MICHAEL JACKSON WAS 24 WHEN HE MADE Billboard chart history with what is arguably his most iconic song."
        }]}))?;
        assert!(unrelated.contains("검색어의 핵심 사실을 직접 뒷받침하지 않는 인용"));

        let direct = sources.report(json!({"claims":[{
            "source":"S2",
            "quote":"When ‘Billie Jean’ ascended to No. 1 on the Billboard Hot 100 dated March 5, 1983."
        }]}))?;
        assert!(direct.contains("Billie Jean") && direct.contains("SHA-256"));
        Ok(())
    }

    #[test]
    fn dated_group_is_bound_to_its_search_and_section() -> Result<()> {
        let sources = Sources::default();
        let mut first = SourceRef::new(
            "search_preview",
            "https://search.example/?q=March+5+1983".into(),
            "now".into(),
            "[]".into(),
        );
        sources.insert(&mut first, None)?;
        let mut page = SourceRef::new(
            "original",
            "https://example.org/week".into(),
            "now".into(),
            "1983년 1위 목록\n3월 5일 곡명\n\n3월 19일 다른 곡".into(),
        );
        sources.insert(&mut page, None)?;
        let mut later = SourceRef::new(
            "search_preview",
            "https://search.example/?q=March+19+1983".into(),
            "now".into(),
            "[]".into(),
        );
        sources.insert(&mut later, None)?;
        let result = sources.report(json!({"claims":[
            {"source":"S2","quote":"1983년 1위 목록"},
            {"source":"S2","quote":"3월 5일 곡명"},
            {"source":"S2","quote":"3월 19일 다른 곡"}
        ]}))?;
        assert!(
            result.contains("> 3월 5일 곡명") && !result.contains("> 3월 19일 다른 곡"),
            "{result}"
        );
        Ok(())
    }

    #[test]
    fn ambiguous_or_incomplete_group_never_publishes_a_partial_source() -> Result<()> {
        let sources = Sources::default();
        let call = ToolCall {
            name: "read_files".into(),
            args: json!({"paths":["a","b"]}),
        };
        for batch in [
            "a:1: first\n",
            "b:1: second\na:1: first\n",
            "a:1: first\nb:2: second\n",
            "a:1: first\nb:1: second\na:2: more\n",
            "a:1: first\nb:1: second\nc:1: extra\n",
            "a:1: first\nb:1: ACCESS_TOKEN=synthetic_only\n",
            "a:1: first\nb:1: partial",
        ] {
            sources.record(&call, &mut ToolResult::ok(batch))?;
            assert_eq!(sources.count("local")?, 0);
        }
        let mut output = ToolResult::ok("a:1: first\nb:1: second\n");
        output.truncated = true;
        sources.record(&call, &mut output)?;
        assert_eq!(sources.count("local")?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn selected_document_is_citable_only_while_unchanged() -> Result<()> {
        use agent_core::ToolExecutor;
        let temp = tempfile::tempdir()?;
        let rt = runtime(&temp)?;
        let path = rt.config.workspace.join("meeting.md");
        std::fs::write(&path, "회의\n결정: 확인")?;
        let tools = crate::extensions::Tools(rt);
        let request = |args| ToolCall {
            name: "meeting_minutes".into(),
            args,
        };
        for args in [
            json!({}),
            json!({"path":"meeting.md","note":"secret"}),
            json!({"source":"S1","extra":true}),
        ] {
            assert!(tools.prepare(&request(args)).await.is_err());
        }
        let prepared = tools
            .prepare(&request(json!({"path":"meeting.md"})))
            .await?;
        let output = tools.execute(prepared, Default::default()).await?;
        let parsed: Value = serde_json::from_str(&output.output)?;
        let report = ToolCall {
            name: "research_report".into(),
            args: json!({"claims":[{"source":parsed["source_id"],"quote":"확인"}]}),
        };
        let prepared = tools.prepare(&report).await?;
        let cited = tools.execute(prepared, Default::default()).await?;
        assert!(cited.output.contains("meeting.md:2"));
        std::fs::write(path, "회의 취소")?;
        let prepared = tools.prepare(&report).await?;
        assert!(tools.execute(prepared, Default::default()).await.is_err());
        Ok(())
    }

    fn runtime(temp: &tempfile::TempDir) -> Result<crate::Runtime> {
        let workspace = temp.path().join("workspace");
        std::fs::create_dir(&workspace)?;
        crate::Runtime::open(crate::Config {
            workspace,
            data_dir: temp.path().join("db"),
            ..Default::default()
        })
    }

    #[test]
    fn supplied_zone_and_origin_are_required_for_relative_dates() -> Result<()> {
        let mut request = MeetingRequest {
            origin: Some("2024-02-28T16:30:00Z".into()),
            ..Default::default()
        };
        assert_eq!(due_date("내일", local_origin(&request)?), None);
        request.timezone = Some("Asia/Seoul".into());
        let day = local_origin(&request)?;
        assert_eq!(due_date("오늘", day).as_deref(), Some("2024-02-29"));
        assert_eq!(
            due_date("내일 14:10", day).as_deref(),
            Some("2024-03-01T14:10")
        );
        assert_eq!(due_date("내일 24:75", day), None);
        assert_eq!(due_date("내일쯤", day), None);
        assert_eq!(due_date("2024-02-30", day), None);
        request.timezone = Some("-05:00".into());
        assert_eq!(
            due_date("내일", local_origin(&request)?).as_deref(),
            Some("2024-02-29")
        );
        for zone in ["-00:00", "+14:01", "01:00", "무효", "UTC+9", "EST"] {
            request.timezone = Some(zone.into());
            assert!(local_origin(&request).is_err());
        }
        request.timezone = Some("+09:00".into());
        request.origin = None;
        assert_eq!(due_date("내일", local_origin(&request)?), None);
        request.origin = Some("2024-12-31".into());
        assert_eq!(
            due_date("2일 후", local_origin(&request)?).as_deref(),
            Some("2025-01-02")
        );
        Ok(())
    }

    #[test]
    fn document_note_and_verification_use_only_one_selected_input() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let rt = runtime(&temp)?;
        let path = rt.config.workspace.join("회의.md");
        std::fs::write(
            &path,
            "안건\n결정: 인수 | 확정\n할 일: 전달 | 담당: 서준 | 기한: 내일\n결정적 이유",
        )?;
        let mut req = MeetingRequest {
            path: Some("회의.md".into()),
            origin: Some("2026-12-12".into()),
            timezone: Some("KST".into()),
            ..Default::default()
        };
        let first: Value = serde_json::from_str(&meeting(&rt, &req, None)?)?;
        assert_eq!(first["items"].as_array().unwrap().len(), 2);
        assert_eq!(first["items"][0]["confirmed"], true);
        assert_eq!(first["items"][1]["due_absolute"], "2026-12-13");
        assert_eq!(
            first["items"][1]["positions"][0]["copy_location"],
            "회의.md:3"
        );
        req.expected_sha256 = first["sha256"].as_str().map(str::to_owned);
        std::fs::write(&path, "결정: 수정")?;
        assert!(meeting(&rt, &req, None).is_err());
        assert!(rt.sources.get("S1").is_err());
        req.note = Some("메모".into());
        assert!(meeting(&rt, &req, Some("업무")).is_err());
        req.path = None;
        req.expected_sha256 = None;
        assert!(meeting(&rt, &req, None).is_err());
        let text = "TODO 배포 | 담당: 민지 | 담당: 유진 | 기한: 미정 | 확정 | 보류";
        let data: Value = serde_json::from_str(&meeting(&rt, &req, Some(text))?)?;
        let item = &data["items"][0];
        assert_eq!(item["owner"], "미정");
        assert_eq!(item["confirmed"], false);
        let claims = json!({"claims":[{"source":data["source_id"],"quote":"배포"}]});
        verify_claims(&rt, &claims, |_| Ok(Some(json!({"text":text}))))?;
        assert!(rt.sources.report(claims.clone())?.contains("메모:1"));
        assert!(verify_claims(&rt, &claims, |_| Ok(None)).is_err());
        assert!(!rt.sources.report(claims)?.contains("SHA-256"));
        Ok(())
    }

    #[test]
    fn runner_observations_merge_overlap_across_chunks_and_recheck_hashes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let rt = runtime(&temp)?;
        let mut speech = (0..127)
            .map(|i| json!({"start_ms":i*100,"end_ms":i*100+100,"text":"배경"}))
            .collect::<Vec<_>>();
        for (start, end) in [(12700, 14000), (13200, 15000), (19000, 20000)] {
            speech.push(json!({"start_ms":start,"end_ms":end,"text":"결정: 배포 | 확정"}));
        }
        let frames = json!([{"pts_ms":23000,"observation":"할 일: 확인 | 담당: 선우"}]);
        let cases = [
            (
                "회의.wav",
                "transcribe",
                json!({"segments":[{"start":0.125,"end":1.25,"text":"결정: 인수"}]}),
                1,
            ),
            (
                "녹음.wav",
                "transcribe",
                json!({"segments":[{"start":1.25,"start_ms":1250,"end":3,"end_ms":3000,"text":"할 일 전달"}]}),
                1,
            ),
            (
                "영상.mp4",
                "analyze",
                json!({"frames":frames,"speech":speech,"answer":"결정: 인용 금지"}),
                3,
            ),
            (
                "무음.mp4",
                "analyze",
                json!({"frames":[],"speech":[],"answer":"결정: 인용 금지"}),
                0,
            ),
            (
                "오류.wav",
                "transcribe",
                json!({"error":"decode","segments":[{"start":1,"end":2,"text":"결정: 인용 금지"}]}),
                0,
            ),
        ];
        let mut count = 0;
        for (name, tool, mut output, expected) in cases {
            let path = rt.config.workspace.join(name);
            std::fs::write(&path, name)?;
            output["input_sha256"] = json!(hash(name.as_bytes()));
            rt.sources.record(
                &ToolCall {
                    name: tool.into(),
                    args: json!({"path":name}),
                },
                &mut ToolResult::ok(output.to_string()),
            )?;
            if expected == 0 {
                assert_eq!(rt.sources.count("media")?, count);
                continue;
            }
            count += 1;
            let id = format!("S{count}");
            let req = MeetingRequest {
                source: Some(id.clone()),
                ..Default::default()
            };
            let parsed: Value = serde_json::from_str(&meeting(&rt, &req, None)?)?;
            let rows = parsed["items"].as_array().unwrap();
            assert_eq!(rows.len(), expected);
            if tool == "analyze" {
                assert_eq!(parsed["chunks"], 2);
                assert_eq!(rows[0]["positions"].as_array().unwrap().len(), 2);
                assert_eq!(rows[0]["positions"][1]["segment"]["end_ms"], 15000);
                assert_eq!(rows[1]["start_ms"], 19000);
                assert_eq!(rows[2]["positions"][0]["segment"]["channel"], "frames");
                let claims = json!({"claims":[{"source":id,"quote":"선우"},{"source":id,"quote":"인용 금지"}]});
                verify_claims(&rt, &claims, |_| unreachable!())?;
                let report = rt.sources.report(claims)?;
                assert!(report.contains("23000") && !report.contains("인용 금지"));
            } else {
                assert_eq!(rows[0]["start_ms"], if count == 1 { 125 } else { 1250 });
            }
            std::fs::write(path, "수정")?;
            assert!(meeting(&rt, &req, None).is_err());
            assert!(rt.sources.get(&id).is_err());
        }
        assert!(
            media_lines(&json!({"segments":[{"start":0.2,"start_ms":5,"end":1,"text":"결정"}]}))
                .is_err()
        );
        assert!(media_lines(&json!({"segments":[{"start":3,"end":1,"text":"결정"}]})).is_err());
        Ok(())
    }

    #[test]
    fn thirty_excerpts_ten_conflicts_and_no_search_citations() -> Result<()> {
        for n in 0..10 {
            let sources = Sources::default();
            let mut claims = vec![];
            for (i, kind) in ["read_file", "fetch_url", "fetch_url", "web_search"]
                .into_iter()
                .enumerate()
            {
                let text = format!("version {n}.{i}");
                let mut output = if i == 0 {
                    ToolResult::ok(format!("src/lib.rs:7: {text}"))
                } else {
                    ToolResult::ok(json!({"source":format!("https://docs.example.org/{i}"),"retrieved_at":"2026","content":text}).to_string())
                };
                sources.record(
                    &ToolCall {
                        name: kind.into(),
                        args: json!({"path":"src/lib.rs"}),
                    },
                    &mut output,
                )?;
                claims.push(json!({"source":format!("S{}",i+1),"quote":text,"conflict":i==2}));
            }
            claims.push(json!({"source":"S1","quote":"version 999"}));
            let md = sources.report(json!({"claims":claims}))?;
            assert_eq!(md.matches("SHA-256").count(), 3);
            assert!(!md.contains("version 999"));
            assert!(!md.contains("example.org/3"));
            assert!(md.contains("src/lib.rs:7") && md.contains("상충하는 자료"));
        }
        Ok(())
    }
    #[test]
    fn minutes_do_not_invent_owners_or_deadlines() -> Result<()> {
        let source = document(
            "document",
            "자료.md",
            "회의\n할 일 배포 | 담당: 민수\n결정 연기 | 확정",
        )?;
        let parsed: Value =
            serde_json::from_str(&minutes(&source, None, &MeetingRequest::default())?)?;
        assert_eq!(parsed["items"][0]["due"], "미정");
        assert_eq!(parsed["items"][1]["owner"], "미정");
        assert_eq!(parsed["items"][1]["line"], 3);
        Ok(())
    }
}

#[test]
fn knowledge_engine_duplicate_quote_position() -> Result<()> {
    let sources = Sources::default();
    let text = "기록\n같은 말\n\n다른 기록\n같은 말";
    let url = "https://example.org/record";
    let mut original = ToolResult::ok(
        json!({"source":url,"retrieved_at":"now","content":text,"truncated":false}).to_string(),
    );
    sources.record(
        &ToolCall {
            name: "fetch_url".into(),
            args: json!({"url":url}),
        },
        &mut original,
    )?;
    let report = |start: usize| {
        sources.report(json!({"claims":[{"source":"S1","quote":"같은 말","start":start}]}))
    };
    let offset = text.rfind("같은 말").unwrap();
    assert!(report(offset)?.contains("본문 5행"));
    assert!(report(offset + 1).is_err());
    assert!(report(0).is_err());
    Ok(())
}

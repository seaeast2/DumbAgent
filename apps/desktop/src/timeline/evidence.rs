//! Convert trusted tool envelopes into text-only source cards. Neither web
//! addresses nor media paths are opened by rendering or copying a card.
use crate::theme::*;
use agent_core::{Event, EventData};
use chrono::{DateTime, Local};
use gpui::{Div, FontWeight, div, prelude::*, px};
use serde_json::Value;

mod meeting;

struct Entry {
    title: String,
    url: Option<String>,
    text: String,
    points: Vec<meeting::Point>,
}

pub(super) struct Evidence {
    kind: &'static str,
    origin: String,
    at: Option<String>,
    entries: Vec<Entry>,
}

pub(super) fn search_preview(event: &Event, log: &[Event]) -> Option<Div> {
    let EventData::ApprovalRequested { call, .. } = &event.data else {
        return None;
    };
    if call.name != "fetch_url" {
        return None;
    }
    let url = call.args["url"].as_str()?;
    let entry = log
        .iter()
        .rev()
        .filter(|e| {
            e.turn_id == event.turn_id
                && e.seq < event.seq
                && matches!(&e.data, EventData::ToolFinished { name, .. } if name == "web_search")
        })
        .find_map(|e| {
            for_event(e, log)?
                .entries
                .into_iter()
                .find(|hit| hit.url.as_deref() == Some(url))
        })?;
    Some(
        column()
            .gap(px(5.))
            .p(px(10.))
            .bg(rgb(PANEL))
            .rounded(px(8.))
            .child(label("검색 후보 · 원문 미확인").text_color(rgb(GOLD)))
            .child(div().text_color(rgb(TEXT)).child(entry.title))
            .child(label(url.to_owned()).truncate())
            .child(
                div()
                    .text_color(rgb(SUB))
                    .text_size(px(13.))
                    .child(ellipsis(&entry.text, 280)),
            ),
    )
}

pub(super) fn for_event(event: &Event, log: &[Event]) -> Option<Evidence> {
    let EventData::ToolFinished {
        name,
        result,
        call_id,
    } = &event.data
    else {
        return None;
    };
    if !result.success || result.truncated {
        return None;
    }
    if !matches!(
        name.as_str(),
        "web_search" | "fetch_url" | "transcribe" | "analyze" | "meeting_minutes"
    ) {
        return None;
    }
    let file = log.iter().rev().find_map(|e| match &e.data {
        EventData::ToolStarted { call_id: id, call }
            if e.turn_id == event.turn_id && call_id == id =>
        {
            call.args["path"].as_str()
        }
        _ => None,
    });
    parse(name, &result.output, file)
}

fn timestamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn time(value: &Value, name: &str) -> Option<u64> {
    value[format!("{name}_ms")].as_u64().or_else(|| {
        value[name]
            .as_f64()
            .filter(|s| *s >= 0.0)
            .map(|s| (s * 1000.0).round() as u64)
    })
}

fn parse(name: &str, text: &str, path: Option<&str>) -> Option<Evidence> {
    let data: Value = serde_json::from_str(text).ok()?;
    if name == "meeting_minutes" {
        return meeting::parse(&data);
    }
    let mut entries = Vec::new();
    if matches!(name, "web_search" | "fetch_url") {
        let origin = data["source"].as_str()?.to_owned();
        let received = data["retrieved_at"].as_str()?;
        let at = DateTime::parse_from_rfc3339(received)
            .ok()
            .map(|date| {
                date.with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M:%S %:z")
                    .to_string()
            })
            .unwrap_or_else(|| received.to_owned());
        let kind = match (name, data["source_type"].as_str()?) {
            ("web_search", "search_preview") => {
                for hit in data["content"].as_array()? {
                    entries.push(Entry {
                        title: hit["title"].as_str().unwrap_or_default().to_owned(),
                        points: vec![],
                        url: Some(hit["url"].as_str()?.to_owned()),
                        text: hit["preview"].as_str().unwrap_or_default().to_owned(),
                    });
                }
                "검색 요약"
            }
            ("fetch_url", "original") => {
                entries.push(Entry {
                    title: "본문".into(),
                    points: vec![],
                    url: None,
                    text: data["content"].as_str()?.to_owned(),
                });
                "웹 원문"
            }
            _ => return None,
        };
        return Some(Evidence {
            kind,
            origin,
            at: Some(at),
            entries,
        });
    }

    let media = data
        .get("result")
        .filter(|v| v.is_object())
        .unwrap_or(&data);
    let origin = path.unwrap_or("원본 경로 미기록").to_string();
    let kind = match name {
        "transcribe" => "음성 전사",
        "analyze" => "미디어 분석",
        _ => return None,
    };
    if let Some(answer) = media["answer"].as_str() {
        entries.push(Entry {
            title: "분석 결과".into(),
            points: vec![],
            url: None,
            text: answer.to_owned(),
        });
    }
    for warning in media["warnings"].as_array().into_iter().flatten() {
        if let Some(reason) = warning["reason"]
            .as_str()
            .or_else(|| warning["code"].as_str())
        {
            entries.push(Entry {
                title: "주의".into(),
                points: vec![],
                url: None,
                text: reason.to_owned(),
            });
        }
    }
    let cited = |item: &Value| {
        let id = item["id"].as_str()?;
        media["evidence_ids"]
            .as_array()?
            .iter()
            .any(|v| v.as_str() == Some(id))
            .then_some("근거 · ")
    };
    let mut timeline = vec![];
    for segment in media["segments"]
        .as_array()
        .or_else(|| media["speech"].as_array())
        .into_iter()
        .flatten()
    {
        let Some(text) = segment["text"].as_str() else {
            continue;
        };
        let start = time(segment, "start")?;
        let end = time(segment, "end")?;
        let title = format!(
            "{}발화 · {} – {}",
            cited(segment).unwrap_or_default(),
            timestamp(start),
            timestamp(end)
        );
        timeline.push((
            start,
            Entry {
                title,
                url: None,
                text: text.to_owned(),
                points: vec![],
            },
        ));
    }
    for frame in media["frames"].as_array().into_iter().flatten() {
        let Some(observation) = frame["observation"].as_str() else {
            continue;
        };
        let at = frame["pts_ms"].as_u64()?;
        let title = format!(
            "{}화면 · {}",
            cited(frame).unwrap_or_default(),
            timestamp(at)
        );
        timeline.push((
            at,
            Entry {
                title,
                url: None,
                text: observation.to_owned(),
                points: vec![],
            },
        ));
    }
    timeline.sort_by_key(|(ms, _)| *ms);
    entries.extend(timeline.into_iter().map(|(_, item)| item));
    if entries.is_empty() {
        let text = media["text"].as_str()?;
        entries.push(Entry {
            title: "전사 내용".into(),
            points: vec![],
            url: None,
            text: if text.trim().is_empty() {
                "인식된 발화가 없습니다.".into()
            } else {
                text.to_owned()
            },
        });
    }
    Some(Evidence {
        kind,
        origin,
        entries,
        at: None,
    })
}

impl Evidence {
    fn summary(&self) -> String {
        let first = self
            .entries
            .first()
            .map(|entry| entry.text.as_str())
            .unwrap_or("추출한 항목이 없습니다.");
        format!(
            "{}  ·  {}\n\n{}",
            self.kind,
            self.origin,
            crate::theme::ellipsis(first, 360)
        )
    }

    pub(super) fn panel(self, cx: &mut gpui::Context<crate::Desktop>) -> Div {
        let mut panel = column()
            .gap(px(9.))
            .font_family("Segoe UI")
            .text_size(px(13.))
            .line_height(px(21.))
            .child(badge(self.kind, MINT, TINT))
            .child(div().text_color(rgb(BLUE)).child(self.origin))
            .when_some(self.at, |p, at| {
                p.child(label(format!("조회 시각  ·  {at}")))
            });
        if self.entries.is_empty() {
            return panel.child(label("추출한 항목이 없습니다."));
        }
        let total = self.entries.len();
        let mut index = 0;
        for entry in self.entries.into_iter().take(120) {
            panel = panel.child(
                column()
                    .gap(px(5.))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt(px(12.))
                    .pb(px(5.))
                    .when(!entry.title.is_empty(), |c| {
                        c.child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child(entry.title),
                        )
                    })
                    .when_some(entry.url, |c, url| {
                        c.child(div().text_size(px(12.)).text_color(rgb(BLUE)).child(url))
                    })
                    .child(div().text_color(rgb(SUB)).child(entry.text)),
            );
            for point in entry.points {
                panel = panel.child(point.controls(index, cx));
                index += 1;
            }
        }
        if total > 120 {
            panel = panel.child(label(format!(
                "총 {total}개 중 120개 표시 · 복사하면 전체 기록을 확인할 수 있습니다."
            )));
        }
        panel
    }
}

/// A direct /tool call repeats the tool output verbatim as its answer. Leave
/// ordinary model answers intact, even if they happen to contain JSON.
pub(super) fn answer(event: &Event, log: &[Event]) -> Option<String> {
    let EventData::AnswerReady { text, .. } = &event.data else {
        return None;
    };
    let tool = log
        .iter()
        .rev()
        .find(|entry| entry.turn_id == event.turn_id && entry.seq < event.seq)?;
    let EventData::ToolFinished { result, .. } = &tool.data else {
        return None;
    };
    if result.output != *text {
        return None;
    }
    Some(for_event(tool, log)?.summary())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previews_and_originals_keep_distinct_sources_and_timestamps() {
        let mut data = json!({
            "source":"https://search.example.org/", "source_type":"search_preview",
            "retrieved_at":"2026-12-12T13:00:00+09:00",
            "content":[{"title":"제목","url":"https://docs.example.org/","preview":"요약"}]
        });
        let search = parse("web_search", &data.to_string(), None).unwrap();
        assert_eq!(search.kind, "검색 요약");
        assert!(search.at.is_some());
        assert_eq!(
            search.entries[0].url.as_deref(),
            Some("https://docs.example.org/")
        );
        assert_eq!(search.entries[0].text, "요약");
        assert!(parse("fetch_url", &data.to_string(), None).is_none());
        data["source"] = json!("https://docs.example.org/");
        data["source_type"] = json!("original");
        data["content"] = json!("원문");
        let page = parse("fetch_url", &data.to_string(), None).unwrap();
        assert_eq!(page.kind, "웹 원문");
        assert_eq!(page.origin, "https://docs.example.org/");
        assert_eq!(page.entries[0].text, "원문");
    }

    #[test]
    fn transcription_seconds_and_video_presentation_times_are_not_confused() {
        let text = json!({"segments":[{"start":1.25, "end":3, "text":"통화"}]});
        let audio = parse("transcribe", &text.to_string(), Some("call.wav")).unwrap();
        assert!(
            audio.entries[0]
                .title
                .contains("00:00:01.250 – 00:00:03.000")
        );
        let video = json!({
            "answer":"표시 결과", "evidence_ids":["f1"],
            "frames":[{"id":"f1", "pts_ms":500, "requested_ms":900, "observation":"화면 전환"}],
            "speech":[{"id":"s1", "start_ms":1250, "end_ms":3000, "text":"통화"}]
        });
        let report = parse("analyze", &video.to_string(), Some("clip.mp4")).unwrap();
        assert_eq!(report.origin, "clip.mp4");
        assert!(
            report.entries[1]
                .title
                .contains("근거 · 화면 · 00:00:00.500")
        );
        assert_eq!(report.entries[2].title, audio.entries[0].title);
    }
}

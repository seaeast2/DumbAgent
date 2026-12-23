//! Presentation is produced by the host, never parsed out of model Markdown.
use crate::{verification::verified_quotes, *};
use std::sync::Arc;

#[derive(Default)]
pub struct DisplayOptions {
    pub enabled: bool,
    pub gallery_only: bool,
    pub photos: Vec<Photo>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Photo {
    pub name: String,
    pub sha256: String,
    pub persist: bool,
    // Live transport only. The event JSON never carries pixels.
    #[serde(skip)]
    pub bytes: Option<Arc<Vec<u8>>>,
}
impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Photo")
            .field("persist", &self.persist)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceCard {
    pub url: String,
    pub title: String,
    pub excerpt: String,
    pub at: String,
    pub verified: bool,
    // Live only. Replaying a saved card must never initiate network access.
    #[serde(skip)]
    pub image_url: Option<String>,
    #[serde(skip)]
    pub photo_index: Option<usize>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Presentation {
    pub version: u8,
    pub photos: Vec<Photo>,
    pub sources: Vec<SourceCard>,
}

pub(crate) enum WebSources {
    Hidden,
    Candidates,
    WithCitations,
}

// Unrecognized or broken display metadata must never prevent text replay.
pub(crate) fn decode<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Presentation>, D::Error> {
    let raw = Value::deserialize(d)?;
    Ok(serde_json::from_value::<Presentation>(raw)
        .ok()
        .filter(|p| p.version == 1 && p.photos.len() <= 8 && p.sources.len() <= 5))
}

impl Presentation {
    pub fn description(&self) -> String {
        self.photos
            .iter()
            .enumerate()
            .map(|(i, p)| format!("[사진 {} · {}]", i + 1, p.name))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn text_fallback(&self, body: &str) -> String {
        let mut extra = self.description();
        for source in &self.sources {
            if body.contains(&source.url) || extra.contains(&source.url) {
                continue;
            }
            if !extra.is_empty() {
                extra.push('\n');
            }
            let kind = if source.verified {
                "원문 인용 확인"
            } else {
                "검색 후보 · 미검증"
            };
            extra.push_str(&format!("[{kind}] {} · {}", source.title, source.url));
        }
        extra
    }
    pub(crate) fn build(
        display: &DisplayOptions,
        items: &[Value],
        web: WebSources,
    ) -> Option<Self> {
        let mut sources = vec![];
        if !matches!(web, WebSources::Hidden) {
            let citations = if matches!(web, WebSources::WithCitations) {
                verified_quotes(items)
            } else {
                vec![]
            };
            let mut hits = vec![];
            for search in items
                .iter()
                .rev()
                .filter(|o| o["name"] == "web_search" && o["ok"] == true)
            {
                let Ok(data) =
                    serde_json::from_str::<Value>(search["result"].as_str().unwrap_or(""))
                else {
                    continue;
                };
                if data["source_type"] != "search_preview" {
                    continue;
                }
                let Some(rows) = data["content"].as_array() else {
                    continue;
                };
                for row in rows.iter().take(5) {
                    let Some(url) = row["url"].as_str() else {
                        continue;
                    };
                    if !url.starts_with("https://")
                        || url.len() > 2048
                        || sensitive(url)
                        || hits.iter().any(|c: &SourceCard| c.url == url)
                    {
                        continue;
                    }
                    hits.push(SourceCard {
                        url: url.into(),
                        title: prompt::clipped(&redact(row["title"].as_str().unwrap_or("")), 160),
                        excerpt: prompt::clipped(
                            &redact(row["preview"].as_str().unwrap_or("")),
                            280,
                        ),
                        at: prompt::clipped(data["retrieved_at"].as_str().unwrap_or(""), 48),
                        verified: false,
                        image_url: None,
                        photo_index: None,
                    });
                }
            }
            for (entry, quote) in citations.iter().take(5) {
                let (Some(url), Some(at)) = (entry["url"].as_str(), entry["retrieved_at"].as_str())
                else {
                    continue;
                };
                if sensitive(url) {
                    continue;
                }
                let title = hits
                    .iter()
                    .find(|c| c.url == url)
                    .map(|c| c.title.clone())
                    .unwrap_or_default();
                sources.push(SourceCard {
                    url: url.into(),
                    at: at.into(),
                    title,
                    excerpt: prompt::clipped(&redact(quote), 360),
                    verified: true,
                    image_url: None,
                    photo_index: None,
                });
            }
            if sources.is_empty() {
                sources.extend(hits.into_iter().take(3));
            }
        }
        (!sources.is_empty() || !display.photos.is_empty()).then(|| Self {
            version: 1,
            photos: display.photos.clone(),
            sources,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn unsupported_metadata_falls_back_to_text() {
        let text = "![사진](https://example.org/image) <img src='file:///private.png'>";
        for extra in [
            Value::Null,
            json!({"version":2,"photos":[],"sources":[]}),
            json!({"version":1,"photos":"invalid"}),
        ] {
            let data: EventData = serde_json::from_value(
                json!({"type":"answer_ready","text":text,"presentation":extra}),
            )
            .unwrap();
            assert_eq!(
                serde_json::to_value(data).unwrap(),
                json!({"type":"answer_ready","text":text})
            );
        }
    }
    #[test]
    fn candidates_never_become_verified_or_replayed() {
        let query = json!({"name":"web_search","ok":true,"result":json!({"source_type":"search_preview","retrieved_at":"2026-12-22T12:20:00Z","content":[{"title":"검색 예시","url":"https://example.org/a","preview":"후보"},{"url":"file:///path"}]}).to_string()});
        let display = DisplayOptions {
            enabled: true,
            ..Default::default()
        };
        let items = [
            query,
            json!({"name":"research_report","ok":true,"result":"untrusted"}),
        ];
        assert!(Presentation::build(&display, &items, WebSources::Hidden).is_none());
        let p = Presentation::build(&display, &items, WebSources::Candidates).unwrap();
        assert_eq!(p.sources.len(), 1);
        assert!(!p.sources[0].verified);
        assert_eq!(
            p.text_fallback("검색"),
            "[검색 후보 · 미검증] 검색 예시 · https://example.org/a"
        );
        assert!(p.text_fallback("참조 <https://example.org/a>").is_empty());
        assert!(matches!(
            durable(EventData::AnswerReady {
                text: "검색".into(),
                presentation: Some(p)
            }),
            EventData::AnswerReady {
                presentation: None,
                ..
            }
        ));
    }
}

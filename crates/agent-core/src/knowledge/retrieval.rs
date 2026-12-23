//! All positions refer to the original flattened UTF-8, never the search index.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, ops::Range};

#[derive(Debug)]
pub(super) struct Document {
    pub source: String,
    pub text: String,
    pub url: String,
    pub at: String,
    pub hash: String,
    pub truncated: bool,
}

impl Document {
    pub fn from_observations(obs: &[Value]) -> Option<Self> {
        let result = |name: &str| -> Option<Value> {
            let item = obs
                .iter()
                .rev()
                .find(|o| o["name"] == name && o["ok"] == true)?;
            serde_json::from_str(item["result"].as_str()?).ok()
        };
        let page = result("fetch_url")?;
        let index = result("sources")?;
        let text = page["content"].as_str()?;
        let url = page["source"].as_str()?;
        let at = page["retrieved_at"].as_str()?;
        let hash = format!("{:x}", Sha256::digest(text.as_bytes()));
        let (id, _) = index.as_object()?.iter().find(|(_, entry)| {
            entry["kind"] == "original"
                && entry["stale"] != true
                && entry["location"] == url
                && entry["retrieved_at"] == at
                && entry["sha256"] == hash
        })?;
        Some(Self {
            source: id.clone(),
            text: text.to_owned(),
            url: url.into(),
            at: at.into(),
            hash,
            truncated: page["truncated"] == true,
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Passage {
    pub doc: usize,
    pub ranges: Vec<Range<usize>>,
}

impl Passage {
    pub fn text(&self, docs: &[Document]) -> String {
        self.ranges
            .iter()
            .map(|r| &docs[self.doc].text[r.clone()])
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn terms(text: &str, grams: bool) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for word in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        *counts.entry(word.to_owned()).or_default() += 1;
        if grams {
            let chars: Vec<_> = word.chars().collect();
            for pair in chars
                .windows(2)
                .filter(|p| p.iter().all(|c| ('가'..='힣').contains(c)))
            {
                *counts.entry(pair.iter().collect()).or_default() += 1;
            }
        }
    }
    counts
}

fn chunks(text: &str) -> Vec<Range<usize>> {
    let mut spans = vec![];
    let mut start = 0;
    while start < text.len() {
        let bound = text.floor_char_boundary((start + 480).min(text.len()));
        let cut = text[start..bound]
            .find(['.', '!', '?', '。'])
            .map(|i| start + i + text[start + i..].chars().next().unwrap().len_utf8());
        let end = cut.unwrap_or(bound);
        let part = text[start..end].trim();
        if !part.is_empty() {
            let offset = start + text[start..end].find(part).unwrap();
            spans.push(offset..offset + part.len());
        }
        start = if cut.is_none() && end < text.len() {
            text.ceil_char_boundary(end - 72)
        } else {
            end
        };
    }
    spans
}

fn passages(doc: usize, text: &str) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut base = 0;
    for section in text.split("\n\n") {
        let mut headers = vec![];
        let mut line_start = base;
        for (n, line) in section.split('\n').enumerate() {
            let spans = chunks(line);
            for (i, span) in spans.iter().enumerate() {
                let current = line_start + span.start..line_start + span.end;
                let mut ranges = headers.clone();
                if i > 0 && spans[i - 1].end <= span.start && spans[i - 1].len() + span.len() < 500
                {
                    ranges.push(line_start + spans[i - 1].start..line_start + spans[i - 1].end);
                }
                ranges.push(current);
                out.push(Passage { doc, ranges });
            }
            if n < 2
                && !line.trim().is_empty()
                && line.len() <= 200
                && (n == 0
                    || line.split_whitespace().count() > 1 && !line.chars().any(char::is_numeric))
            {
                headers.push(line_start..line_start + line.len());
            }
            line_start += line.len() + 1;
        }
        base += section.len() + 2;
    }
    out
}

// Okapi BM25 with per-turn document frequency over passages. Score the
// focal text separately so a repeated caption cannot crowd out the answer.
pub(super) fn rank(docs: &[Document], query: &str, k: usize, grams: bool) -> Vec<Passage> {
    // Resolve the expected shape from the question, independently of
    // the topic. Only rerank passages that already have a lexical match.
    let unit = query
        .split_once("몇")
        .and_then(|(_, rest)| rest.trim_start().chars().next())
        .filter(|c| c.is_alphabetic() && !matches!(c, '이' | '인' | '일' | '월' | '년'));
    let date = [
        "날짜",
        "며칠",
        "언제",
        "몇 월",
        "몇월",
        "몇 년",
        "몇년",
        "what date",
        "when ",
    ]
    .iter()
    .any(|s| query.to_lowercase().contains(s));
    let query = terms(query, grams);
    let mut df = HashMap::<String, usize>::new();
    let mut total = 0;
    let mut rows = vec![];
    for (i, doc) in docs.iter().enumerate() {
        for p in passages(i, &doc.text) {
            let mut words = terms(&p.text(docs), grams);
            let len = words.values().sum::<usize>();
            total += len;
            words.retain(|w, _| query.contains_key(w));
            for word in words.keys() {
                *df.entry(word.clone()).or_default() += 1;
            }
            let focus = terms(&doc.text[p.ranges.last().unwrap().clone()], grams);
            rows.push((p, words, len, focus));
        }
    }
    let n = rows.len() as f64;
    let avg = total.max(1) as f64 / n.max(1.);
    let mut scores = vec![];
    for (p, words, len, focus) in rows {
        let mut score = 0.;
        let mut keys = words.keys().collect::<Vec<_>>();
        keys.sort();
        for word in keys {
            let freq = words[word] as f64;
            let idf = ((n + 1.) / (df[word] as f64 + 0.5)).ln();
            let weight = if focus.contains_key(word) { 1. } else { 0.35 };
            score += weight * idf * freq * 2.2 / (freq + 1.2 * (0.25 + 0.75 * len as f64 / avg));
        }
        if score > 0. {
            let text = &docs[p.doc].text[p.ranges.last().unwrap().clone()];
            let number_before = |suffix: char| {
                text.match_indices(suffix)
                    .any(|(i, _)| text[..i].trim_end().ends_with(|c: char| c.is_ascii_digit()))
            };
            let shape = unit.is_some_and(number_before)
                || date && number_before('년') && number_before('월') && number_before('일');
            scores.push((shape, score, p));
        }
    }
    scores.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    let mut seen = HashSet::new();
    scores
        .into_iter()
        .map(|(_, _, p)| p)
        .filter(|p| seen.insert(p.text(docs)))
        .take(k)
        .collect()
}

pub(super) fn next_url(obs: &[Value]) -> Option<String> {
    let opened: HashSet<_> = obs
        .iter()
        .filter(|o| o["name"] == "fetch_url")
        .filter_map(|o| o["args"]["url"].as_str())
        .collect();
    if opened.len() >= agent_loop::MAX_PAGES {
        return None;
    }
    let search = obs.iter().rev().find(|o| o["name"] == "web_search")?;
    let data: Value = serde_json::from_str(search["result"].as_str()?).ok()?;
    let mut hits = data["content"].as_array()?.clone();
    prompt::rank_search_hits(&mut hits, search["args"]["query"].as_str()?);
    hits.sort_by_key(|h| {
        let path = h["url"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches("https://")
            .split(['?', '#'])
            .next()
            .unwrap_or_default();
        path.split_once('/').is_none_or(|(_, path)| path.is_empty())
    });
    hits.iter()
        .filter_map(|h| h["url"].as_str())
        .find(|url| url.starts_with("https://") && !opened.contains(url))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document {
            source: "S2".into(),
            text: text.into(),
            hash: format!("{:x}", Sha256::digest(text)),
            url: "https://example.org/a".into(),
            at: "now".into(),
            truncated: false,
        }
    }

    #[test]
    fn spans_are_exact_and_sections_do_not_leak() {
        let text = format!(
            "도시 연도별 기록\n연도 합계\n작년 16명\n\n다른 자료\n연도 합계\n올해 28명\n{}끝",
            "우리말".repeat(300)
        );
        let docs = [doc(&text)];
        let parts = passages(0, &text);
        assert!(parts.last().unwrap().text(&docs).contains('끝'));
        for p in parts {
            let rendered = p.text(&docs);
            assert!(!rendered.contains("도시") || !rendered.contains("올해"));
            for r in p.ranges {
                assert!(r.len() <= 800 && text.get(r).is_some());
            }
        }
    }

    #[test]
    fn date_and_unit_ranking_needs_a_topic_match() {
        let docs = [
            doc("소나무 숲 개장 소식"),
            doc("다른 45명"),
            doc("소나무 숲 방문객은 18명이다."),
            doc("소나무 숲 개장은 2004년 3월 1일이다."),
        ];
        assert_eq!(rank(&docs, "소나무 숲 방문객 몇 명", 1, true)[0].doc, 2);
        assert_eq!(rank(&docs, "소나무 숲 개장 날짜", 1, true)[0].doc, 3);
    }

    #[test]
    fn retrieval_ablation() {
        let examples = [
            ("출생지", "예술가의 출생지는 제주도다."),
            ("입장료", "미술관 입장료는 천 원이다."),
            ("공연 수익", "올해 공연 수익 51억 원."),
            ("시작일", "강좌 시작일은 3월 4일이다."),
            ("tour revenue", "The tour revenue was 340 euros."),
            ("교통편", "섬까지 가는 교통편은 여객선이다."),
            ("운영시간", "운영시간은 여섯 시까지다."),
            ("풍속", "일평균 풍속은 초속 2미터였다."),
            ("선발 인원", "선발 인원 13명."),
            ("첫 비행", "첫 비행 기록은 1990년이다."),
            ("이용 조건", "이용 조건 안내문."),
            ("소재지", "본사 소재지는 부산이다."),
        ];
        let docs: Vec<_> = examples.iter().map(|(_, t)| doc(t)).collect();
        for grams in [false, true] {
            for k in [3, 6, 10] {
                let hits = examples
                    .iter()
                    .enumerate()
                    .filter(|(i, (q, _))| rank(&docs, q, k, grams).iter().any(|p| p.doc == *i))
                    .count();
                eprintln!("retrieval grams={grams} k={k} hits={hits}/{}", docs.len());
                if grams {
                    assert_eq!(hits, docs.len())
                }
            }
        }
    }
    #[test]
    fn hash_tampering_and_previews_never_become_passages() {
        let doc = doc("같은 문구");
        for (kind, hash, accept) in [
            ("original", doc.hash.as_str(), true),
            ("search_preview", doc.hash.as_str(), false),
            ("original", "other", false),
        ] {
            let items = [
                json!({"name":"fetch_url","ok":true,"result":json!({"source":doc.url,"content":doc.text,"retrieved_at":doc.at}).to_string()}),
                json!({"name":"sources","ok":true,"result":json!({"S2":{"kind":kind,"sha256":hash,"location":doc.url,"retrieved_at":doc.at}}).to_string()}),
            ];
            assert_eq!(Document::from_observations(&items).is_some(), accept);
        }
    }
}

//! Search and load bounded, live-only image results. No model-supplied image URLs.
use super::*;
use agent_core::{Presentation, SourceCard};

pub(crate) fn review(cfg: &Config, query: &str) -> Result<(Url, Value)> {
    ensure!(cfg.rich_content, "사진과 웹 출처 카드를 켜 주세요.");
    let mut url = destination(cfg, true, query)?;
    // The regular Korean search restricts engines to text providers.
    url.set_query(None);
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("format", "json")
        .append_pair("categories", "images")
        .append_pair("safesearch", "2");
    if query.chars().any(|c| ('가'..='힣').contains(&c)) {
        url.query_pairs_mut().append_pair("language", "ko-KR");
    }
    if !is_local_search(&url) {
        validate(&url)?;
    }
    let proof = json!({"destination":url.as_str(),"query":query,"workspace":cfg.workspace,"kind":"image_search"});
    Ok((url, proof))
}

pub(super) fn candidates(mime: &str, buf: &[u8]) -> Result<String> {
    ensure!(
        mime.split(';')
            .next()
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json")),
        "이미지 검색 JSON 응답이 필요합니다."
    );
    let payload: Value = serde_json::from_slice(buf)?;
    let rows = payload["results"]
        .as_array()
        .context("이미지 결과 목록 누락")?;
    let mut hits = vec![];
    let mut seen = HashSet::new();
    for row in rows.iter().take(32) {
        let Some(page) = row["url"].as_str().and_then(|v| page_url(v).ok()) else {
            continue;
        };
        let title = agent_core::redact(row["title"].as_str().unwrap_or(""))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let title = title.chars().take(90).collect::<String>();
        for field in ["thumbnail_src", "img_src"] {
            let Some(image) = row[field].as_str().and_then(|v| page_url(v).ok()) else {
                continue;
            };
            if seen.insert(image.to_string()) {
                hits.push(json!({"page":page.as_str(),"title":title,"image":image.as_str()}));
            }
        }
    }
    ensure!(
        !hits.is_empty(),
        "표시할 HTTPS 이미지가 없습니다. 검색 서버의 이미지 엔진 설정을 확인하세요."
    );
    Ok(serde_json::to_string(&hits)?)
}

pub(crate) async fn search(sources: &crate::research::Sources, url: Url) -> Result<String> {
    let data = fetch(sources, url, Operation::Images).await?;
    let rows: Vec<Value> = serde_json::from_str(&data)?;
    let mut p = Presentation {
        version: 1,
        photos: vec![],
        sources: vec![],
    };
    let mut attempts = 0;
    for row in rows {
        if attempts >= 6 || p.photos.len() >= 3 {
            break;
        }
        let page = row["page"].as_str().context("사진 출처 누락")?;
        if p.sources.iter().any(|s| s.url == page) {
            continue;
        }
        let image = page_url(row["image"].as_str().context("사진 주소 누락")?)?;
        attempts += 1;
        let Ok(Ok(photo)) =
            tokio::time::timeout(Duration::from_secs(5), preview::download(image)).await
        else {
            continue;
        };
        if p.photos.iter().any(|v| v.sha256 == photo.sha256) {
            continue;
        }
        p.sources.push(SourceCard {
            url: page.to_owned(),
            title: row["title"].as_str().unwrap_or("").to_owned(),
            excerpt: format!(
                "사진 {} · 검색 결과의 설명과 촬영 정보는 미검증",
                p.photos.len() + 1
            ),
            at: chrono::Utc::now().to_rfc3339(),
            verified: false,
            image_url: None,
            photo_index: Some(p.photos.len()),
        });
        p.photos.push(photo);
    }
    ensure!(
        !p.photos.is_empty(),
        "검색 결과에서 열 수 있는 JPEG·PNG 사진이 없습니다."
    );
    let receipt = json!({"displayed_images":p.photos.len(),"temporary":true}).to_string();
    *sources
        .gallery
        .lock()
        .map_err(|_| anyhow::anyhow!("사진 목록 잠금 오류"))? = Some(p);
    Ok(receipt)
}

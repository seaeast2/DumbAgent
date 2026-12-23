//! Optional live source art. The renderer never interprets a model-supplied URL.
use super::*;
use agent_core::{Photo, SourceCard};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const MAX_IMAGE: usize = 4 * 1024 * 1024;

pub(super) fn metadata(page: &Url, html: &str) -> Option<String> {
    let tree = Html::parse_document(html);
    for (selector, attr) in [
        (
            r#"head meta[property="og:image:secure_url"], head meta[property="og:image"], head meta[property="og:image:url"]"#,
            "content",
        ),
        (
            r#"head meta[name="twitter:image"], head meta[property="twitter:image"], head meta[name="twitter:image:src"]"#,
            "content",
        ),
        (r#"head link[rel="image_src"]"#, "href"),
        (
            r#"main img[itemprop="image"], article img[itemprop="image"]"#,
            "src",
        ),
    ] {
        let selector = Selector::parse(selector).ok()?;
        for el in tree.select(&selector).take(8) {
            let Some(raw) = el
                .value()
                .attr(attr)
                .map(str::trim)
                .filter(|v| !v.is_empty() && v.len() <= 2048)
            else {
                continue;
            };
            let Ok(url) = page.join(raw) else { continue };
            if url.as_str().len() <= 2048 && url != *page && validate(&url).is_ok() {
                return Some(url.into());
            }
        }
    }
    None
}

impl Config {
    pub async fn source_photo(&self, card: &SourceCard) -> Result<Photo> {
        ensure!(
            self.web && self.rich_content && self.web_images,
            "웹 대표 이미지 표시가 꺼져 있습니다"
        );
        let url = Url::parse(card.image_url.as_deref().context("대표 이미지 없음")?)?;
        tokio::time::timeout(Duration::from_secs(6), download(url)).await?
    }
}

pub(super) async fn download(url: Url) -> Result<Photo> {
    let client = public_client(&url).await?;
    let request = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "image/jpeg, image/png");
    #[cfg(test)]
    let mut response = transport::send(request.build()?)?;
    #[cfg(not(test))]
    let mut response = request.send().await.map_err(reqwest::Error::without_url)?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "대표 이미지 조회 실패"
    );
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let (ext, format) = match kind.as_str() {
        "image/jpeg" => ("jpg", image::ImageFormat::Jpeg),
        "image/png" => ("png", image::ImageFormat::Png),
        _ => anyhow::bail!("지원하지 않는 이미지 형식"),
    };
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= MAX_IMAGE as u64),
        "대표 이미지 용량 초과"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        ensure!(
            bytes.len() + chunk.len() <= MAX_IMAGE,
            "대표 이미지 용량 초과"
        );
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || {
        ensure!(image::guess_format(&bytes)? == format, "이미지 형식 불일치");
        crate::photos::decode(&bytes, 1)?;
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        Ok(Photo {
            name: format!("{}-{}.{ext}", host(&url)?, &sha256[..8]),
            sha256,
            persist: false,
            bytes: Some(Arc::new(bytes)),
        })
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_private_urls_tokens_and_arbitrary_body_images() {
        let page = Url::parse("https://music.example.org/album/").unwrap();
        for url in [
            "http://site.example/1",
            "https://127.0.0.1/i",
            "https://user@site.example/i",
            "/i?token=secret",
            "data:image/png;base64,a",
            "https://x.local/a",
        ] {
            let html =
                format!(r#"<meta property="og:image" content="{url}"><img src="/tracking.png">"#);
            assert_eq!(metadata(&page, &html), None, "{url}");
        }
        assert_eq!(
            metadata(&page, r#"<meta name="twitter:image" content="album.png">"#).as_deref(),
            Some("https://music.example.org/album/album.png")
        );
    }
}

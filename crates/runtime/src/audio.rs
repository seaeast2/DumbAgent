//! Chunk ordinary PCM WAV in memory, never write audio or transcript files.
use crate::research::timing;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const WINDOW: usize = 300;
const OVERLAP: usize = 2;
struct Pcm<'a> {
    format: &'a [u8],
    samples: &'a [u8],
    bytes_per_second: usize,
}
fn pcm(data: &[u8]) -> Result<Option<Pcm<'_>>> {
    if !data.starts_with(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return Ok(None);
    }
    let mut chunks = &data[12..];
    let mut fmt = None;
    let mut samples = None;
    while !chunks.is_empty() {
        let head = chunks.get(..8).context("WAV 헤더 손상")?;
        let len = u32::from_le_bytes(head[4..].try_into()?) as usize;
        let bytes = chunks.get(8..8 + len).context("WAV 길이 오류")?;
        match &head[..4] {
            b"fmt " => ensure!(fmt.replace(bytes).is_none(), "중복 WAV 형식"),
            b"data" => ensure!(samples.replace(bytes).is_none(), "중복 WAV 데이터"),
            _ => {}
        }
        chunks = chunks.get(8 + len + len % 2..).context("WAV 패딩 누락")?;
    }
    let fmt = fmt
        .context("WAV 형식 누락")?
        .get(..16)
        .context("WAV 형식 오류")?;
    if fmt[..2] != [1, 0] {
        return Ok(None);
    }
    let rate = u32::from_le_bytes(fmt[4..8].try_into()?) as usize;
    let channels = u16::from_le_bytes(fmt[2..4].try_into()?) as usize;
    let bits = u16::from_le_bytes(fmt[14..].try_into()?) as usize;
    let stride = channels * bits / 8;
    let samples = samples.context("WAV 데이터 누락")?;
    ensure!(
        (8000..=192000).contains(&rate)
            && (1..=8).contains(&channels)
            && matches!(bits, 8 | 16 | 24 | 32)
            && stride == u16::from_le_bytes(fmt[12..14].try_into()?) as usize
            && stride * rate == u32::from_le_bytes(fmt[8..12].try_into()?) as usize
            && !samples.is_empty()
            && samples.len().is_multiple_of(stride),
        "잘못된 PCM 형식"
    );
    Ok(Some(Pcm {
        format: fmt,
        samples,
        bytes_per_second: stride * rate,
    }))
}

fn wave(fmt: &[u8], bytes: &[u8]) -> Vec<u8> {
    let mut part = Vec::with_capacity(45 + bytes.len());
    let len = bytes.len() as u32;
    part.extend_from_slice(b"RIFF");
    part.extend_from_slice(&(36 + len + len % 2).to_le_bytes());
    part.extend_from_slice(b"WAVEfmt ");
    part.extend_from_slice(&16u32.to_le_bytes());
    part.extend_from_slice(fmt);
    part.extend_from_slice(b"data");
    part.extend_from_slice(&len.to_le_bytes());
    part.extend_from_slice(bytes);
    if len % 2 == 1 {
        part.push(0);
    }
    part
}

pub(crate) async fn transcribe<F: Future<Output = Result<String>>>(
    bytes: Vec<u8>,
    cancel: &CancellationToken,
    mut upload: impl FnMut(Vec<u8>) -> F,
) -> Result<Value> {
    ensure!(!cancel.is_cancelled(), "전사 취소");
    let Some(track) = pcm(&bytes)?.filter(|wav| wav.samples.len() > WINDOW * wav.bytes_per_second)
    else {
        let mut result: Value = serde_json::from_str(&upload(bytes).await?)?;
        ensure!(!cancel.is_cancelled(), "전사 취소");
        if let Some(segments) = result["segments"].as_array_mut() {
            for part in segments {
                // Check both representations before normalizing either.
                let start = timing(part, "start")?;
                let end = timing(part, "end")?;
                ensure!(start < end, "잘못된 전사 시간 구간");
                part["start_ms"] = json!(start);
                part["end_ms"] = json!(end);
            }
        }
        return Ok(result);
    };
    let mut timeline = Vec::<(u64, u64, String)>::new();
    let mut chunks = 0;
    let mut text_size = 0;
    let bps = track.bytes_per_second;
    for offset in (0..track.samples.len()).step_by((WINDOW - OVERLAP) * bps) {
        ensure!(!cancel.is_cancelled(), "전사 취소");
        let end = (offset + WINDOW * bps).min(track.samples.len());
        let start_ms = (offset / bps * 1000) as u64;
        let duration = ((end - offset) * 1000).div_ceil(bps) as u64;
        let raw = upload(wave(track.format, &track.samples[offset..end])).await?;
        ensure!(!cancel.is_cancelled(), "전사 취소");
        let result: Value = serde_json::from_str(&raw)?;
        ensure!(
            result["error"].is_null() && result["success"] != false,
            "분할 전사 실패"
        );
        let records = result["segments"]
            .as_array()
            .context("구간 없는 전사 응답")?;
        ensure!(
            !records.is_empty() || result["text"].as_str().is_some_and(|s| s.trim().is_empty()),
            "구간 없는 전사 본문"
        );
        let older = timeline.len();
        for part in records {
            let a = timing(part, "start")?;
            let b = timing(part, "end")?;
            ensure!(a < b && b <= duration, "분할된 녹음 범위 밖의 시각");
            let (a, b) = (start_ms + a, start_ms + b);
            let text = part["text"].as_str().context("전사 본문 누락")?.trim();
            if text.is_empty() {
                continue;
            }
            if a < start_ms + (OVERLAP * 1000) as u64
                && let Some(old) = timeline[..older]
                    .iter_mut()
                    .rev()
                    .find(|(s, e, t)| *e > a && *s < b && t == text)
            {
                old.0 = old.0.min(a);
                old.1 = old.1.max(b);
                continue;
            }
            text_size += text.len();
            ensure!(
                timeline.len() < 20000 && text_size <= 1024 * 1024,
                "전사 분량 초과"
            );
            timeline.push((a, b, text.to_owned()));
        }
        chunks += 1;
        if end == track.samples.len() {
            break;
        }
    }
    timeline.sort_by_key(|r| r.0);
    let segments = timeline
        .iter()
        .map(|(s, e, t)| json!({"start_ms":s,"end_ms":e,"text":t}))
        .collect::<Vec<_>>();
    Ok(
        json!({"chunks":chunks,"segments":segments,"text":timeline.iter().map(|r|r.2.as_str()).collect::<Vec<_>>().join("\n")}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<u8> {
        wave(
            &[1, 0, 1, 0, 64, 31, 0, 0, 64, 31, 0, 0, 1, 0, 8, 0],
            &vec![128; 305 * 8000],
        )
    }
    #[tokio::test]
    async fn overlapping_wav_is_rebased_and_duplicate_decision_merged() -> Result<()> {
        let mut i = 0;
        let result=transcribe(sample(),&CancellationToken::new(),|data|{
            let seconds=pcm(&data).unwrap().unwrap().samples.len()/8000;
            assert_eq!(seconds,[300,7][i]);
            i+=1;
            std::future::ready(Ok(if i==1{
                json!({"segments":[{"start":298.5,"end":299.8,"text":"결정"}]})
            }else{
                json!({"segments":[{"start":0.5,"end":2,"text":"결정"},{"start":5,"end":6,"text":"결정"}]})
            }.to_string()))
        }).await?;
        assert_eq!(result["chunks"], 2);
        assert_eq!(result["text"], "결정\n결정");
        assert_eq!(result["segments"][0]["end_ms"], 300000);
        assert_eq!(result["segments"][1]["start_ms"], 303000);
        Ok(())
    }
    #[tokio::test]
    async fn short_clip_checks_seconds_and_milliseconds_before_normalizing() -> Result<()> {
        let sample = wave(
            &[1, 0, 1, 0, 64, 31, 0, 0, 64, 31, 0, 0, 1, 0, 8, 0],
            &[128; 8000],
        );
        let recognize = |segment: Value| {
            let response = json!({"segments":[segment]}).to_string();
            let bytes = sample.clone();
            async move {
                transcribe(bytes, &CancellationToken::new(), |_| {
                    std::future::ready(Ok(response.clone()))
                })
                .await
            }
        };
        let ok = recognize(json!({"start":0.1,"end_ms":910,"text":"예시"})).await?;
        assert_eq!(ok["segments"][0]["start_ms"], 100);
        for invalid in [
            json!({"start":0.1,"start_ms":0,"end":1.0}),
            json!({"start":0,"end_ms":100,"end":0.8}),
            json!({"start_ms":700,"end_ms":300}),
        ] {
            assert!(recognize(invalid).await.is_err());
        }
        Ok(())
    }
    #[tokio::test]
    async fn malformed_or_cancelled_audio_does_not_continue() {
        let mut bad = sample();
        bad.truncate(60);
        assert!(pcm(&bad).is_err());
        let stop = CancellationToken::new();
        let mut n = 0;
        let out = transcribe(sample(), &stop, |_| {
            n += 1;
            stop.cancel();
            std::future::ready(Ok(r#"{"text":"","segments":[]}"#.into()))
        })
        .await;
        assert!(out.is_err());
        assert_eq!(n, 1);
    }
}

//! Ubuntu audio transport. Child processes see PCM or plain text on stdin.
//! Closing the window or cancelling the job also closes its audio devices.
use super::Phase;
use crate::bridge::Update;
use anyhow::{Context, Result, ensure};
use std::{collections::VecDeque, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::mpsc,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const FRAME: usize = 640; // 20 ms at 16 kHz, signed 16-bit mono
const LIMIT: usize = 1500;

#[derive(Default)]
struct Detector {
    lead: VecDeque<u8>,
    audio: Vec<u8>,
    consecutive: usize,
    voiced: usize,
    quiet: usize,
    frames: usize,
}
impl Detector {
    fn feed(&mut self, frame: &[u8; FRAME]) -> bool {
        self.frames += 1;
        let energy = frame
            .chunks_exact(2)
            .map(|s| {
                let v = i64::from(i16::from_le_bytes([s[0], s[1]]));
                v * v
            })
            .sum::<i64>()
            / (FRAME / 2) as i64;
        let loud = energy >= 280 * 280;
        self.consecutive = if loud { self.consecutive + 1 } else { 0 };
        if self.audio.is_empty() {
            self.lead.extend(frame);
            while self.lead.len() > FRAME * 15 {
                self.lead.drain(..FRAME);
            }
            if self.consecutive >= 3 {
                self.audio.extend(self.lead.drain(..));
                self.voiced = 3;
            }
            return false;
        }
        self.audio.extend_from_slice(frame);
        if loud {
            self.quiet = 0;
            self.voiced += 1;
        } else {
            self.quiet += 1;
        }
        if self.quiet >= 40 && self.voiced < 10 {
            // A short click should not trigger a model call.
            self.voiced = 0;
            self.audio.clear();
            self.quiet = 0;
        }
        self.quiet >= 40 || self.audio.len() >= LIMIT * FRAME
    }

    fn finish(self) -> Result<Vec<u8>> {
        ensure!(
            self.voiced >= 10,
            "목소리가 감지되지 않았습니다. 마이크를 확인하고 다시 시도하세요."
        );
        ensure!(
            self.audio.len() < LIMIT * FRAME,
            "30초를 넘겨 전송하지 않았습니다. 문장을 짧게 나눠 주세요."
        );
        Ok(self.audio)
    }
}

fn pipewire(binary: &str, rate: &str) -> Command {
    let mut cmd = Command::new(binary);
    cmd.args([
        "--raw",
        "--channels=1",
        "--format=s16",
        "--rate",
        rate,
        "--latency=40ms",
        "-",
    ])
    .kill_on_drop(true)
    .stderr(Stdio::null());
    cmd
}
pub(super) async fn record(
    finish: CancellationToken,
    tx: &mpsc::Sender<Update>,
) -> Result<Vec<u8>> {
    let mut process = pipewire("/usr/bin/pw-record", "16000")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("PipeWire의 pw-record를 실행할 수 없습니다.")?;
    let mut input = process.stdout.take().unwrap();
    let mut detector = Detector::default();
    let mut frame = [0; FRAME];
    loop {
        tokio::select! {
            biased;
            _=finish.cancelled()=>break,
            data=timeout(Duration::from_secs(4),input.read_exact(&mut frame))=>{
                data.context("마이크 입력을 기다리다 시간이 초과됐습니다.")?.context("PipeWire 기본 마이크를 확인하세요.")?;
            }
        }
        if detector.feed(&frame) {
            break;
        }
        if detector.audio.is_empty() && detector.frames >= 600 {
            break;
        }
        if detector.frames % 10 == 1 {
            let _ = tx.try_send(Update::Voice(Phase::Listening(
                detector.frames / 50,
                !detector.audio.is_empty(),
            )));
        }
    }
    let _ = process.kill().await;
    detector.finish()
}

async fn synthesize(phrase: &str) -> Result<Vec<u8>> {
    let mut child = Command::new("/usr/bin/python3")
        .args(["-I", "-c", include_str!("synthesize.py")])
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("음성 합성에 필요한 Python 3를 찾을 수 없습니다.")?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(phrase.as_bytes())
        .await?;
    let mut pcm = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(4 * 1024 * 1024)
        .read_to_end(&mut pcm)
        .await?;
    ensure!(
        !pcm.is_empty() && pcm.len() < 4 * 1024 * 1024 && child.wait().await?.success(),
        "한국어 음성 합성에 실패했습니다. libespeak-ng1과 espeak-ng-data 설치를 확인하세요."
    );
    Ok(pcm)
}

async fn play(phrase: &str) -> Result<()> {
    let pcm = timeout(Duration::from_secs(8), synthesize(phrase)).await??;
    let mut player = pipewire("/usr/bin/pw-play", "22050")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context("PipeWire의 pw-play를 실행할 수 없습니다.")?;
    player
        .stdin
        .take()
        .unwrap()
        .write_all(&pcm)
        .await
        .context("오디오 출력을 확인하세요.")?;
    ensure!(
        player.wait().await?.success(),
        "PipeWire 재생에 실패했습니다."
    );
    Ok(())
}

// Split text incrementally. Do not speak the body a second time when the
// final event arrives or lose the tail if the delta channel dropped a chunk.
#[derive(Default)]
struct Sentences {
    prefix: String,
    pending: String,
    code: bool,
}

impl Sentences {
    fn split(&mut self, text: &str, done: bool) -> Vec<String> {
        self.pending.push_str(text);
        let mut output = Vec::new();
        loop {
            let mut boundary = None;
            let mut chars = self.pending.char_indices().peekable();
            let mut length = 0;
            while let Some((i, ch)) = chars.next() {
                length += 1;
                if ch == '\n'
                    || length >= 200
                    || (matches!(ch, '.' | '!' | '?' | '。' | '！' | '？')
                        && chars.peek().map_or(done, |(_, next)| next.is_whitespace()))
                {
                    boundary = Some(i + ch.len_utf8());
                    break;
                }
            }
            let Some(end) = boundary.or_else(|| done.then_some(self.pending.len())) else {
                break;
            };
            if end == 0 {
                break;
            }
            let raw: String = self.pending.drain(..end).collect();
            self.prefix.push_str(&raw);
            if raw.trim_start().starts_with("```") {
                self.code = !self.code;
                continue;
            }
            if self.code {
                continue;
            }
            let cleaned = raw
                .split_whitespace()
                .filter(|s| !s.contains("://"))
                .collect::<Vec<_>>()
                .join(" ")
                .replace(['*', '`', '#', '_', '\0'], "");
            if cleaned.chars().any(char::is_alphanumeric) {
                output.push(cleaned);
            }
        }
        output
    }
    fn finish(&mut self, text: &str) -> Vec<String> {
        self.pending.clear();
        let Some(rest) = text.strip_prefix(&self.prefix) else {
            return vec![];
        };
        self.split(rest, true)
    }
}

pub(crate) struct Speaker {
    sentences: Sentences,
    phrases: Option<mpsc::Sender<String>>,
    overflow: bool,
    worker: tokio::task::JoinHandle<Result<()>>,
    success: bool,
}

impl Speaker {
    pub fn start(tx: mpsc::Sender<Update>, cancel: CancellationToken) -> Self {
        let (phrases, mut queue) = mpsc::channel::<String>(64);
        let worker = tokio::spawn(async move {
            let mut started = false;
            loop {
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>return Ok(()),
                    part=queue.recv()=>{
                        let Some(phrase)=part else{break};
                        if !started{
                            tx.send(Update::Voice(Phase::Speaking)).await?;
                            started=true;
                        }
                        tokio::select!{
                            biased;
                            _=cancel.cancelled()=>return Ok(()),
                            result=timeout(Duration::from_secs(100),play(&phrase))=>result??,
                        }
                    }
                }
            }
            ensure!(started, "읽을 수 있는 문장이 없습니다.");
            Ok(())
        });
        Self {
            sentences: Sentences::default(),
            phrases: Some(phrases),
            overflow: false,
            worker,
            success: false,
        }
    }
    // Playback must never block text generation or cancel a long text answer.
    fn queue(&mut self, phrases: Vec<String>) {
        let Some(tx) = &self.phrases else { return };
        for part in phrases {
            if let Err(mpsc::error::TrySendError::Full(_)) = tx.try_send(part) {
                self.overflow = true;
                self.phrases.take();
                break;
            }
        }
    }
    pub fn delta(&mut self, chunk: &str) {
        if !self.success && self.phrases.is_some() {
            let parts = self.sentences.split(chunk, false);
            self.queue(parts);
        }
    }
    pub fn answer(&mut self, text: &str) {
        if !self.success && self.phrases.is_some() {
            let parts = self.sentences.finish(text);
            self.queue(parts);
        }
        self.success = true;
    }
    pub fn completed(&self) -> bool {
        self.success
    }
    pub fn abort(&mut self) {
        self.success = false;
        self.worker.abort();
    }
    pub async fn finish(mut self) -> Result<()> {
        if !self.success {
            return Ok(());
        }
        // Close the producer before awaiting the final playback.
        self.phrases.take();
        (&mut self.worker).await??;
        ensure!(!self.overflow, "답변이 길어 일부만 읽었습니다.");
        Ok(())
    }
}
impl Drop for Speaker {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_and_clicks_do_not_trigger_dictation() {
        let mut d = Detector::default();
        for i in 0..600 {
            assert!(!d.feed(&[if (50..54).contains(&i) { 30 } else { 0 }; FRAME]));
        }
        assert!(d.finish().is_err());
    }

    #[test]
    fn keep_leading_audio_and_end_after_quiet() {
        let mut d = Detector::default();
        for _ in 0..20 {
            assert!(!d.feed(&[0; FRAME]));
        }
        for _ in 0..10 {
            assert!(!d.feed(&[30; FRAME]));
        }
        for _ in 0..39 {
            assert!(!d.feed(&[0; FRAME]));
        }
        assert!(d.feed(&[0; FRAME]));
        let samples = d.finish().unwrap();
        assert_eq!(samples.len(), (12 + 10 + 40) * FRAME);
        assert_eq!(samples[12 * FRAME], 30);
    }

    #[test]
    fn never_auto_submit_a_truncated_recording() {
        let mut d = Detector::default();
        for _ in 1..LIMIT {
            assert!(!d.feed(&[30; FRAME]));
        }
        assert!(d.feed(&[30; FRAME]));
        assert!(d.finish().is_err());
    }

    #[test]
    fn speak_once_even_if_a_final_delta_is_missing() {
        let mut phrases = Sentences::default();
        assert!(phrases.split("값은 1.", false).is_empty());
        assert_eq!(phrases.split("25입니다. 다", false), ["값은 1.25입니다."]);
        let full = "값은 1.25입니다. 다음 문장";
        assert_eq!(phrases.finish(full), ["다음 문장"]);
        assert!(phrases.finish(full).is_empty());
    }

    #[test]
    fn skip_fenced_code_and_urls() {
        let mut phrases = Sentences::default();
        let text = "**앞**\n\x60\x60\x60sh\necho 1\n\x60\x60\x60\nhttps://example.org\n끝!";
        assert_eq!(phrases.finish(text), ["앞", "끝!"]);
    }

    #[tokio::test]
    #[ignore = "requires Ubuntu libespeak-ng1 and Korean voice data"]
    async fn korean_synthesis_produces_audio_without_opening_a_device() {
        let pcm = synthesize("안녕하세요.").await.unwrap();
        assert!(pcm.len() > 4410 && pcm.len().is_multiple_of(2));
        assert!(
            pcm.chunks_exact(2)
                .any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 1000)
        );
    }
}

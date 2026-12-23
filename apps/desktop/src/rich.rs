//! A renderer for host-supplied metadata only. Never load a URL or a path
//! found in a message. Only visible cells request pixels from the worker.
use crate::{Desktop, Pick, Request, theme::*};
use agent_core::{Event, EventData, Mode, Photo, Presentation};
use anyhow::{Context as _, Result, ensure};
use dumbagent_runtime::photos::{PhotoReader, decode};
use gpui::{
    ClipboardItem, Div, FocusHandle, Focusable, KeyDownEvent, PromptLevel, RenderImage, Window,
    canvas, div, img, prelude::*, px,
};
use std::{
    collections::VecDeque,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    seq: u64,
    index: usize,
    large: bool,
}
type Picture = Arc<RenderImage>;
pub(super) struct Gallery {
    pub files: Vec<PathBuf>,
    pub keep: bool,
    pub reader: Option<PhotoReader>,
    pub viewer: Option<(u64, usize)>,
    focus: FocusHandle,
    cache: VecDeque<(Key, Option<Picture>)>,
    retired: Vec<Picture>,
    loading: bool,
    pub generation: u64,
}
impl Gallery {
    pub fn new(cx: &mut Context<Desktop>) -> Self {
        Self {
            files: vec![],
            keep: false,
            reader: None,
            viewer: None,
            focus: cx.focus_handle(),
            cache: VecDeque::new(),
            retired: vec![],
            loading: false,
            generation: 0,
        }
    }
    pub fn loaded(&self, large: bool) -> usize {
        self.cache
            .iter()
            .filter(|(k, v)| k.large == large && v.is_some())
            .count()
    }
    pub fn clear_selection(&mut self) {
        self.files.clear();
        self.keep = false;
    }
    pub fn reset(&mut self) {
        self.clear_selection();
        self.viewer = None;
        self.generation += 1;
        self.retired
            .extend(self.cache.drain(..).filter_map(|(_, img)| img));
    }
    pub fn release(&mut self, window: &mut Window) {
        self.cache.retain(|(key, picture)| {
            if key.large && self.viewer != Some((key.seq, key.index)) {
                self.retired.extend(picture.clone());
                false
            } else {
                true
            }
        });
        for old in self.retired.drain(..) {
            let _ = window.drop_image(old);
        }
    }
}

pub fn supported(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
}

// Persisted photos are fetched by reference. Bound the live-only originals
// retained by a long conversation, independently of the texture cache.
pub fn trim(log: &mut [Event]) {
    let mut remaining = 32 * 1024 * 1024;
    for event in log.iter_mut().rev() {
        if let EventData::AnswerReady {
            presentation: Some(p),
            ..
        } = &mut event.data
        {
            for photo in &mut p.photos {
                if let Some(bytes) = &photo.bytes {
                    if photo.persist || bytes.len() > remaining {
                        photo.bytes = None;
                    } else {
                        remaining -= bytes.len();
                    }
                }
            }
        }
    }
}

pub(super) fn attach_source_photo(log: &mut [Event], seq: u64, url: &str, photo: Photo) {
    let Some(Event { data: EventData::AnswerReady { presentation: Some(p), .. }, .. }) =
        log.iter_mut().rev().find(|event| event.seq == seq) else { return };
    if p.photos.len() >= 8 { return; }
    let index = p.photos.len();
    for card in &mut p.sources {
        if card.image_url.as_deref() == Some(url) && card.photo_index.is_none() {
            card.photo_index = Some(index);
        }
    }
    if p.sources.iter().any(|c| c.photo_index == Some(index)) {
        p.photos.push(photo);
        trim(log);
    }
}

fn save(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let parent = path.parent().context("저장 폴더가 없습니다.")?;
    for part in parent.ancestors() {
        ensure!(
            part.symlink_metadata()?.is_dir(),
            "연결된 폴더에 저장할 수 없습니다."
        );
    }
    ensure!(
        image::ImageFormat::from_path(path)? == image::guess_format(data)?,
        "원래 사진 형식과 같은 확장자를 선택하세요."
    );
    let mut out = tempfile::NamedTempFile::new_in(parent)?;
    out.write_all(data)?;
    out.as_file().sync_all()?;
    if replace {
        ensure!(
            path.symlink_metadata()?.is_file(),
            "일반 파일만 교체할 수 있습니다."
        );
        out.persist(path)?;
    } else {
        out.persist_noclobber(path)?;
    }
    Ok(())
}

impl Desktop {
    pub fn choose_photos(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.config.rich_content || self.busy() {
            return;
        }
        if !(1..=8).contains(&files.len()) || !files.iter().all(|p| supported(&p.to_string_lossy()))
        {
            self.message = Some(("PNG·JPEG 사진을 한 번에 1~8장 선택하세요.".into(), true));
        } else {
            self.attachment = None;
            self.rich.files = files;
            self.rich.keep = false;
            self.message = None;
        }
        cx.notify();
    }

    pub fn photo_selection(&self, cx: &mut Context<Self>) -> Div {
        let names = self
            .rich
            .files
            .iter()
            .filter_map(|f| f.file_name())
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(", ");
        column()
            .gap(px(5.))
            .child(
                label(format!(
                    "모델 전송 없이 보기 · {}장 · {names}",
                    self.rich.files.len()
                ))
                .truncate(),
            )
            .child(
                row()
                    .child(
                        button(
                            "keep-images",
                            if self.rich.keep {
                                "✓ 대화와 백업에 보관"
                            } else {
                                "□ 대화와 백업에 보관"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.rich.keep = !this.rich.keep;
                            cx.notify();
                        })),
                    )
                    .child(primary("show-images", "사진 보기").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.show_selection(cx);
                        },
                    )))
                    .child(button("cancel-images", "취소").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.rich.clear_selection();
                            cx.notify();
                        },
                    ))),
            )
    }
    pub fn show_selection(&mut self, cx: &mut Context<Self>) {
        if !self.ready || self.busy() {
            return;
        }
        let request = Request::PhotoTurn {
            session: self.session.clone(),
            prompt: "선택한 사진 보기".into(),
            mode: Mode::Chat,
            files: self.rich.files.clone(),
            persist: self.rich.keep,
            gallery_only: true,
        };
        self.rich.clear_selection();
        self.request(request, "사진 확인 중", cx);
    }
    fn photos(&self, seq: u64) -> &[Photo] {
        self.log
            .iter()
            .find_map(|e| match &e.data {
                EventData::AnswerReady {
                    presentation: Some(p),
                    ..
                } if e.seq == seq => Some(p.photos.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }
    // Only persisted items occupy storage slots. A rejected sibling still
    // has a live error tile but never consumes a slot in the saved event.
    fn storage_index(&self, key: Key) -> usize {
        self.photos(key.seq)
            .iter()
            .take(key.index)
            .filter(|p| p.persist)
            .count()
    }
    fn load_photo(
        &mut self,
        key: Key,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rich.loading
            || self.rich.generation != generation
            || self.rich.cache.iter().any(|(k, _)| *k == key)
        {
            return;
        }
        let (Some(session), Some(reader), Some(photo)) = (
            self.session.clone(),
            self.rich.reader.clone(),
            self.photos(key.seq).get(key.index).cloned(),
        ) else {
            return;
        };
        let ordinal = self.storage_index(key);
        self.rich.loading = true;
        let task = cx.background_executor().spawn(async move {
            let bytes = reader.read(&session, key.seq, ordinal, &photo).ok()?;
            let mut rgba = decode(&bytes, if key.large { 1800 } else { 400 }).ok()?;
            for pixel in rgba.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new([image::Frame::new(rgba)])))
        });
        cx.spawn_in(window, async move |this, cx| {
            let picture = task.await;
            let _ = this.update_in(cx, move |this, window, cx| {
                let gallery = &mut this.rich;
                gallery.loading = false;
                if gallery.generation == generation {
                    if gallery.cache.len() >= 48
                        && let Some((_, Some(old))) = gallery.cache.pop_front()
                    {
                        let _ = window.drop_image(old);
                    }
                    gallery.cache.push_back((key, picture));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn picture(&self, key: Key, cx: &mut Context<Self>) -> Div {
        let frame = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded_md()
            .bg(rgb(RAIL));
        if let Some((_, picture)) = self.rich.cache.iter().find(|(k, _)| *k == key) {
            return match picture {
                Some(image) => frame.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Contain),
                ),
                None => frame.child(
                    column()
                        .gap(px(8.))
                        .child(label("사진을 열 수 없습니다."))
                        .child(
                            button(("reselect", key.seq as usize * 10 + key.index), "다시 선택")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.rich.viewer = None;
                                    this.pick(Pick::Photos, window, cx);
                                })),
                        ),
                ),
            };
        }
        let weak = cx.weak_entity();
        let generation = self.rich.generation;
        frame.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    if bounds.intersects(&window.content_mask().bounds) {
                        window.defer(cx, move |window, cx| {
                            let _ = weak
                                .update(cx, |app, cx| app.load_photo(key, generation, window, cx));
                        });
                    }
                },
            )
            .size_full(),
        )
    }

    pub fn rich_cards(&self, event: &Event, p: &Presentation, cx: &mut Context<Self>) -> Div {
        let seq = event.seq;
        let mut cards = column().mt(px(10.)).gap(px(8.));
        let mut tiles = row().flex_wrap();
        let mut has_tiles = false;
        for (index, photo) in p.photos.iter().enumerate() {
            if p.sources.iter().any(|c| c.photo_index == Some(index)) { continue; }
            has_tiles = true;
            let key = Key {
                seq,
                index,
                large: false,
            };
            let failed = matches!(
                self.rich.cache.iter().find(|(k, _)| *k == key),
                Some((_, None))
            );
            tiles = tiles.child(
                column()
                    .id(("photo", seq as usize * 10 + index))
                    .w(px(206.))
                    .gap(px(5.))
                    .p(px(5.))
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .when(!failed, |tile| {
                        tile.cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_photo(seq, index, window, cx);
                            }))
                    })
                    .child(div().h(px(134.)).child(self.picture(key, cx)))
                    .child(
                        label(format!(
                            "{} · {}",
                            if photo.persist { "보관" } else { "임시" },
                            photo.name
                        ))
                        .truncate(),
                    ),
            );
        }
        if has_tiles {
            cards = cards.child(tiles);
        }
        for (i, source) in p.sources.iter().enumerate() {
            let Ok(url) = url::Url::parse(&source.url) else {
                continue;
            };
            if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
                continue;
            }
            let Some(domain) = url.host_str() else {
                continue;
            };
            let address = url.to_string();
            let title = if source.title.is_empty() {
                domain.to_owned()
            } else {
                source.title.clone()
            };
            let (state, color) = if source.verified {
                ("원문 인용 확인", MINT)
            } else if source.photo_index.is_some() && source.image_url.is_none() {
                ("사진 검색 · 미검증", GOLD)
            } else {
                ("검색 후보 · 미검증", GOLD)
            };
            cards = cards.child(
                column()
                    .gap(px(5.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .p(px(12.))
                    .child(
                        row()
                            .child(label(state).text_color(rgb(color)))
                            .child(label(domain.to_owned()).flex_1().truncate())
                            .when(source.verified && self.config.knowledge_engine && url.scheme() == "https", |row| {
                                let link = address.clone();
                                row.child(button(("open-source", seq as usize * 10 + i), "원문 열기")
                                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&link))))
                            })
                            .child(
                                button(("copy-source", seq as usize * 10 + i), "주소 복사")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            address.clone(),
                                        ));
                                        this.message =
                                            Some(("출처 주소를 복사했습니다.".into(), false));
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(row().items_start().gap(px(12.))
                        .when_some(source.photo_index.filter(|&idx| p.photos.get(idx).is_some_and(|p| p.bytes.is_some())), |row, index| {
                            let key = Key {seq, index, large:false};
                            row.child(div().id(("source-photo", seq as usize * 10 + i))
                                .w(px(132.)).h(px(132.)).flex_shrink_0().cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| this.open_photo(seq,index,window,cx)))
                                .child(self.picture(key, cx)))
                        })
                        .child(column().flex_1().min_w(px(0.)).gap(px(5.))
                            .child(div().text_color(rgb(TEXT)).truncate().child(title))
                            .child(div().text_size(px(13.)).text_color(rgb(SUB)).child(source.excerpt.clone()))
                            .when_some(source.photo_index.and_then(|_| source.image_url.as_deref()).and_then(|u| url::Url::parse(u).ok()), |col, url| {
                                col.child(label(format!("대표 이미지 · {}", url.host_str().unwrap_or(""))).truncate())
                            })))
                    .child(label(format!("조회 · {}", source.at))),
            );
        }
        cards
    }

    fn navigate(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((seq, index)) = self.rich.viewer else {
            return;
        };
        let len = self.photos(seq).len();
        if delta == 0 || len == 0 {
            self.rich.viewer = None;
            window.focus(&self.composer.focus_handle(cx), cx);
        } else {
            self.rich.viewer = Some((
                seq,
                (index as isize + delta).rem_euclid(len as isize) as usize,
            ));
        }
        cx.notify();
    }
    pub fn open_photo(
        &mut self,
        seq: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || self.photos(seq).get(index).is_none() {
            return;
        }
        self.rich.viewer = Some((seq, index));
        window.focus(&self.rich.focus, cx);
        cx.notify();
    }
    pub fn photo_viewer(&self, cx: &mut Context<Self>) -> Div {
        let (seq, index) = self.rich.viewer.unwrap();
        let photos = self.photos(seq);
        let key = Key {
            seq,
            index,
            large: true,
        };
        let ready = matches!(
            self.rich.cache.iter().find(|(k, _)| *k == key),
            Some((_, Some(_)))
        );
        let title = photos
            .get(index)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        column()
            .size_full()
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .p(px(16.))
            .gap(px(12.))
            .track_focus(&self.rich.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.navigate(0, window, cx),
                    "left" => this.navigate(-1, window, cx),
                    "right" => this.navigate(1, window, cx),
                    _ => {}
                }
            }))
            .child(
                row()
                    .child(div().flex_1().truncate().child(format!(
                        "{} / {}    {}",
                        index + 1,
                        photos.len(),
                        title
                    )))
                    .when(photos.len() > 1, |r| {
                        r.child(
                            button("previous", "← 이전")
                                .on_click(cx.listener(|this, _, w, cx| this.navigate(-1, w, cx))),
                        )
                        .child(
                            button("next", "다음 →")
                                .on_click(cx.listener(|this, _, w, cx| this.navigate(1, w, cx))),
                        )
                    })
                    .when(ready, |r| {
                        r.child(primary("save-image", "원본 저장").on_click(
                            cx.listener(move |this, _, w, cx| this.save_photo(key, w, cx)),
                        ))
                    })
                    .child(
                        button("close-image", "닫기  Esc")
                            .on_click(cx.listener(|this, _, w, cx| this.navigate(0, w, cx))),
                    ),
            )
            .when_some(self.message.as_ref(), |view, (text, error)| {
                view.child(
                    label(text.clone())
                        .text_color(rgb(if *error { RED } else { MINT }))
                        .truncate(),
                )
            })
            .child(div().flex_1().min_h(px(0.)).child(self.picture(key, cx)))
    }

    fn save_photo(&self, key: Key, window: &Window, cx: &mut Context<Self>) {
        let (Some(session), Some(reader), Some(photo)) = (
            self.session.clone(),
            self.rich.reader.clone(),
            self.photos(key.seq).get(key.index).cloned(),
        ) else {
            return;
        };
        let ordinal = self.storage_index(key);
        let filename = Path::new(&photo.name)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("photo.png");
        let dialog = cx.prompt_for_new_path(&self.config.workspace, Some(filename));
        let generation = self.rich.generation;
        cx.spawn_in(window, async move |this, cx| {
            let path = match dialog.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(err)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.message = Some((err.to_string(), true));
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let replace = path.symlink_metadata().is_ok();
            if replace {
                let Ok(confirm) = this.update_in(cx, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "기존 사진을 덮어쓸까요?",
                        path.file_name().and_then(|name| name.to_str()),
                        &["취소", "덮어쓰기"],
                        cx,
                    )
                }) else {
                    return;
                };
                if !matches!(confirm.await, Ok(1)) {
                    return;
                }
            }
            let Ok(Some(task)) = this.update(cx, move |this, cx| {
                if this.rich.generation != generation
                    || this.rich.viewer != Some((key.seq, key.index))
                {
                    return None;
                }
                Some(cx.background_executor().spawn(async move {
                    let data = reader.read(&session, key.seq, ordinal, &photo)?;
                    save(&path, &data, replace)
                }))
            }) else {
                return;
            };
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.rich.generation == generation {
                    this.message = Some(match result {
                        Ok(()) => ("사진 원본을 저장했습니다.".into(), false),
                        Err(err) => (err.to_string(), true),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_preserves_encoding_without_implicit_overwrite() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("원본.png");
        let image = image::RgbImage::new(16, 8);
        let mut bytes = std::io::Cursor::new(vec![]);
        image.write_to(&mut bytes, image::ImageFormat::Png)?;
        let bytes = bytes.into_inner();
        save(&output, &bytes, false)?;
        assert_eq!(std::fs::read(&output)?, bytes);
        std::fs::write(&output, "previous")?;
        assert!(save(&output, &bytes, false).is_err());
        assert_eq!(std::fs::read(&output)?, b"previous");
        assert!(save(&output.with_extension("jpg"), &bytes, false).is_err());
        save(&output, &bytes, true)?;
        assert_eq!(std::fs::read(&output)?, bytes);
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        #[cfg(unix)]
        {
            let link = dir.path().join("linked.png");
            std::os::unix::fs::symlink(&output, &link)?;
            assert!(save(&link, &bytes, true).is_err());
        }
        Ok(())
    }
}

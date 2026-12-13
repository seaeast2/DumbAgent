//! GPUI input adapter. Keep the editable buffer in UTF-8. Only native text
//! services use UTF-16 offsets. A composition replaces its previous span.
use crate::theme::{BLUE, rgb};
use gpui::{
    Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, TextAlign, UTF16Selection, Window, WrappedLine, canvas, div, fill, point, prelude::*,
    px, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const LINE: f32 = 22.0;

#[derive(Default)]
struct Buffer {
    value: String,
    anchor: usize,
    caret: usize,
    composing: Option<Range<usize>>,
}

// Snap a position between surrogate halves to the beginning of the scalar.
fn byte_at(value: &str, units: usize) -> usize {
    let mut remaining = units;
    for (i, ch) in value.char_indices() {
        if remaining < ch.len_utf16() {
            return i;
        }
        remaining -= ch.len_utf16();
    }
    value.len()
}

fn bytes(value: &str, units: Range<usize>) -> Range<usize> {
    byte_at(value, units.start)..byte_at(value, units.end.max(units.start))
}

impl Buffer {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn native(&self, span: Range<usize>) -> Range<usize> {
        let start = self.value[..span.start].encode_utf16().count();
        start..start + self.value[span].encode_utf16().count()
    }

    fn edit(
        &mut self,
        units: Option<Range<usize>>,
        text: &str,
        mark: bool,
        cursor: Option<Range<usize>>,
    ) {
        let range = units
            .map(|r| bytes(&self.value, r))
            .or_else(|| self.composing.take())
            .unwrap_or_else(|| self.selection());
        let start = range.start;
        self.value.replace_range(range, text);
        self.composing = (mark && !text.is_empty()).then_some(start..start + text.len());
        let selection = cursor
            .map(|r| bytes(text, r))
            .unwrap_or(text.len()..text.len());
        self.anchor = start + selection.start;
        self.caret = start + selection.end;
    }

    fn adjacent(&self, left: bool) -> usize {
        let mut offsets = self.value.grapheme_indices(true).map(|(offset, _)| offset);
        if left {
            offsets.rfind(|offset| *offset < self.caret).unwrap_or(0)
        } else {
            offsets
                .find(|offset| *offset > self.caret)
                .unwrap_or(self.value.len())
        }
    }
}

#[derive(Default)]
struct Layout {
    lines: Vec<WrappedLine>,
    origin: Point<Pixels>,
}

impl Layout {
    fn position(&self, index: usize) -> Option<Point<Pixels>> {
        let mut origin = self.origin;
        let mut start = 0;
        for line in &self.lines {
            if index <= start + line.len() {
                return line
                    .position_for_index(index - start, px(LINE))
                    .map(|p| p + origin);
            }
            start += line.len() + 1;
            origin.y += line.size(px(LINE)).height;
        }
        None
    }

    fn index(&self, pos: Point<Pixels>) -> usize {
        let mut local = pos - self.origin;
        let mut start = 0;
        for line in &self.lines {
            let height = line.size(px(LINE)).height;
            if local.y < height {
                let offset = line
                    .closest_index_for_position(local, px(LINE))
                    .unwrap_or_else(|i| i);
                return start + offset;
            }
            start += line.len() + 1;
            local.y -= height;
        }
        start.saturating_sub(1)
    }
}

pub struct Submit;

pub struct Input {
    focus: FocusHandle,
    buffer: Buffer,
    layout: Layout,
    offset: Point<Pixels>,
    hint: &'static str,
    multiline: bool,
    dragging: bool,
    pub(crate) after_paint: Option<Box<dyn FnOnce()>>,
}

impl EventEmitter<Submit> for Input {}

impl Focusable for Input {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Input {
    pub fn new(text: String, hint: &'static str, multiline: bool, cx: &mut Context<Self>) -> Self {
        let mut buffer = Buffer::default();
        buffer.edit(None, &text, false, None);
        Self {
            focus: cx.focus_handle().tab_stop(true),
            buffer,
            layout: Layout::default(),
            offset: Point::default(),
            hint,
            multiline,
            dragging: false,
            after_paint: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.buffer.value
    }

    pub fn composing(&self) -> bool {
        self.buffer.composing.is_some()
    }

    pub fn set(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer = Buffer::default();
        self.offset = Point::default();
        self.replace_text_in_range(None, text, window, cx);
    }

    fn select(&mut self, to: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.buffer.caret = self.text().floor_char_boundary(to.min(self.text().len()));
        if !extend {
            self.buffer.anchor = self.buffer.caret;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing() {
            // If the IME left Enter for the view, commit the marked run.
            // Propagating it would let GPUI insert the key as replacement text.
            if event.keystroke.key == "enter" {
                self.unmark_text(window, cx);
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let range = self.buffer.selection();
        let ctrl = mods.control || mods.platform;
        let cursor = self.buffer.caret;
        match key {
            "a" if ctrl => {
                self.buffer.anchor = 0;
                self.select(self.text().len(), true, window, cx);
            }
            "c" | "x" if ctrl => {
                if !range.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text()[range].to_owned()));
                    if key == "x" {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            "v" if ctrl => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, window, cx);
                }
            }
            "left" | "right" => {
                let left = key == "left";
                let to = if !mods.shift && !range.is_empty() {
                    if left { range.start } else { range.end }
                } else {
                    self.buffer.adjacent(left)
                };
                self.select(to, mods.shift, window, cx);
            }
            "up" | "down" if self.multiline => {
                if let Some(mut p) = self.layout.position(cursor) {
                    p.y += px(if key == "up" { -LINE * 0.5 } else { LINE * 1.5 });
                    self.select(self.layout.index(p), mods.shift, window, cx);
                }
            }
            "home" | "end" => {
                let to = match (key, ctrl) {
                    ("home", true) => 0,
                    ("home", false) => self.text()[..cursor].rfind('\n').map_or(0, |i| i + 1),
                    (_, true) => self.text().len(),
                    _ => self.text()[cursor..]
                        .find('\n')
                        .map_or(self.text().len(), |i| i + cursor),
                };
                self.select(to, mods.shift, window, cx);
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.buffer.anchor = self.buffer.adjacent(key == "backspace");
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "enter" if self.multiline && mods.shift => {
                self.replace_text_in_range(None, "\n", window, cx);
            }
            "enter" if self.multiline => cx.emit(Submit),
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
        let focused = self.focus.is_focused(window);
        let style = window.text_style();
        let text = if self.text().is_empty() {
            self.hint
        } else {
            self.text()
        };
        let span = self
            .buffer
            .composing
            .clone()
            .unwrap_or_else(|| self.buffer.selection());
        let mut base = style.to_run(text.len());
        if self.text().is_empty() {
            base.color = rgb(0x858a94).into();
        }
        let runs = if !focused || span.is_empty() {
            vec![base]
        } else {
            let mut highlight = style.to_run(span.len());
            highlight.background_color = Some(rgb(0x324d6a).into());
            vec![
                style.to_run(span.start),
                highlight,
                style.to_run(text.len() - span.end),
            ]
        };
        let wrap = self
            .multiline
            .then(|| (bounds.size.width - px(2.)).max(px(1.)));
        let font = px(if self.multiline { 15. } else { 14. });
        let Ok(lines) =
            window
                .text_system()
                .shape_text(text.to_owned().into(), font, &runs, wrap, None)
        else {
            return;
        };
        self.layout.lines = lines.into_vec();
        self.layout.origin = bounds.origin;
        let caret = self
            .layout
            .position(self.buffer.caret)
            .unwrap_or(bounds.origin);
        let mut extent = Point::default();
        for line in &self.layout.lines {
            let measured = line.size(px(LINE));
            extent.x = measured.width.max(extent.x);
            extent.y += measured.height;
        }
        let keep_visible = |offset: Pixels, pos: Pixels, end: Pixels, limit: Pixels| {
            offset.min(pos).max(pos - end).min(limit).max(px(0.))
        };
        self.offset.x = keep_visible(
            self.offset.x,
            caret.x - bounds.left(),
            bounds.size.width - px(2.),
            extent.x + px(2.) - bounds.size.width,
        );
        self.offset.y = keep_visible(
            self.offset.y,
            caret.y - bounds.top(),
            bounds.size.height - px(LINE),
            extent.y - bounds.size.height,
        );
        self.layout.origin = bounds.origin - self.offset;
        let mut origin = self.layout.origin;
        for line in &self.layout.lines {
            let _ = line.paint_background(origin, px(LINE), TextAlign::Left, None, window, cx);
            let _ = line.paint(origin, px(LINE), TextAlign::Left, None, window, cx);
            origin.y += line.size(px(LINE)).height;
        }
        if focused && self.buffer.selection().is_empty() {
            let cursor = Bounds::new(
                caret - self.offset + point(px(0.), px(2.)),
                size(px(1.5), px(LINE - 4.)),
            );
            window.paint_quad(fill(cursor, rgb(0xa4c4ff)));
        }
        if let Some(callback) = self.after_paint.take() {
            callback();
        }
    }
}

impl Render for Input {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = cx.entity();
        div()
            .track_focus(&self.focus)
            .focus_visible(|s| s.border_b_1().border_color(rgb(BLUE)))
            .w_full()
            .h(px(if self.multiline { LINE * 3. } else { LINE }))
            .overflow_hidden()
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.dragging = true;
                    this.select(
                        this.layout.index(event.position),
                        event.modifiers.shift,
                        window,
                        cx,
                    );
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                    this.select(this.layout.index(event.position), true, window, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        input.update(cx, |field, cx| field.paint(bounds, window, cx));
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let span = bytes(self.text(), range);
        *adjusted = Some(self.buffer.native(span.clone()));
        Some(self.text()[span].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.native(self.buffer.selection()),
            reversed: self.buffer.caret < self.buffer.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let span = bytes(self.text(), range);
        self.buffer.anchor = span.start;
        self.select(span.end, true, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text().encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer.composing.clone().map(|r| self.buffer.native(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.composing = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = if self.multiline {
            text
        } else {
            text.replace('\n', " ")
        };
        self.buffer.edit(range, &text, false, None);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        cursor: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer.edit(range, text, true, cursor);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let span = bytes(self.text(), range);
        let origin = self.layout.position(span.start).unwrap_or(bounds.origin);
        let end = self.layout.position(span.end).unwrap_or(origin);
        Some(Bounds::new(
            origin,
            size((end.x - origin.x).max(px(1.)), end.y - origin.y + px(LINE)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self
            .text()
            .floor_char_boundary(self.layout.index(p).min(self.text().len()));
        Some(self.text()[..offset].encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composition_inside_mixed_text() {
        let mut buffer = Buffer::default();
        buffer.edit(None, "🙂 끝", false, None);
        buffer.edit(Some(2..2), "ㅎ", true, Some(1..1));
        buffer.edit(None, "하", true, Some(1..1));
        buffer.edit(None, "한", false, None);
        assert_eq!(buffer.value, "🙂한 끝");
        assert_eq!(buffer.native(buffer.selection()), 3..3);
        assert_eq!(buffer.composing, None);
        assert_eq!(bytes(&buffer.value, 1..2), 0..4);
    }

    #[test]
    fn grapheme_selection_does_not_split_emoji() {
        let mut buffer = Buffer::default();
        buffer.edit(None, "한글👩‍💻", false, None);
        buffer.caret = buffer.adjacent(true);
        assert_eq!(&buffer.value[buffer.selection()], "👩‍💻");
        buffer.edit(None, "!", false, None);
        assert_eq!(buffer.value, "한글!");
    }
}

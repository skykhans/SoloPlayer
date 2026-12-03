use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, ContentMask, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, ShapedLine, TextRun,
    UTF16Selection, rgba,
};

use super::*;

impl Player {
    pub(super) fn detect_clipboard_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.detect_clipboard_links
            || !window.is_window_active()
            || self.settings.is_some()
            || self.links.is_some()
            || self.torrent_picker.is_some()
            || self.clipboard_checked_at.elapsed() < Duration::from_millis(600)
        {
            return;
        }
        self.clipboard_checked_at = Instant::now();
        let link = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .and_then(|text| {
                let text = text.trim();
                let recognized = match Source::from_link(text)? {
                    Source::Remote(url) => {
                        let path = std::path::Path::new(url.path());
                        crate::library::is_audio_video(path)
                            || path.extension().is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("m3u8") || ext.eq_ignore_ascii_case("mpd")
                            })
                    }
                    Source::Torrent(..) | Source::Ed2k(_) => true,
                    Source::File(_) => false,
                };
                recognized.then(|| text.to_owned())
            });
        if link == self.last_clipboard_link {
            return;
        }
        self.last_clipboard_link = link.clone();
        if let Some(link) = link {
            self.open_links(window, cx);
            self.links.as_ref().unwrap().update(cx, |input, cx| {
                input.replace_text_in_range(None, &link, window, cx);
            });
        }
    }

    pub(super) fn open_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.is_none() {
            let input = cx.new(|cx| LinkInput::new(cx.focus_handle(), "粘贴媒体链接或磁力链接"));
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            self.links = Some(input);
        }
        self.links.as_ref().unwrap().read(cx).focus.focus(window);
        cx.notify();
    }

    fn close_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links = None;
        self.torrent_picker
            .as_ref()
            .map_or(&self.focus, |picker| &picker.focus)
            .focus(window);
        cx.notify();
    }

    fn remember_link(&mut self, text: String) {
        self.library.pasted_links.retain(|link| *link != text);
        self.library.pasted_links.insert(0, text);
        self.library.pasted_links.truncate(100);
        self.save_library();
    }

    fn paste_link(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let input = self.links.as_ref().unwrap();
        let text = input.update(cx, |input, cx| {
            let range = replace.then(|| 0..input.text.encode_utf16().count());
            input.focus.focus(window);
            input.replace_text_in_range(range, text.trim(), window, cx);
            input.text.trim().to_owned()
        });
        if Source::from_link(&text).is_some() {
            self.remember_link(text);
        }
    }

    fn play_typed_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.links.as_ref().unwrap();
        let text = input.read(cx).text.trim().to_owned();
        let Some(source) = Source::from_link(&text) else {
            input.update(cx, |input, cx| {
                input.invalid = true;
                cx.notify();
            });
            return;
        };
        self.play_link(text, source, window, cx);
    }

    fn play_link(
        &mut self,
        text: String,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_link(text);
        self.close_links(window, cx);
        let index = self.queue.add(source.clone());
        self.play_source(Some(index), source, true, window, cx);
    }

    pub(super) fn link_panel(
        &self,
        input: &Entity<LinkInput>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let field = input.read(cx);
        let invalid = field.invalid;
        let can_play = !field.text.trim().is_empty();
        div()
            .id("link-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(rgba(0x000000ad))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|player, _, window, cx| player.close_links(window, cx)),
            )
            .on_action(cx.listener(|player, _: &OpenLink, window, cx| {
                player.close_links(window, cx);
            }))
            .on_key_down(cx.listener(|player, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => player.close_links(window, cx),
                    "enter" if player.links.as_ref().unwrap().read(cx).marked.is_none() => {
                        player.play_typed_link(window, cx)
                    }
                    "v" if event.keystroke.modifiers.secondary() => {
                        player.paste_link(false, window, cx)
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .w(px(500.0))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(0x2f2f32))
                    .bg(rgb(0x202022))
                    .text_color(rgb(TEXT))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("打开链接"),
                            )
                            .child(
                                icon_button("close-links", Icon::Close, "关闭 · Esc", true)
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.close_links(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child("请输入您要播放的资源链接地址，支持 HTTP、HTTPS、BT 磁力链、eD2k 链接"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(input.clone())
                            .child(
                                button("paste-link", ButtonState::Default)
                                    .h(px(36.0))
                                    .px_3()
                                    .child("粘贴")
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.paste_link(true, window, cx)
                                    })),
                            ),
                    )
                    .when(invalid, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(rgb(ACCENT))
                                .child("请输入有效的 HTTP、HTTPS、BT v1 磁力或 eD2k 链接"),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .pt_1()
                            .child(
                                button("play-link", ButtonState::primary(can_play))
                                    .h(px(36.0))
                                    .px_6()
                                    .gap_1p5()
                                    .child(
                                        Icon::Play
                                            .element(if can_play { STAGE } else { MUTED })
                                            .size(px(14.0)),
                                    )
                                    .child("播放")
                                    .when(can_play, |this| {
                                        this.on_click(cx.listener(|player, _, window, cx| {
                                            player.play_typed_link(window, cx)
                                        }))
                                    }),
                            )
                            .child(
                                button("cancel-link", ButtonState::Default)
                                    .h(px(36.0))
                                    .px_6()
                                    .child("取消")
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.close_links(window, cx);
                                    })),
                            ),
                    )
                    .when(!self.library.pasted_links.is_empty(), |this| {
                        this.child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(rgb(0x2c2c30))
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child("最近粘贴"),
                                )
                                .child(
                                    div()
                                        .id("pasted-links")
                                        .min_h_0()
                                        .max_h(px(140.0))
                                        .overflow_y_scroll()
                                        .children(self.library.pasted_links.iter().enumerate().filter_map(
                                            |(index, text)| {
                                                let source = Source::from_link(text)?;
                                                let link = text.clone();
                                                Some(
                                                    div()
                                                        .id(("pasted-link", index))
                                                        .px_2p5()
                                                        .py_2()
                                                        .rounded_md()
                                                        .text_sm()
                                                        .cursor_pointer()
                                                        .hover(|style| style.bg(rgb(0x2a2a2e)))
                                                        .child(div().truncate().child(text.clone()))
                                                        .on_click(cx.listener(
                                                            move |player, _, window, cx| {
                                                                player.play_link(
                                                                    link.clone(),
                                                                    source.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                            },
                                        )),
                                ),
                        )
                    }),
            )
    }
}

pub(super) struct LinkInput {
    pub(super) focus: FocusHandle,
    pub(super) text: String,
    placeholder: &'static str,
    anchor: usize,
    caret: usize,
    marked: Option<Range<usize>>,
    layout: Option<(Bounds<Pixels>, ShapedLine)>,
    scroll: Pixels,
    invalid: bool,
    embedded: bool,
}

impl LinkInput {
    pub(super) fn new(focus: FocusHandle, placeholder: &'static str) -> Self {
        Self {
            focus,
            text: String::new(),
            placeholder,
            anchor: 0,
            caret: 0,
            marked: None,
            layout: None,
            scroll: px(0.0),
            invalid: false,
            embedded: false,
        }
    }

    pub(super) fn embedded(mut self) -> Self {
        self.embedded = true;
        self
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.text.is_empty() {
            self.replace(Some(0..self.text.encode_utf16().count()), "", cx);
        }
    }

    pub(super) fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace(None, text, cx);
    }

    pub(super) fn mark_invalid(&mut self, cx: &mut Context<Self>) {
        self.invalid = true;
        cx.notify();
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let range = range
            .map(|range| byte_range(&self.text, range))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        let text = text.replace(['\r', '\n'], " ");
        self.text.replace_range(range.clone(), &text);
        self.caret = range.start + text.len();
        self.anchor = self.caret;
        self.marked = None;
        self.layout = None;
        self.invalid = false;
        cx.notify();
        range.start..self.caret
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.marked.is_some() {
            return;
        }
        let selected = self.selection();
        let before = self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
        let after = self.text[self.caret..]
            .chars()
            .next()
            .map_or(self.caret, |ch| self.caret + ch.len_utf8());
        match (key.modifiers.secondary(), key.key.as_str()) {
            (true, "a") => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            (true, "c" | "x") => {
                if !selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text[selected].to_owned(),
                    ));
                    if key.key == "x" {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            (_, "left" | "right" | "home" | "end") => {
                self.caret = match key.key.as_str() {
                    "home" => 0,
                    "end" => self.text.len(),
                    "left" if !key.modifiers.shift && !selected.is_empty() => selected.start,
                    "right" if !key.modifiers.shift && !selected.is_empty() => selected.end,
                    "left" => before,
                    _ => after,
                };
                if !key.modifiers.shift {
                    self.anchor = self.caret;
                }
            }
            (_, "backspace" | "delete") => {
                if selected.is_empty() {
                    self.anchor = if key.key == "backspace" {
                        before
                    } else {
                        after
                    };
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    fn move_caret(&mut self, position: Point<Pixels>, extend: bool, cx: &mut Context<Self>) {
        self.caret = self.layout.as_ref().map_or(0, |(bounds, line)| {
            clamp_char_boundary(
                &self.text,
                line.closest_index_for_x(position.x - bounds.left()),
            )
        });
        if !extend {
            self.anchor = self.caret;
        }
        cx.notify();
    }
}

fn clamp_char_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn byte_range(text: &str, range: Range<usize>) -> Range<usize> {
    let byte_offset = |offset| {
        let mut units = 0;
        text.char_indices()
            .find_map(|(index, ch)| {
                let reached = units >= offset;
                units += ch.len_utf16();
                reached.then_some(index)
            })
            .unwrap_or(text.len())
    };
    let start = byte_offset(range.start.min(range.end));
    let end = byte_offset(range.start.max(range.end));
    start..end
}

impl EntityInputHandler for LinkInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = byte_range(&self.text, range);
        *adjusted = Some(self.utf16_range(range.clone()));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16_range(self.selection()),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|range| self.utf16_range(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replace(range, text, cx);
        if let Some(selected) = selected {
            let selected = byte_range(&self.text[range.clone()], selected);
            self.anchor = range.start + selected.start;
            self.caret = range.start + selected.end;
        }
        self.marked = (!range.is_empty()).then_some(range);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (bounds, line) = self.layout.as_ref()?;
        let range = byte_range(&self.text, range);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (bounds, line) = self.layout.as_ref()?;
        let index = clamp_char_boundary(&self.text, line.index_for_x(position.x - bounds.left())?);
        Some(self.text[..index].encode_utf16().count())
    }
}

impl LinkInput {
    fn utf16_range(&self, range: Range<usize>) -> Range<usize> {
        self.text[..range.start].encode_utf16().count()
            ..self.text[..range.end].encode_utf16().count()
    }
}

impl Render for LinkInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        div()
            .id("link-input")
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .when(!self.embedded, |this| {
                this.h(px(36.0))
                    .px_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if self.invalid { ACCENT } else { BORDER }))
                    .bg(rgb(STAGE))
            })
            .when(self.embedded, |this| this.h_full())
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|input, event: &MouseDownEvent, window, cx| {
                    input.focus.focus(window);
                    input.move_caret(event.position, event.modifiers.shift, cx);
                }),
            )
            .on_mouse_move(cx.listener(|input, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) && input.focus.is_focused(window)
                {
                    input.move_caret(event.position, true, cx);
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let input = entity.read(cx);
                        let empty = input.text.is_empty();
                        let text: SharedString = if empty {
                            input.placeholder.into()
                        } else {
                            input.text.clone().into()
                        };
                        let run = TextRun {
                            len: text.len(),
                            font: window.text_style().font(),
                            color: rgb(if empty { MUTED } else { TEXT }).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window
                            .text_system()
                            .shape_line(text, px(13.0), &[run], None);
                        let caret = line.x_for_index(input.caret);
                        let scroll = if empty {
                            px(0.0)
                        } else {
                            let width = (bounds.size.width - px(1.0)).max(px(0.0));
                            input
                                .scroll
                                .clamp(caret - width, caret)
                                .clamp(px(0.0), (line.width - width).max(px(0.0)))
                        };
                        let origin = point(bounds.left() - scroll, bounds.top());
                        let position = |index| origin.x + line.x_for_index(index);
                        let focus = input.focus.clone();
                        let selection = input.selection();
                        let focused = focus.is_focused(window);
                        let marked = input.marked.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            if focused && !selection.is_empty() {
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(position(selection.start), bounds.top()),
                                        point(position(selection.end), bounds.bottom()),
                                    ),
                                    rgb(SELECTED),
                                ));
                            }
                            line.paint(origin, bounds.size.height, window, cx)
                                .expect("paint link input");
                            if let Some(range) = marked {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(position(range.start), bounds.bottom() - px(1.0)),
                                        size(position(range.end) - position(range.start), px(1.0)),
                                    ),
                                    rgb(ACCENT),
                                ));
                            }
                            if focused && selection.is_empty() {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(origin.x + caret, bounds.top()),
                                        size(px(1.0), bounds.size.height),
                                    ),
                                    rgb(ACCENT),
                                ));
                            }
                        });
                        entity.update(cx, |input, _| {
                            input.scroll = scroll;
                            input.layout = Some((Bounds::new(origin, bounds.size), line));
                        });
                    },
                )
                .w_full()
                .h(px(20.0)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn byte_range_handles_reversed_utf16_ranges() {
        assert_eq!(byte_range("中文abc", 4..1), 3..8);
    }

    #[test]
    fn clamp_char_boundary_never_splits_multibyte_chars() {
        let text = "中文测试";
        assert_eq!(clamp_char_boundary(text, 0), 0);
        assert_eq!(clamp_char_boundary(text, 1), 0);
        assert_eq!(clamp_char_boundary(text, 2), 0);
        assert_eq!(clamp_char_boundary(text, 3), 3);
        assert_eq!(clamp_char_boundary(text, 4), 3);
        assert_eq!(clamp_char_boundary(text, 99), text.len());
    }
}

use gpui::{KeyDownEvent, ScrollHandle, rgba};
use tokio::sync::oneshot;

use super::*;

pub(super) struct FilePicker {
    pub(super) focus: FocusHandle,
    files: Vec<torrent::File>,
    selected: Option<usize>,
    select: oneshot::Sender<usize>,
    scroll: ScrollHandle,
}

impl FilePicker {
    pub(super) fn new(
        files: Vec<torrent::File>,
        select: oneshot::Sender<usize>,
        focus: FocusHandle,
    ) -> Self {
        Self {
            focus,
            files,
            selected: None,
            select,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Player {
    fn play_torrent_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selected) = self
            .torrent_picker
            .as_ref()
            .and_then(|picker| picker.selected)
        else {
            return;
        };
        let picker = self.torrent_picker.take().unwrap();
        let _ = picker.select.send(picker.files[selected].id);
        self.focus.focus(window);
        cx.notify();
    }

    fn cancel_torrent_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_media(window);
        cx.notify();
    }

    fn torrent_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "enter" => self.play_torrent_file(window, cx),
            "up" | "down" => {
                let picker = self.torrent_picker.as_mut().unwrap();
                let last = picker.files.len() - 1;
                let index = if event.keystroke.key == "up" {
                    picker
                        .selected
                        .map_or(last, |index| index.saturating_sub(1))
                } else {
                    picker.selected.map_or(0, |index| (index + 1).min(last))
                };
                picker.selected = Some(index);
                picker.scroll.scroll_to_item(index);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn torrent_file_panel(
        &self,
        picker: &FilePicker,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let can_play = picker.selected.is_some();
        div()
            .id("torrent-picker-overlay")
            .track_focus(&picker.focus)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(rgba(0x00000099))
            .on_key_down(cx.listener(Self::torrent_picker_key))
            .on_action(cx.listener(|player, _: &LeaveFullscreen, window, cx| {
                player.cancel_torrent_picker(window, cx);
            }))
            .on_action(cx.listener(|player, _: &Stop, window, cx| {
                player.cancel_torrent_picker(window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(600.0))
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(SURFACE))
                    .text_color(rgb(TEXT))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("选择要播放的文件"),
                    )
                    .child(
                        div()
                            .id("torrent-files")
                            .min_h_0()
                            .max_h(px(320.0))
                            .overflow_y_scroll()
                            .track_scroll(&picker.scroll)
                            .children(picker.files.iter().enumerate().map(|(index, file)| {
                                let name: SharedString = file.name.clone().into();
                                button(
                                    ("torrent-file", index),
                                    ButtonState::selected(picker.selected == Some(index)),
                                )
                                .justify_start()
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .tooltip(move |_, cx| cx.new(|_| Tooltip(name.clone())).into())
                                .on_click(cx.listener(
                                    move |player, _, window, cx| {
                                        let picker = player.torrent_picker.as_mut().unwrap();
                                        picker.selected = Some(index);
                                        picker.focus.focus(window);
                                        cx.notify();
                                    },
                                ))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_end()
                            .gap_2()
                            .child(
                                button("cancel-torrent-file", ButtonState::Default)
                                    .child("取消")
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.cancel_torrent_picker(window, cx)
                                    })),
                            )
                            .child(
                                button(
                                    "play-torrent-file",
                                    if can_play {
                                        ButtonState::Primary
                                    } else {
                                        ButtonState::Disabled
                                    },
                                )
                                .child("播放")
                                .when(can_play, |this| {
                                    this.on_click(cx.listener(|player, _, window, cx| {
                                        player.play_torrent_file(window, cx)
                                    }))
                                }),
                            ),
                    ),
            )
    }
}

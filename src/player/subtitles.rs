use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SubtitlePage {
    Tracks,
    Online,
    Speech,
}

impl Player {
    pub(super) fn toggle_subtitle_visibility(&mut self, cx: &mut Context<Self>) {
        let visible = !self.subtitle_visible;
        let Some(media) = &self.media else {
            return;
        };
        match media.show_subtitles(visible && !self.smart.live()) {
            Ok(()) => {
                self.subtitle_visible = visible;
                cx.notify();
            }
            Err(error) => self.subtitle_failed(error, cx),
        }
    }

    pub(super) fn subtitle_loading(&self) -> bool {
        matches!(self.subtitle_status, SubtitleStatus::Loading)
    }

    pub(super) fn subtitle_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let selected = self.subtitles.iter().find(|track| track.selected);
        let source = if self.smart.live() {
            "实时字幕"
        } else {
            selected.map_or("未选字幕轨", |track| track.label.as_str())
        };
        let has_subtitle = self.smart.live() || selected.is_some();
        let tabs = [
            (SubtitlePage::Tracks, "字幕轨"),
            (SubtitlePage::Online, "在线搜索"),
            (SubtitlePage::Speech, "语音识别"),
        ];
        let page = match self.subtitle_page {
            SubtitlePage::Tracks => self.subtitle_tracks(cx),
            SubtitlePage::Online => self.online_subtitle_panel(cx),
            SubtitlePage::Speech => self.smart_subtitle_panel(cx),
        };
        let status = match &self.subtitle_status {
            SubtitleStatus::Idle => None,
            SubtitleStatus::Loading => Some(("正在加载字幕", MUTED)),
            SubtitleStatus::Failed(error) => Some((error.as_str(), 0xffbc9a)),
        };
        div()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_1()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .flex_col()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("字幕"))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(source.to_owned()),
                            ),
                    )
                    .when(has_subtitle, |this| {
                        this.child(
                            button("subtitle-visibility", ButtonState::Default)
                                .h(px(30.0))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .gap_1()
                                .child(
                                    if self.subtitle_visible {
                                        Icon::SubtitlesOff
                                    } else {
                                        Icon::Subtitles
                                    }
                                    .element(TEXT)
                                    .size(px(16.0)),
                                )
                                .child(if self.subtitle_visible {
                                    "隐藏字幕"
                                } else {
                                    "显示字幕"
                                })
                                .on_click(cx.listener(|player, _, _, cx| {
                                    player.toggle_subtitle_visibility(cx)
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_1()
                    .p_1()
                    .rounded_md()
                    .bg(rgb(STAGE))
                    .children(tabs.into_iter().enumerate().map(|(index, (page, label))| {
                        button(
                            ("subtitle-page", index),
                            ButtonState::selected(self.subtitle_page == page),
                        )
                        .flex_1()
                        .h(px(28.0))
                        .px_0()
                        .child(label)
                        .on_click(cx.listener(move |player, _, _, cx| {
                            player.subtitle_page = page;
                            cx.notify();
                        }))
                    })),
            )
            .child(
                div()
                    .id("subtitle-page-content")
                    .flex_1()
                    .min_h_0()
                    .when(self.subtitle_page == SubtitlePage::Tracks, |this| {
                        this.flex().flex_col()
                    })
                    .when(self.subtitle_page != SubtitlePage::Tracks, |this| {
                        this.overflow_y_scroll()
                    })
                    .when_some(status, |this, (message, color)| {
                        this.child(
                            div()
                                .flex_none()
                                .pb_2()
                                .text_xs()
                                .text_color(rgb(color))
                                .child(message.to_owned()),
                        )
                    })
                    .child(page),
            )
    }

    fn subtitle_tracks(&self, cx: &mut Context<Self>) -> gpui::Div {
        let can_import =
            !self.subtitle_loading() && !self.smart.busy() && !self.online_subtitles.busy();
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id("subtitle-track-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(self.subtitles.is_empty(), |this| {
                                this.child(
                                    div()
                                        .py_2()
                                        .text_color(rgb(MUTED))
                                        .child("当前媒体没有字幕轨"),
                                )
                            })
                            .children(self.subtitles.iter().map(|track| {
                                let id = track.id;
                                let selected = track.selected && !self.smart.live();
                                button(
                                    ("subtitle-track", id as usize),
                                    if self.subtitle_loading() {
                                        ButtonState::Disabled
                                    } else {
                                        ButtonState::selected(selected)
                                    },
                                )
                                .w_full()
                                .h(px(32.0))
                                .justify_between()
                                .gap_2()
                                .child(div().min_w_0().truncate().child(track.label.clone()))
                                .when(selected, |this| {
                                    this.child(div().flex_none().text_xs().child("当前字幕轨"))
                                })
                                .when(
                                    !self.subtitle_loading(),
                                    |this| {
                                        this.on_click(cx.listener(move |player, _, _, cx| {
                                            player.select_subtitle(id, cx)
                                        }))
                                    },
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(
                        button("add-subtitle", can_import.into())
                            .h(px(32.0))
                            .gap_1()
                            .child(Icon::Folder.element(MUTED).size(px(16.0)))
                            .child("导入文件")
                            .when(can_import, |this| {
                                this.on_click(cx.listener(|player, _, window, cx| {
                                    player.pick(Picker::Subtitle, window, cx)
                                }))
                            }),
                    )
                    .child(
                        button("paste-subtitle", can_import.into())
                            .h(px(32.0))
                            .gap_1()
                            .child(Icon::Link.element(MUTED).size(px(16.0)))
                            .child("粘贴链接")
                            .when(can_import, |this| {
                                this.on_click(
                                    cx.listener(|player, _, _, cx| player.paste_subtitle(cx)),
                                )
                            }),
                    ),
            )
    }
}

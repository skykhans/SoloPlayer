use gpui::KeyDownEvent;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaybackMenu {
    Speed,
    Picture,
    Subtitles,
    Queue,
    Volume,
}

const PICTURE_RATIOS: [(AspectRatio, &str); 6] = [
    (AspectRatio::Original, "原始"),
    (AspectRatio::Fill, "铺满"),
    (AspectRatio::Wide, "16:9"),
    (AspectRatio::Standard, "4:3"),
    (AspectRatio::Square, "1:1"),
    (AspectRatio::Ultrawide, "21:9"),
];

impl Player {
    pub(super) fn close_playback_menu(&mut self, window: &mut Window) -> bool {
        if self.speed_input.take().is_some() {
            self.focus.focus(window);
        }
        self.playback_menu.take().is_some()
    }

    pub(super) fn toggle_playback_menu(
        &mut self,
        menu: PlaybackMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.playback_menu != Some(menu);
        self.close_playback_menu(window);
        if open {
            self.playback_menu = Some(menu);
        }
        cx.notify();
    }

    pub(super) fn playback_menu_button(
        &self,
        menu: PlaybackMenu,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let state = ButtonState::selected(self.playback_menu == Some(menu));
        let enabled = match menu {
            PlaybackMenu::Subtitles => self.playback.ready,
            PlaybackMenu::Queue => !self.queue.items.is_empty(),
            _ => true,
        };
        let state = if enabled {
            state
        } else {
            ButtonState::Disabled
        };
        let trigger = match menu {
            PlaybackMenu::Speed => button("speed", state).child(format!("{}×", self.library.speed)),
            PlaybackMenu::Picture => button("picture", state).child("画面 / 声音"),
            PlaybackMenu::Subtitles => button("subtitles", state).child("字幕"),
            PlaybackMenu::Queue => button("queue", state).child("选集"),
            PlaybackMenu::Volume => icon_button(
                "volume",
                if self.muted {
                    Icon::Muted
                } else {
                    Icon::Volume
                },
                "音量 · M 静音",
                state,
            ),
        };
        trigger.when(enabled, |this| {
            this.on_click(cx.listener(move |player, _, window, cx| {
                player.toggle_playback_menu(menu, window, cx);
            }))
        })
    }

    pub(super) fn render_playback_menu(
        &self,
        menu: PlaybackMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let height = self
            .stage_bounds
            .get()
            .size
            .height
            .min(window.viewport_size().height);
        let content = match menu {
            PlaybackMenu::Speed => self.speed_menu(cx).into_any_element(),
            PlaybackMenu::Picture => self.picture_menu(cx).into_any_element(),
            PlaybackMenu::Subtitles => self.subtitle_panel(cx).into_any_element(),
            PlaybackMenu::Queue => self.quick_queue(cx).into_any_element(),
            PlaybackMenu::Volume => div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(format!("{:.0}%", self.displayed_volume()))
                .child(self.slider(Slider::Volume, cx))
                .child(action_button(
                    "quick-mute",
                    if self.muted {
                        Icon::Muted
                    } else {
                        Icon::Volume
                    },
                    if self.muted { "取消静音" } else { "静音" },
                    Mute,
                    ButtonState::selected(self.muted),
                ))
                .into_any_element(),
        };
        div()
            .id("playback-menu")
            .absolute()
            .right_4()
            .bottom_full()
            .mb_2()
            .max_h((height - px(112.0)).max(px(168.0)))
            .w(px(match menu {
                PlaybackMenu::Speed => 184.0,
                PlaybackMenu::Volume => 68.0,
                _ => 356.0,
            }))
            .occlude()
            .overflow_y_scroll()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(gpui::rgba(0x202022f8))
            .text_sm()
            .p_2()
            .child(content)
    }

    fn speed_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when_some(self.speed_input.clone(), |this, input| {
                this.child(
                    div()
                        .key_context("HomeSearch")
                        .on_key_down(cx.listener(|player, event: &KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "enter" => player.apply_custom_speed(window, cx),
                                "escape" => {
                                    player.close_playback_menu(window);
                                    cx.notify();
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                        }))
                        .child(input),
                )
                .child(
                    button("apply-speed", ButtonState::Primary)
                        .child("应用倍速")
                        .on_click(cx.listener(|player, _, window, cx| {
                            player.apply_custom_speed(window, cx)
                        })),
                )
            })
            .when(self.speed_input.is_none(), |this| {
                this.child(
                    button("custom-speed", ButtonState::Default)
                        .justify_start()
                        .child("自定义倍速")
                        .on_click(cx.listener(|player, _, window, cx| {
                            let focus = cx.focus_handle();
                            let input = cx.new(|_| links::LinkInput::new(focus.clone(), "0.25–8"));
                            focus.focus(window);
                            player.speed_input = Some(input);
                            cx.notify();
                        })),
                )
                .children(SPEEDS.iter().copied().enumerate().map(|(index, speed)| {
                    button(
                        ("speed-choice", index),
                        ButtonState::selected(speed == self.library.speed),
                    )
                    .justify_start()
                    .child(format!("{speed}×"))
                    .on_click(cx.listener(move |player, _, window, cx| {
                        player.change_speed(speed, cx);
                        player.close_playback_menu(window);
                        cx.notify();
                    }))
                }))
            })
    }

    fn apply_custom_speed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.speed_input else {
            return;
        };
        let speed = input.read(cx).text.trim().parse::<f64>().ok();
        if let Some(speed) = speed.filter(|speed| (0.25..=8.0).contains(speed)) {
            self.change_speed(speed, cx);
            self.close_playback_menu(window);
            cx.notify();
        } else {
            input.update(cx, |input, cx| input.mark_invalid(cx));
        }
    }

    pub(super) fn set_aspect_ratio(
        &mut self,
        ratio: AspectRatio,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.aspect_ratio = ratio;
        if self.slide.is_none() {
            self.leave_actual_size(window, cx);
        }
        self.save_library();
        cx.notify();
    }

    fn picture_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let picture = self.picture();
        let video = self.playback.ready && self.playback.video && !self.album_art;
        let audio_tab = self.picture_audio_tab;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(
                        [(false, "画面"), (true, "声音")]
                            .into_iter()
                            .enumerate()
                            .map(|(index, (audio, label))| {
                                button(
                                    ("quick-adjustment-tab", index),
                                    ButtonState::selected(audio == audio_tab),
                                )
                                .child(label)
                                .on_click(cx.listener(
                                    move |player, _, _, cx| {
                                        player.picture_audio_tab = audio;
                                        cx.notify();
                                    },
                                ))
                            }),
                    )
                    .child(div().flex_1())
                    .child(action_button(
                        "full-settings",
                        Icon::Settings,
                        "完整设置",
                        OpenSettings,
                        true,
                    )),
            )
            .when(audio_tab, |this| this.child(self.audio_track_rows(cx)))
            .when(!audio_tab, |this| {
                this.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child("画面比例"))
                        .child(
                            button("reset-picture", ButtonState::Default)
                                .child("恢复默认")
                                .on_click(cx.listener(|player, _, window, cx| {
                                    player.change_picture(cx, |picture| {
                                        *picture = Picture::default()
                                    });
                                    player.set_aspect_ratio(AspectRatio::Original, window, cx);
                                })),
                        ),
                )
                .child(
                    div().flex().flex_wrap().gap_1().children(
                        PICTURE_RATIOS
                            .into_iter()
                            .enumerate()
                            .map(|(index, (ratio, label))| {
                                button(
                                    ("quick-aspect", index),
                                    ButtonState::selected(self.library.aspect_ratio == ratio),
                                )
                                .child(label)
                                .on_click(cx.listener(
                                    move |player, _, window, cx| {
                                        player.set_aspect_ratio(ratio, window, cx);
                                    },
                                ))
                            }),
                    ),
                )
                .when(video, |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(self.rotation_buttons())
                            .children(
                                [
                                    (true, "水平翻转", picture.flip_horizontal),
                                    (false, "垂直翻转", picture.flip_vertical),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(
                                    |(index, (horizontal, label, selected))| {
                                        button(
                                            ("picture-flip", index),
                                            ButtonState::selected(selected),
                                        )
                                        .child(label)
                                        .on_click(
                                            cx.listener(move |player, _, _, cx| {
                                                player.change_picture(cx, |picture| {
                                                    let flipped = if horizontal {
                                                        &mut picture.flip_horizontal
                                                    } else {
                                                        &mut picture.flip_vertical
                                                    };
                                                    *flipped = !*flipped;
                                                });
                                            }),
                                        )
                                    },
                                ),
                            ),
                    )
                    .children(
                        [
                            ("亮度", Slider::Brightness, picture.brightness),
                            ("对比度", Slider::Contrast, picture.contrast),
                            ("饱和度", Slider::Saturation, picture.saturation),
                        ]
                        .into_iter()
                        .map(|(label, slider, value)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(div().w(px(52.0)).child(label))
                                .child(self.slider(slider, cx).flex_1())
                                .child(div().w_8().text_right().child(value.to_string()))
                        }),
                    )
                    .child(
                        button("enhance-picture", ButtonState::selected(picture.enhanced))
                            .justify_start()
                            .child(if picture.enhanced {
                                "画质增强 · 开"
                            } else {
                                "画质增强 · 关"
                            })
                            .on_click(cx.listener(|player, _, _, cx| {
                                player.change_picture(cx, |picture| {
                                    picture.enhanced = !picture.enhanced
                                });
                            })),
                    )
                })
            })
    }

    pub(super) fn picture(&self) -> Picture {
        self.media
            .as_ref()
            .map_or_else(Picture::default, Media::picture)
    }

    pub(super) fn change_picture(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Picture),
    ) {
        if let Some(media) = &mut self.media {
            let mut picture = media.picture();
            change(&mut picture);
            if media.picture() != picture {
                self.error = media.set_picture(picture).err();
                self.request_preview();
                cx.notify();
            }
        }
    }
}

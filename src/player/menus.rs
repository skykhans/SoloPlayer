use gpui::{AvailableSpace, relative};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaybackMenu {
    Speed,
    Picture,
    Subtitles,
    Queue,
    Volume,
}

impl PlaybackMenu {
    fn button_popup_width(self) -> Option<Pixels> {
        match self {
            Self::Speed => Some(px(184.0)),
            Self::Volume => Some(px(68.0)),
            _ => None,
        }
    }
}

const PLAYBACK_MENU_GAP: Pixels = px(8.0);

const PICTURE_RATIOS: [(AspectRatio, &str); 5] = [
    (AspectRatio::Original, "原始"),
    (AspectRatio::Fill, "铺满"),
    (AspectRatio::Wide, "16:9"),
    (AspectRatio::Standard, "4:3"),
    (AspectRatio::Ultrawide, "21:9"),
];

impl Player {
    pub(super) fn close_playback_menu(&mut self, _window: &mut Window) -> bool {
        self.menu_close_task = None;
        self.menu_popup_hovered = false;
        self.menu_trigger_hovered = None;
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

    fn open_playback_menu(
        &mut self,
        menu: PlaybackMenu,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_close_task = None;
        if self.playback_menu != Some(menu) {
            self.menu_popup_hovered = false;
            self.playback_menu = Some(menu);
            cx.notify();
        }
    }

    pub(super) fn schedule_playback_menu_close(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.playback_menu.is_none() {
            return;
        }
        self.menu_close_task = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let _ = view.update_in(cx, |player, window, cx| {
                if player.menu_trigger_hovered.is_none()
                    && !player.menu_popup_hovered
                    && player.drag.is_none()
                    && player.dialog_open == 0
                    && player.close_playback_menu(window)
                {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn playback_menu_button(
        &self,
        menu: PlaybackMenu,
        timeline_top: &Rc<Cell<Pixels>>,
        window: &Window,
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
            PlaybackMenu::Picture => button("picture", state).child("画面"),
            PlaybackMenu::Subtitles => button("subtitles", state).child("字幕"),
            PlaybackMenu::Queue => button("queue", state).child("选集"),
            PlaybackMenu::Volume => icon_button(
                "volume",
                if self.muted {
                    Icon::Muted
                } else {
                    Icon::Volume
                },
                "音量",
                state,
            ),
        };
        let trigger = trigger.when(enabled, |this| {
            this.on_hover(cx.listener(move |player, hovered: &bool, window, cx| {
                if *hovered {
                    player.menu_trigger_hovered = Some(menu);
                    player.open_playback_menu(menu, window, cx);
                } else if player.menu_trigger_hovered == Some(menu) {
                    player.menu_trigger_hovered = None;
                    player.schedule_playback_menu_close(window, cx);
                }
            }))
            .on_click(cx.listener(move |player, _, window, cx| {
                if menu == PlaybackMenu::Volume {
                    player.mute(cx);
                } else {
                    player.open_playback_menu(menu, window, cx);
                }
            }))
        });
        if enabled && self.playback_menu == Some(menu) && menu.button_popup_width().is_some() {
            trigger.relative().child(
                div()
                    .absolute()
                    .top_0()
                    .left(relative(0.5))
                    .child(self.playback_popup(menu, timeline_top.clone(), window, cx)),
            )
        } else {
            trigger
        }
    }

    pub(super) fn right_aligned_playback_menu(
        &self,
        timeline_top: &Rc<Cell<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let menu = self
            .playback_menu
            .filter(|menu| menu.button_popup_width().is_none())?;
        Some(
            div()
                .absolute()
                .right_0()
                .top_0()
                .child(self.playback_popup(menu, timeline_top.clone(), window, cx)),
        )
    }

    fn playback_popup(
        &self,
        menu: PlaybackMenu,
        timeline_top: Rc<Cell<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let button_width = menu.button_popup_width();
        let viewport = window.viewport_size();
        let stage_width = viewport.width;
        let width = button_width.unwrap_or_else(|| px(356.0).min(stage_width - px(32.0)));
        let stage_height = self.stage_bounds.get().size.height.min(viewport.height);
        let menu_element = self.render_playback_menu(menu, width, cx);
        canvas(
            move |bounds, window, cx| {
                // The timeline stays above the controls, even when the buttons wrap.
                let bottom = timeline_top.get() - PLAYBACK_MENU_GAP;
                let max_height = (stage_height - px(92.0)).max(px(168.0)).min(bottom);
                let mut popup = menu_element
                    .max_h(max_height)
                    .when(menu == PlaybackMenu::Subtitles, |this| {
                        this.h(max_height.min(px(276.0)))
                    })
                    .into_any_element();
                let popup_size = popup.layout_as_root(AvailableSpace::min_size(), window, cx);
                let left = bounds.left()
                    - if button_width.is_some() {
                        width / 2.0
                    } else {
                        width
                    };
                let left = left.min(viewport.width - width).max(px(0.0));
                popup.prepaint_at(point(left.round(), bottom - popup_size.height), window, cx);
                popup
            },
            |_, mut popup, window, cx| popup.paint(window, cx),
        )
        .size_0()
    }

    fn render_playback_menu(
        &self,
        menu: PlaybackMenu,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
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
            .flex_none()
            .w(width)
            .occlude()
            .on_hover(cx.listener(|player, hovered: &bool, window, cx| {
                player.menu_popup_hovered = *hovered;
                if *hovered {
                    player.menu_close_task = None;
                } else {
                    player.schedule_playback_menu_close(window, cx);
                }
            }))
            .when(menu == PlaybackMenu::Subtitles, |this| {
                this.overflow_hidden()
            })
            .when(menu != PlaybackMenu::Subtitles, |this| {
                this.overflow_y_scroll()
            })
            .rounded_lg()
            .border_1()
            .border_color(gpui::rgba(0xffffff1a))
            .bg(gpui::rgba(0x141416b0))
            .text_color(rgb(TEXT))
            .font_weight(FontWeight::NORMAL)
            .text_sm()
            .p_3()
            .child(content)
    }

    fn speed_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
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
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(0x2a2a2e))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("画面"))
                    .child(
                        styled_button("reset-picture", ButtonState::Default)
                            .h(px(28.0))
                            .gap_1()
                            .child(Icon::Replay.element(TEXT).size(px(14.0)))
                            .child("恢复默认")
                            .on_click(cx.listener(|player, _, window, cx| {
                                player.change_picture(cx, |picture| *picture = Picture::default());
                                player.set_aspect_ratio(AspectRatio::Original, window, cx);
                                player.set_picture_zoom(1.0, cx);
                                player.set_window_scale(None, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(56.0)).text_sm().text_color(rgb(MUTED)).child("画面比例"))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .children(PICTURE_RATIOS.into_iter().enumerate().map(
                                |(index, (ratio, label))| {
                                    styled_button(
                                        ("quick-aspect", index),
                                        ButtonState::selected(self.library.aspect_ratio == ratio),
                                    )
                                    .flex_1()
                                    .h(px(28.0))
                                    .px_1()
                                    .text_xs()
                                    .child(label)
                                    .on_click(cx.listener(move |player, _, window, cx| {
                                        player.set_aspect_ratio(ratio, window, cx);
                                    }))
                                },
                            )),
                    ),
            )
            .when(video, |this| {
                this.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(56.0))
                                .pt_2()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child("画面旋转"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            styled_button("rotate-left", ButtonState::Default)
                                                .flex_1()
                                                .h(px(34.0))
                                                .gap_1p5()
                                                .child(Icon::RotateLeft.element(TEXT).size(px(15.0)))
                                                .child("向左旋转")
                                                .on_click(cx.listener(|player, _, window, cx| {
                                                    player.rotate(Some(-90), window, cx);
                                                })),
                                        )
                                        .child(
                                            styled_button("rotate-right", ButtonState::Default)
                                                .flex_1()
                                                .h(px(34.0))
                                                .gap_1p5()
                                                .child(
                                                    Icon::RotateRight.element(TEXT).size(px(15.0)),
                                                )
                                                .child("向右旋转")
                                                .on_click(cx.listener(|player, _, window, cx| {
                                                    player.rotate(Some(90), window, cx);
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            styled_button(
                                                "flip-horizontal",
                                                ButtonState::selected(picture.flip_horizontal),
                                            )
                                            .flex_1()
                                            .h(px(34.0))
                                            .gap_1p5()
                                            .child(
                                                Icon::FlipHorizontal.element(TEXT).size(px(15.0)),
                                            )
                                            .child("水平翻转")
                                            .on_click(cx.listener(|player, _, _, cx| {
                                                player.change_picture(cx, |picture| {
                                                    picture.flip_horizontal =
                                                        !picture.flip_horizontal;
                                                });
                                            })),
                                        )
                                        .child(
                                            styled_button(
                                                "flip-vertical",
                                                ButtonState::selected(picture.flip_vertical),
                                            )
                                            .flex_1()
                                            .h(px(34.0))
                                            .gap_1p5()
                                            .child(Icon::FlipVertical.element(TEXT).size(px(15.0)))
                                            .child("垂直翻转")
                                            .on_click(cx.listener(|player, _, _, cx| {
                                                player.change_picture(cx, |picture| {
                                                    picture.flip_vertical = !picture.flip_vertical;
                                                });
                                            })),
                                        ),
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
                            .child(div().w(px(56.0)).text_sm().text_color(rgb(MUTED)).child(label))
                            .child(self.slider(slider, cx).flex_1())
                            .child(
                                div()
                                    .w_7()
                                    .text_right()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child(value.to_string()),
                            )
                    }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().text_sm().text_color(rgb(TEXT)).child("画质增强"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child("提升色彩对比度，画面更鲜艳"),
                                ),
                        )
                        .child(
                            div()
                                .id("enhance-picture")
                                .w(px(38.0))
                                .h(px(22.0))
                                .rounded_full()
                                .p(px(3.0))
                                .flex()
                                .items_center()
                                .bg(if picture.enhanced {
                                    rgb(ACCENT).into()
                                } else {
                                    gpui::rgba(0xffffff24)
                                })
                                .when(picture.enhanced, |this| this.justify_end())
                                .cursor_pointer()
                                .on_click(cx.listener(|player, _, _, cx| {
                                    player.change_picture(cx, |picture| {
                                        picture.enhanced = !picture.enhanced
                                    });
                                }))
                                .child(div().size(px(16.0)).rounded_full().bg(rgb(0xffffff))),
                        ),
                )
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

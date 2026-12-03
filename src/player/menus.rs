use gpui::{AvailableSpace, KeyDownEvent, relative};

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
        self.menu_close_task = None;
        self.menu_popup_hovered = false;
        self.menu_trigger_hovered = None;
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

    fn open_playback_menu(
        &mut self,
        menu: PlaybackMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_close_task = None;
        if self.playback_menu != Some(menu) {
            if self.speed_input.take().is_some() {
                self.focus.focus(window);
            }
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
                    && player.speed_input.is_none()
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
                let max_height = (stage_height - px(134.0)).max(px(168.0)).min(bottom);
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
            .border_color(rgb(BORDER))
            .bg(gpui::rgba(0x202022f8))
            .text_color(rgb(TEXT))
            .font_weight(FontWeight::NORMAL)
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
                                "v" if event.keystroke.modifiers.secondary() => {
                                    if let Some(input) = &player.speed_input
                                        && let Some(text) =
                                            cx.read_from_clipboard().and_then(|item| item.text())
                                    {
                                        input.update(cx, |input, cx| input.insert(text.trim(), cx));
                                    }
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
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("画面比例"))
                    .child(
                        button("reset-picture", ButtonState::Default)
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
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(
                            button(
                                "window-scale-fit",
                                ButtonState::selected(!self.actual_size),
                            )
                            .child("适应")
                            .on_click(cx.listener(|player, _, window, cx| {
                                player.set_window_scale(None, window, cx);
                            })),
                        )
                        .children(
                            [(0.5_f32, "50%"), (1.0, "100%"), (2.0, "200%")]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (scale, label))| {
                                    button(
                                        ("window-scale", index),
                                        ButtonState::selected(
                                            self.actual_size && (scale - 1.0).abs() < f32::EPSILON,
                                        ),
                                    )
                                    .child(label)
                                    .on_click(cx.listener(
                                        move |player, _, window, cx| {
                                            player.set_window_scale(Some(scale), window, cx);
                                        },
                                    ))
                                }),
                        )
                        .child(
                            button("zoom-out", ButtonState::Default)
                                .child("缩小")
                                .on_click(cx.listener(|player, _, _, cx| {
                                    player.set_picture_zoom(player.picture_zoom - 0.1, cx);
                                })),
                        )
                        .child(
                            button(
                                "zoom-reset",
                                ButtonState::selected((self.picture_zoom - 1.0).abs() > 0.001),
                            )
                            .child(format!("{:.0}%", self.picture_zoom * 100.0))
                            .on_click(cx.listener(|player, _, _, cx| {
                                player.set_picture_zoom(1.0, cx);
                            })),
                        )
                        .child(
                            button("zoom-in", ButtonState::Default)
                                .child("放大")
                                .on_click(cx.listener(|player, _, _, cx| {
                                    player.set_picture_zoom(player.picture_zoom + 0.1, cx);
                                })),
                        ),
                )
                .child(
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
                                    button(("picture-flip", index), ButtonState::selected(selected))
                                        .child(label)
                                        .on_click(cx.listener(move |player, _, _, cx| {
                                            player.change_picture(cx, |picture| {
                                                let flipped = if horizontal {
                                                    &mut picture.flip_horizontal
                                                } else {
                                                    &mut picture.flip_vertical
                                                };
                                                *flipped = !*flipped;
                                            });
                                        }))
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
                            player
                                .change_picture(cx, |picture| picture.enhanced = !picture.enhanced);
                        })),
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

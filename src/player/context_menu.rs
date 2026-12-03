use gpui::{MouseButton, Pixels, Point, SharedString, Window};

use super::*;
use crate::library::{AspectRatio, PlayOrder};

const MENU_WIDTH: f32 = 212.0;
const SUBMENU_WIDTH: f32 = 216.0;
const ROW_HEIGHT: f32 = 34.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ContextSubmenu {
    Open,
    Aspect,
    PlayOrder,
    AbLoop,
    Audio,
    Subtitles,
}

pub(super) struct ContextMenu {
    pub position: Point<Pixels>,
    pub submenu: Option<ContextSubmenu>,
}

pub(super) struct MediaInfoModal {
    pub expanded_video: bool,
    pub expanded_audio: bool,
    pub expanded_subtitles: bool,
    pub expanded_file: bool,
}

impl Default for MediaInfoModal {
    fn default() -> Self {
        Self {
            expanded_video: true,
            expanded_audio: false,
            expanded_subtitles: false,
            expanded_file: true,
        }
    }
}

impl Player {
    pub(super) fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_playback_menu(window);
        self.context_menu = Some(ContextMenu {
            position,
            submenu: None,
        });
        cx.notify();
    }

    pub(super) fn close_context_menu(&mut self) -> bool {
        self.context_menu.take().is_some()
    }

    pub(super) fn render_context_menu(
        &self,
        menu: &ContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport = window.viewport_size();
        let fullscreen = window.is_fullscreen();
        let has_video = self.frame.is_some() && self.playback.video && !self.album_art;
        let has_frame = self.frame.is_some();
        let is_photo = self.slide.is_some();
        let has_local_file = self.path.is_some();

        // 16 rows (17 when local file) + 5 dividers + padding
        let row_count = 16.0 + if has_local_file { 1.0 } else { 0.0 };
        let menu_height = row_count * ROW_HEIGHT + 5.0 * 9.0 + 12.0;
        let left_f = f32::from(menu.position.x)
            .min((f32::from(viewport.width) - MENU_WIDTH - 8.0).max(8.0))
            .max(8.0);
        let top_f = f32::from(menu.position.y)
            .min((f32::from(viewport.height) - menu_height - 8.0).max(8.0))
            .max(8.0);

        let submenu_on_left = left_f + MENU_WIDTH + SUBMENU_WIDTH + 12.0 > f32::from(viewport.width);
        let submenu_left = if submenu_on_left {
            left_f - SUBMENU_WIDTH - 4.0
        } else {
            left_f + MENU_WIDTH + 4.0
        };

        let mut panel = div()
            .id("stage-context-menu")
            .absolute()
            .left(px(left_f))
            .top(px(top_f))
            .w(px(MENU_WIDTH))
            .rounded_xl()
            .border_1()
            .border_color(gpui::rgba(0xffffff1a))
            .bg(gpui::rgba(0x18181ae0))
            .shadow_lg()
            .p_1p5()
            .flex()
            .flex_col()
            .text_color(rgb(TEXT))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        // Row 0: 打开 >
        panel = panel.child(submenu_trigger(
            "ctx-open",
            "打开",
            menu.submenu == Some(ContextSubmenu::Open),
            ContextSubmenu::Open,
            cx,
        ));
        // Row 1: 播放 / 暂停
        let play_label = if self.playback.ended {
            "重播"
        } else if self.playback.ready && !self.playback.paused {
            "暂停"
        } else {
            "播放"
        };
        panel = panel.child(
            menu_action_row(
                "ctx-toggle-play",
                play_label,
                Some("空格"),
                self.playback.ready || is_photo,
                cx,
            )
            .when(self.playback.ready || is_photo, |this| {
                this.on_click(cx.listener(|player, _, window, cx| {
                    player.context_menu = None;
                    player.toggle(window, cx);
                }))
            }),
        );
        // Row 2: 全屏
        panel = panel.child(
            menu_action_row(
                "ctx-fullscreen",
                if fullscreen { "退出全屏" } else { "全屏" },
                Some("Ctrl+Enter"),
                true,
                cx,
            )
            .on_click(cx.listener(|player, _, window, cx| {
                player.context_menu = None;
                window.toggle_fullscreen();
                cx.notify();
            })),
        );
        // Row 3: 窗口置顶
        panel = panel.child(
            menu_action_row(
                "ctx-topmost",
                if self.topmost {
                    "取消置顶"
                } else {
                    "窗口置顶"
                },
                None,
                true,
                cx,
            )
            .when(self.topmost, |this| {
                this.text_color(rgb(ACCENT)).bg(gpui::rgba(0xffffff14))
            })
            .on_click(cx.listener(|player, _, window, cx| {
                player.context_menu = None;
                player.toggle_topmost(window, cx);
            })),
        );
        // Row 4: 画中画
        panel = panel.child(
            menu_action_row(
                "ctx-pip",
                if self.mini.is_some() {
                    "关闭画中画"
                } else {
                    "画中画"
                },
                Some("I"),
                has_video && !is_photo,
                cx,
            )
            .when(has_video && !is_photo, |this| {
                this.on_click(cx.listener(|player, _, window, cx| {
                    player.context_menu = None;
                    player.picture_in_picture(window, cx);
                }))
            }),
        );
        panel = panel.child(menu_divider());

        // Row 5: 画质增强
        let enhanced = self.picture().enhanced;
        panel = panel.child(
            menu_action_row(
                "ctx-enhance",
                if enhanced {
                    "画质增强（已开启）"
                } else {
                    "画质增强"
                },
                Some("F9"),
                has_video,
                cx,
            )
            .when(enhanced, |this| {
                this.text_color(rgb(ACCENT)).bg(gpui::rgba(0xffffff14))
            })
            .when(has_video, |this| {
                this.on_click(cx.listener(|player, _, _, cx| {
                    player.context_menu = None;
                    player.change_picture(cx, |picture| picture.enhanced = !picture.enhanced);
                }))
            }),
        );
        // Row 6: 画面调节 >
        panel = panel.child(submenu_trigger(
            "ctx-aspect",
            "画面调节",
            menu.submenu == Some(ContextSubmenu::Aspect),
            ContextSubmenu::Aspect,
            cx,
        ));
        // Row 7: 音轨 >
        panel = panel.child(submenu_trigger(
            "ctx-audio",
            "音轨",
            menu.submenu == Some(ContextSubmenu::Audio),
            ContextSubmenu::Audio,
            cx,
        ));
        // Row 8: 字幕 >
        panel = panel.child(submenu_trigger(
            "ctx-subtitles",
            "字幕",
            menu.submenu == Some(ContextSubmenu::Subtitles),
            ContextSubmenu::Subtitles,
            cx,
        ));
        panel = panel.child(menu_divider());

        // Row 9: 播放顺序 >
        panel = panel.child(submenu_trigger(
            "ctx-order",
            "播放顺序",
            menu.submenu == Some(ContextSubmenu::PlayOrder),
            ContextSubmenu::PlayOrder,
            cx,
        ));
        // Row 10: AB 区间重复 >
        panel = panel.child(submenu_trigger(
            "ctx-ab-loop",
            "AB 区间重复",
            menu.submenu == Some(ContextSubmenu::AbLoop),
            ContextSubmenu::AbLoop,
            cx,
        ));
        panel = panel.child(menu_divider());

        // Row 11: 截图
        panel = panel.child(
            menu_action_row("ctx-snapshot", "截图", Some("F8"), has_frame, cx).when(
                has_frame,
                |this| {
                    this.on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        player.snapshot(window, cx);
                        cx.notify();
                    }))
                },
            ),
        );
        // Row 12: 截取视频
        panel = panel.child(
            menu_action_row("ctx-trim-video", "截取视频", None, has_video, cx).when(
                has_video,
                |this| {
                    this.on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        window.dispatch_action(Box::new(TrimVideo), cx);
                    }))
                },
            ),
        );
        // Row 13: 导出视频
        panel = panel.child(
            menu_action_row("ctx-export-video", "导出视频", None, has_video, cx).when(
                has_video,
                |this| {
                    this.on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        window.dispatch_action(Box::new(ExportVideo), cx);
                    }))
                },
            ),
        );
        // Row 14: 截取GIF
        panel = panel.child(
            menu_action_row("ctx-export-gif", "截取GIF", None, has_video, cx).when(
                has_video,
                |this| {
                    this.on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        window.dispatch_action(Box::new(ExportGif), cx);
                    }))
                },
            ),
        );
        panel = panel.child(menu_divider());

        // Row 15 (optional): 打开所在文件夹
        if let Some(path) = self.path.clone() {
            panel = panel.child(
                menu_action_row("ctx-reveal-folder", "打开所在文件夹", None, true, cx).on_click(
                    cx.listener(move |player, _, _, cx| {
                        player.context_menu = None;
                        cx.reveal_path(&path);
                        cx.notify();
                    }),
                ),
            );
        }
        // Row 15/16: 媒体信息
        panel = panel.child(
            menu_action_row("ctx-media-info", "媒体信息", None, self.playback.ready, cx).when(
                self.playback.ready,
                |this| {
                    this.on_click(cx.listener(|player, _, _, cx| {
                        player.context_menu = None;
                        player.media_info = Some(MediaInfoModal::default());
                        cx.notify();
                    }))
                },
            ),
        );
        // Row 16/17: 设置
        panel = panel.child(
            menu_action_row("ctx-settings", "设置", Some("F2"), true, cx).on_click(
                cx.listener(|player, _, window, cx| {
                    player.context_menu = None;
                    player.open_settings(window, cx);
                }),
            ),
        );

        let submenu_el = menu.submenu.map(|sub| {
            let offset_y = match sub {
                ContextSubmenu::Open => 6.0,
                ContextSubmenu::Aspect => 6.0 + 6.0 * ROW_HEIGHT + 9.0,
                ContextSubmenu::Audio => 6.0 + 7.0 * ROW_HEIGHT + 9.0,
                ContextSubmenu::Subtitles => 6.0 + 8.0 * ROW_HEIGHT + 9.0,
                ContextSubmenu::PlayOrder => 6.0 + 9.0 * ROW_HEIGHT + 2.0 * 9.0,
                ContextSubmenu::AbLoop => 6.0 + 10.0 * ROW_HEIGHT + 2.0 * 9.0,
            };
            let sub_top = (top_f + offset_y)
                .min((f32::from(viewport.height) - 260.0).max(8.0))
                .max(8.0);
            self.render_context_submenu(sub, submenu_left, sub_top, cx)
        });

        div()
            .id("context-menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|player, _, _, cx| {
                    player.context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|player, event: &MouseDownEvent, window, cx| {
                    player.open_context_menu(event.position, window, cx);
                }),
            )
            .child(panel)
            .children(submenu_el)
    }

    fn render_context_submenu(
        &self,
        sub: ContextSubmenu,
        left: f32,
        top: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let box_div = div()
            .id("stage-context-submenu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(SUBMENU_WIDTH))
            .rounded_xl()
            .border_1()
            .border_color(gpui::rgba(0xffffff1a))
            .bg(gpui::rgba(0x18181ae0))
            .shadow_lg()
            .p_1p5()
            .flex()
            .flex_col()
            .text_color(rgb(TEXT))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        match sub {
            ContextSubmenu::Open => box_div
                .child(
                    submenu_item(
                        "ctx-sub-open-file",
                        None,
                        "打开媒体",
                        Some("Ctrl+O"),
                        false,
                        true,
                    )
                    .on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        player.pick(Picker::Open, window, cx);
                    })),
                )
                .child(
                    submenu_item("ctx-sub-open-folder", None, "打开文件夹", None, false, true)
                        .on_click(cx.listener(|player, _, window, cx| {
                            player.context_menu = None;
                            player.pick(Picker::Folder, window, cx);
                        })),
                )
                .child(
                    submenu_item(
                        "ctx-sub-open-link",
                        None,
                        "打开链接",
                        Some("Ctrl+Shift+O"),
                        false,
                        true,
                    )
                    .on_click(cx.listener(|player, _, window, cx| {
                        player.context_menu = None;
                        player.open_links(window, cx);
                    })),
                ),
            ContextSubmenu::Aspect => {
                let current = self.library.aspect_ratio;
                let picture = self.picture();
                let has_video = self.frame.is_some() && self.playback.video && !self.album_art;
                box_div
                    .children(
                        [
                            (AspectRatio::Original, "原始"),
                            (AspectRatio::Fill, "铺满"),
                            (AspectRatio::Wide, "16:9"),
                            (AspectRatio::Standard, "4:3"),
                            (AspectRatio::Ultrawide, "21:9"),
                            (AspectRatio::Square, "1:1"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (ratio, label))| {
                            submenu_item(
                                ("ctx-aspect-item", index),
                                None,
                                label,
                                None,
                                current == ratio,
                                true,
                            )
                            .on_click(cx.listener(move |player, _, window, cx| {
                                player.context_menu = None;
                                player.set_aspect_ratio(ratio, window, cx);
                            }))
                        }),
                    )
                    .child(menu_divider())
                    .child(
                        submenu_item(
                            "ctx-rotate-left",
                            None,
                            "向左旋转 90°",
                            Some("Shift+R"),
                            false,
                            self.frame.is_some(),
                        )
                        .when(self.frame.is_some(), |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.rotate(Some(-90), window, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-rotate-right",
                            None,
                            "向右旋转 90°",
                            Some("R"),
                            false,
                            self.frame.is_some(),
                        )
                        .when(self.frame.is_some(), |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.rotate(Some(90), window, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-flip-h",
                            None,
                            "水平翻转",
                            None,
                            picture.flip_horizontal,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.change_picture(cx, |picture| {
                                    picture.flip_horizontal = !picture.flip_horizontal;
                                });
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-flip-v",
                            None,
                            "垂直翻转",
                            None,
                            picture.flip_vertical,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.change_picture(cx, |picture| {
                                    picture.flip_vertical = !picture.flip_vertical;
                                });
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-scale-half",
                            None,
                            "50% 尺寸",
                            None,
                            false,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.set_window_scale(Some(0.5), window, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-actual-size",
                            None,
                            "100% 原始尺寸",
                            Some("Z"),
                            self.actual_size,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.toggle_actual_size(window, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-scale-double",
                            None,
                            "200% 尺寸",
                            None,
                            false,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.set_window_scale(Some(2.0), window, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-zoom-in",
                            None,
                            format!("放大画面 ({:.0}%)", self.picture_zoom * 100.0),
                            None,
                            false,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.set_picture_zoom(player.picture_zoom + 0.1, cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-zoom-out",
                            None,
                            "缩小画面",
                            None,
                            false,
                            has_video,
                        )
                        .when(has_video, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.set_picture_zoom(player.picture_zoom - 0.1, cx);
                            }))
                        }),
                    )
                    .child(menu_divider())
                    .child(
                        submenu_item(
                            "ctx-reset-picture",
                            None,
                            "恢复默认画面",
                            None,
                            false,
                            has_video
                                || current != AspectRatio::Original
                                || (self.picture_zoom - 1.0).abs() > 0.001,
                        )
                        .when(
                            has_video
                                || current != AspectRatio::Original
                                || (self.picture_zoom - 1.0).abs() > 0.001,
                            |this| {
                                this.on_click(cx.listener(|player, _, window, cx| {
                                    player.context_menu = None;
                                    player.change_picture(cx, |picture| {
                                        *picture = crate::media::Picture::default();
                                    });
                                    player.set_aspect_ratio(AspectRatio::Original, window, cx);
                                    player.set_picture_zoom(1.0, cx);
                                    player.set_window_scale(None, window, cx);
                                }))
                            },
                        ),
                    )
            }
            ContextSubmenu::PlayOrder => {
                let current = self.queue.order;
                box_div.children(
                    [
                        (PlayOrder::InOrder, Icon::PlayInOrder, "顺序播放"),
                        (PlayOrder::RepeatAll, Icon::RepeatAll, "列表循环"),
                        (PlayOrder::RepeatOne, Icon::RepeatOne, "单曲循环"),
                        (PlayOrder::Single, Icon::PlaySingle, "单个播放"),
                        (PlayOrder::Shuffle, Icon::Shuffle, "随机播放"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (order, icon, label))| {
                        submenu_item(
                            ("ctx-order-item", index),
                            Some(icon),
                            label,
                            None,
                            current == order,
                            true,
                        )
                        .on_click(cx.listener(move |player, _, _, cx| {
                            player.context_menu = None;
                            player.set_play_order(order, cx);
                        }))
                    }),
                )
            }
            ContextSubmenu::AbLoop => {
                let enabled = self.playback.ready && self.slide.is_none();
                let a_label = self
                    .ab_loop_a
                    .map_or_else(|| "设为 A 点".to_owned(), |t| format!("设为 A 点 · {}", clock(t)));
                let b_label = self
                    .ab_loop_b
                    .map_or_else(|| "设为 B 点".to_owned(), |t| format!("设为 B 点 · {}", clock(t)));
                let has_ab = self.ab_loop_a.is_some() || self.ab_loop_b.is_some();
                box_div
                    .child(
                        submenu_item(
                            "ctx-ab-a",
                            None,
                            a_label,
                            None,
                            self.ab_loop_a.is_some(),
                            enabled,
                        )
                        .when(enabled, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.set_ab_loop_a(cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-ab-b",
                            None,
                            b_label,
                            None,
                            self.ab_loop_b.is_some(),
                            enabled,
                        )
                        .when(enabled, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.set_ab_loop_b(cx);
                            }))
                        }),
                    )
                    .child(menu_divider())
                    .child(
                        submenu_item("ctx-ab-clear", None, "取消 AB 重复", None, false, has_ab)
                            .when(has_ab, |this| {
                                this.on_click(cx.listener(|player, _, _, cx| {
                                    player.context_menu = None;
                                    player.clear_ab_loop(cx);
                                }))
                            }),
                    )
            }
            ContextSubmenu::Audio => {
                let mut list = box_div.child(
                    submenu_item(
                        "ctx-mute",
                        Some(if self.muted {
                            Icon::Muted
                        } else {
                            Icon::Volume
                        }),
                        if self.muted { "取消静音" } else { "静音" },
                        Some("M"),
                        self.muted,
                        self.slide.is_none(),
                    )
                    .when(self.slide.is_none(), |this| {
                        this.on_click(cx.listener(|player, _, _, cx| {
                            player.context_menu = None;
                            player.mute(cx);
                        }))
                    }),
                );
                if !self.audio_tracks.is_empty() {
                    list = list.child(menu_divider()).children(
                        self.audio_tracks.iter().enumerate().map(|(index, track)| {
                            let id = track.id;
                            submenu_item(
                                ("ctx-audio-track", index),
                                None,
                                track.label.clone(),
                                None,
                                track.selected,
                                true,
                            )
                            .on_click(cx.listener(move |player, _, _, cx| {
                                player.context_menu = None;
                                if player.control(cx, |media| media.select_audio(id))
                                    && let Some(media) = &player.media
                                {
                                    player.audio_tracks = media.audio_tracks();
                                }
                            }))
                        }),
                    );
                }
                list
            }
            ContextSubmenu::Subtitles => {
                let enabled = self.playback.ready && self.slide.is_none();
                let mut list = box_div
                    .child(
                        submenu_item(
                            "ctx-sub-toggle",
                            None,
                            if self.subtitle_visible {
                                "隐藏字幕"
                            } else {
                                "显示字幕"
                            },
                            None,
                            self.subtitle_visible && enabled,
                            enabled,
                        )
                        .when(enabled, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| {
                                player.context_menu = None;
                                player.toggle_subtitle_visibility(cx);
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-sub-panel",
                            None,
                            "打开字幕面板",
                            Some("S"),
                            false,
                            enabled,
                        )
                        .when(enabled, |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.toggle_playback_menu(
                                    super::menus::PlaybackMenu::Subtitles,
                                    window,
                                    cx,
                                );
                            }))
                        }),
                    )
                    .child(
                        submenu_item(
                            "ctx-sub-import",
                            None,
                            "加载本地字幕",
                            None,
                            false,
                            enabled,
                        )
                        .when(enabled, |this| {
                            this.on_click(cx.listener(|player, _, window, cx| {
                                player.context_menu = None;
                                player.pick(Picker::Subtitle, window, cx);
                            }))
                        }),
                    );
                if !self.subtitles.is_empty() {
                    list = list.child(menu_divider()).children(
                        self.subtitles.iter().enumerate().map(|(index, track)| {
                            let id = track.id;
                            submenu_item(
                                ("ctx-sub-track", index),
                                None,
                                track.label.clone(),
                                None,
                                self.subtitle_visible && track.selected,
                                true,
                            )
                            .on_click(cx.listener(move |player, _, _, cx| {
                                player.context_menu = None;
                                if player.control(cx, |media| {
                                    media.select_subtitle(id)?;
                                    media.show_subtitles(true)
                                }) && let Some(media) = &player.media
                                {
                                    player.subtitle_visible = true;
                                    player.subtitles = media.subtitles();
                                }
                            }))
                        }),
                    );
                }
                list
            }
        }
    }

    pub(super) fn render_media_info_modal(
        &self,
        modal: &MediaInfoModal,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let metadata = &self.metadata;
        let file_name = self
            .name
            .as_ref()
            .map(|name| name.to_string())
            .unwrap_or_else(|| "未知文件".into());
        let location = self.source.as_ref().map(|source| match source {
            Source::File(path) => path.display().to_string(),
            _ => source.label(),
        });
        let duration = self
            .playback
            .ready
            .then(|| clock(self.playback.duration));

        let audio_summary = if self.audio_tracks.is_empty() {
            None
        } else {
            Some(
                self.audio_tracks
                    .iter()
                    .map(|t| t.label.as_str())
                    .collect::<Vec<_>>()
                    .join(" / "),
            )
        };
        let subtitle_summary = if self.subtitles.is_empty() {
            None
        } else {
            Some(
                self.subtitles
                    .iter()
                    .map(|t| t.label.as_str())
                    .collect::<Vec<_>>()
                    .join(" / "),
            )
        };

        div()
            .id("media-info-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(gpui::rgba(0x000000ad))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|player, _, _, cx| {
                    player.media_info = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(540.0))
                    .max_w_full()
                    .max_h(px(460.0))
                    .rounded_xl()
                    .bg(rgb(0x202022))
                    .border_1()
                    .border_color(rgb(0x2f2f32))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_color(rgb(TEXT))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("媒体信息"),
                            )
                            .child(
                                icon_button(
                                    "close-media-info",
                                    Icon::Close,
                                    "关闭 · Esc",
                                    ButtonState::Transparent,
                                )
                                .on_click(cx.listener(|player, _, _, cx| {
                                    player.media_info = None;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .id("media-info-sections")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(
                                info_section(
                                    "info-video",
                                    "视频编码信息",
                                    modal.expanded_video,
                                    vec![
                                        ("分辨率", metadata.resolution.clone()),
                                        ("视频编码", metadata.video_codec.clone()),
                                        ("封装格式", metadata.container.clone()),
                                    ],
                                )
                                .on_click(cx.listener(|player, _, _, cx| {
                                    if let Some(m) = &mut player.media_info {
                                        m.expanded_video = !m.expanded_video;
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                info_section(
                                    "info-audio",
                                    "音频编码信息",
                                    modal.expanded_audio,
                                    vec![
                                        ("音频编码", metadata.audio_codec.clone()),
                                        ("音轨", audio_summary),
                                    ],
                                )
                                .on_click(cx.listener(|player, _, _, cx| {
                                    if let Some(m) = &mut player.media_info {
                                        m.expanded_audio = !m.expanded_audio;
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                info_section(
                                    "info-subtitles",
                                    "字幕信息",
                                    modal.expanded_subtitles,
                                    vec![("字幕轨", subtitle_summary)],
                                )
                                .on_click(cx.listener(|player, _, _, cx| {
                                    if let Some(m) = &mut player.media_info {
                                        m.expanded_subtitles = !m.expanded_subtitles;
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                info_section(
                                    "info-file",
                                    "文件信息",
                                    modal.expanded_file,
                                    vec![
                                        ("文件名", Some(file_name)),
                                        ("时长", duration),
                                        ("标题", metadata.title.clone()),
                                        ("艺术家", metadata.artist.clone()),
                                        ("专辑", metadata.album.clone()),
                                        ("位置", location),
                                    ],
                                )
                                .on_click(cx.listener(|player, _, _, cx| {
                                    if let Some(m) = &mut player.media_info {
                                        m.expanded_file = !m.expanded_file;
                                        cx.notify();
                                    }
                                })),
                            ),
                    ),
            )
    }
}

fn submenu_trigger(
    id: &'static str,
    label: &'static str,
    active: bool,
    target: ContextSubmenu,
    cx: &Context<Player>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(ROW_HEIGHT))
        .px_3()
        .rounded_md()
        .flex()
        .items_center()
        .justify_between()
        .text_sm()
        .cursor_pointer()
        .when(active, |this| this.bg(rgb(0x2a2a2e)))
        .hover(|style| style.bg(rgb(0x2a2a2e)))
        .on_hover(cx.listener(move |player, hovered: &bool, _, cx| {
            if *hovered
                && let Some(menu) = &mut player.context_menu
                && menu.submenu != Some(target)
            {
                menu.submenu = Some(target);
                cx.notify();
            }
        }))
        .child(label)
        .child(Icon::Right.element(MUTED).size(px(14.0)))
}

fn menu_action_row(
    id: &'static str,
    label: &'static str,
    shortcut: Option<&'static str>,
    enabled: bool,
    cx: &Context<Player>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(ROW_HEIGHT))
        .px_3()
        .rounded_md()
        .flex()
        .items_center()
        .justify_between()
        .text_sm()
        .text_color(rgb(if enabled { TEXT } else { MUTED }))
        .when(enabled, |this| {
            this.cursor_pointer()
                .hover(|style| style.bg(rgb(0x2a2a2e)))
        })
        .on_hover(cx.listener(|player, hovered: &bool, _, cx| {
            if *hovered
                && let Some(menu) = &mut player.context_menu
                && menu.submenu.is_some()
            {
                menu.submenu = None;
                cx.notify();
            }
        }))
        .child(div().min_w_0().truncate().child(label))
        .when_some(shortcut, |this, key| {
            this.child(div().flex_none().text_xs().text_color(rgb(MUTED)).child(key))
        })
}

fn submenu_item(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    selected: bool,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let color = if selected {
        ACCENT
    } else if enabled {
        TEXT
    } else {
        MUTED
    };
    div()
        .id(id)
        .h(px(ROW_HEIGHT))
        .px_3()
        .rounded_md()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_sm()
        .text_color(rgb(color))
        .when(selected, |this| this.bg(gpui::rgba(0xffffff14)))
        .when(enabled, |this| {
            this.cursor_pointer()
                .hover(|style| style.bg(rgb(0x2a2a2e)))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .when_some(icon, |this, icon| {
                    this.child(icon.element(if selected { ACCENT } else { MUTED }).size(px(15.0)))
                })
                .child(div().min_w_0().truncate().child(label.into())),
        )
        .when_some(shortcut, |this, key| {
            this.child(div().flex_none().text_xs().text_color(rgb(MUTED)).child(key))
        })
}

fn menu_divider() -> gpui::Div {
    div().my_1().mx_1p5().h(px(1.0)).bg(rgb(0x2c2c30))
}

fn info_section(
    id: &'static str,
    title: &'static str,
    expanded: bool,
    rows: Vec<(&'static str, Option<String>)>,
) -> gpui::Stateful<gpui::Div> {
    let available: Vec<_> = rows
        .into_iter()
        .filter_map(|(k, v)| v.map(|val| (k, val)))
        .collect();
    div()
        .id(id)
        .rounded_lg()
        .bg(rgb(0x28282b))
        .px_3p5()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(title)
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .child(if expanded { "收起" } else { "展开" }),
                ),
        )
        .when(expanded, |this| {
            if available.is_empty() {
                this.child(div().text_xs().text_color(rgb(MUTED)).child("暂无信息"))
            } else {
                this.children(available.into_iter().map(|(label, value)| {
                    div()
                        .flex()
                        .justify_between()
                        .gap_3()
                        .text_xs()
                        .child(div().flex_none().text_color(rgb(MUTED)).child(label))
                        .child(div().min_w_0().truncate().text_color(rgb(TEXT)).child(value))
                }))
            }
        })
}

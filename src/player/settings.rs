use gpui::{KeyDownEvent, rgba};

use super::*;
use crate::speech::{LANGUAGES, Output, Translation};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Playback,
    Subtitles,
    Cache,
    #[cfg(target_os = "windows")]
    Associations,
    Shortcuts,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Playback => "播放与画面",
            Self::Subtitles => "字幕与音频",
            Self::Cache => "缓存",
            #[cfg(target_os = "windows")]
            Self::Associations => "关联",
            Self::Shortcuts => "快捷键",
        }
    }
}

pub(super) struct Settings {
    page: Page,
    focus: FocusHandle,
    start_on_login: Option<bool>,
    error: Option<String>,
    cache_bytes: u64,
}

impl Player {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Page::General, window, cx);
    }

    pub(super) fn open_playback_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Page::Playback, window, cx);
    }

    fn show_settings(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            let focus = cx.focus_handle();
            focus.focus(window);
            let status = desktop::starts_on_login();
            self.settings = Some(Settings {
                page,
                focus,
                start_on_login: status.as_ref().ok().copied(),
                error: status
                    .err()
                    .map(|error| format!("无法读取开机自启状态 · {error}")),
                cache_bytes: 0,
            });
            cx.notify();
        }
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.focus.focus(window);
        cx.notify();
    }

    pub(super) fn settings_panel(
        &self,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = settings.page;
        let content = match page {
            Page::General => self.general_settings(settings, cx),
            Page::Playback => self.playback_settings(cx),
            Page::Subtitles => self.subtitle_settings(cx),
            Page::Cache => self.cache_settings(cx),
            #[cfg(target_os = "windows")]
            Page::Associations => self.association_settings(settings, cx),
            Page::Shortcuts => shortcuts(),
        };
        div()
            .id("settings-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(rgba(0x000000ad))
            .track_focus(&settings.focus)
            .on_key_down(cx.listener(|player, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    player.close_settings(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(px(672.0))
                    .h(px(446.0))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .overflow_hidden()
                    .text_color(rgb(TEXT))
                    .child(
                        div()
                            .w(px(132.0))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .rounded_l_xl()
                            .bg(rgb(0x272629))
                            .p_3()
                            .child(
                                div()
                                    .px_2()
                                    .pt_2()
                                    .pb_3()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("设置"),
                            )
                            .children(
                                [
                                    Page::General,
                                    Page::Playback,
                                    Page::Subtitles,
                                    Page::Cache,
                                    #[cfg(target_os = "windows")]
                                    Page::Associations,
                                    Page::Shortcuts,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, item)| {
                                    button(
                                        ("settings-page", index),
                                        ButtonState::selected(page == item),
                                    )
                                    .justify_start()
                                    .px_2()
                                    .child(item.label())
                                    .on_click(cx.listener(
                                        move |player, _, _, cx| {
                                            player.settings.as_mut().unwrap().page = item;
                                            cx.notify();
                                        },
                                    ))
                                }),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .rounded_r_xl()
                            .bg(rgb(0x202022))
                            .child(
                                div().flex().flex_none().justify_end().pt_2().pr_2().child(
                                    icon_button(
                                        "close-settings",
                                        Icon::Close,
                                        "关闭设置 · Esc",
                                        ButtonState::Transparent,
                                    )
                                    .on_click(cx.listener(
                                        |player, _, window, cx| player.close_settings(window, cx),
                                    )),
                                ),
                            )
                            .child(
                                div()
                                    .id(page.label())
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px_6()
                                    .pb_5()
                                    .child(content),
                            ),
                    ),
            )
    }

    pub(super) fn refresh_cache_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self
            .settings
            .as_mut()
            .filter(|view| view.page == Page::Cache)
        {
            let bytes = self
                .torrent
                .as_ref()
                .map_or(0, torrent::Worker::cached_bytes);
            if settings.cache_bytes != bytes {
                settings.cache_bytes = bytes;
                cx.notify();
            }
        }
    }

    fn cache_settings(&self, cx: &Context<Self>) -> gpui::Div {
        let thumbnails = self.thumbnails.cached_bytes();
        let torrent = self
            .torrent
            .as_ref()
            .map_or(0, torrent::Worker::cached_bytes);
        let clearable = self.torrent.is_some() || !self.stopped_torrents.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                section("缩略图").child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(format!("{:.2} MB", thumbnails as f64 / 1_000_000.0))
                        .child(
                            button("clear-thumbnail-cache", thumbnails.gt(&0).into())
                                .child("清除缩略图")
                                .when(thumbnails > 0, |this| {
                                    this.on_click(cx.listener(|player, _, window, cx| {
                                        player.thumbnails.clear(window);
                                        cx.notify();
                                    }))
                                }),
                        ),
                ),
            )
            .child(
                section("BT 已缓存分片").child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(format!("{:.2} MB", torrent as f64 / 1_000_000.0))
                        .child(
                            button("clear-bt-cache", clearable.into())
                                .child("停止 BT 播放并清除")
                                .when(clearable, |this| {
                                    this.on_click(cx.listener(|player, _, window, cx| {
                                        if player.torrent.is_some() {
                                            player.save_library();
                                            player.reset_media(window, cx);
                                            player.close_mini(cx);
                                            player.error = None;
                                            if let Some(settings) = &player.settings {
                                                settings.focus.focus(window);
                                            }
                                        }
                                        player.stopped_torrents.clear();
                                        cx.notify();
                                    }))
                                }),
                        ),
                ),
            )
    }

    #[cfg(target_os = "windows")]
    fn association_settings(&self, settings: &Settings, cx: &Context<Self>) -> gpui::Div {
        section("默认播放器")
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child("在 Windows 默认应用中选择由 Solo Player 打开的音视频格式。"),
            )
            .child(
                div().flex().child(
                    button("manage-associations", ButtonState::Default)
                        .child("打开默认应用")
                        .on_click(cx.listener(|player, _, _, cx| {
                            match desktop::register_file_associations() {
                                Ok(()) => {
                                    player.settings.as_mut().unwrap().error = None;
                                    cx.open_url(
                                        "ms-settings:defaultapps?registeredAppUser=Solo%20Player",
                                    );
                                }
                                Err(error) => {
                                    player.settings.as_mut().unwrap().error =
                                        Some(format!("无法注册文件关联 · {error}"));
                                }
                            }
                            cx.notify();
                        })),
                ),
            )
            .when_some(settings.error.as_ref(), |this, error| {
                this.child(div().text_sm().text_color(rgb(ACCENT)).child(error.clone()))
            })
    }

    fn general_settings(&self, settings: &Settings, cx: &Context<Self>) -> gpui::Div {
        let prefs = &self.library;
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                section("启动时").child(
                    option(
                        "start-on-login",
                        "开机自启",
                        settings.start_on_login == Some(true),
                        false,
                    )
                    .when(settings.start_on_login.is_some(), |this| {
                        this.on_click(cx.listener(|player, _, _, cx| {
                            let settings = player.settings.as_mut().unwrap();
                            let enabled = settings.start_on_login == Some(false);
                            match desktop::set_start_on_login(enabled) {
                                Ok(()) => {
                                    settings.start_on_login = Some(enabled);
                                    settings.error = None;
                                }
                                Err(error) => {
                                    settings.error = Some(format!("无法修改开机自启 · {error}"))
                                }
                            }
                            cx.notify();
                        }))
                    }),
                ),
            )
            .child(
                section("退出时").child(
                    option(
                        "clear-history-on-exit",
                        "清除本地播放记录",
                        prefs.clear_history_on_exit,
                        false,
                    )
                    .on_click(cx.listener(|player, _, _, cx| {
                        player.library.clear_history_on_exit =
                            !player.library.clear_history_on_exit;
                        player.save_library();
                        cx.notify();
                    })),
                ),
            )
            .child(
                section("关闭时").child(
                    div().flex().flex_wrap().gap_x_5().children(
                        [
                            (
                                true,
                                if cfg!(target_os = "macos") {
                                    "隐藏到程序坞"
                                } else {
                                    "最小化到系统托盘"
                                },
                            ),
                            (false, "退出程序"),
                        ]
                        .into_iter()
                        .map(|(tray, label)| {
                            option(label, label, prefs.close_to_tray == tray, true).on_click(
                                cx.listener(move |player, _, _, cx| {
                                    player.library.close_to_tray = tray;
                                    player.save_library();
                                    cx.notify();
                                }),
                            )
                        }),
                    ),
                ),
            )
            .child(
                section("剪贴板识别").child(
                    option(
                        "clipboard-links",
                        "自动识别剪贴板播放链接",
                        prefs.detect_clipboard_links,
                        false,
                    )
                    .on_click(cx.listener(|player, _, _, cx| {
                        player.library.detect_clipboard_links =
                            !player.library.detect_clipboard_links;
                        player.last_clipboard_link = None;
                        player.save_library();
                        cx.notify();
                    })),
                ),
            )
            .when_some(
                settings.error.as_ref().or(self.library_error.as_ref()),
                |this, error| {
                    this.child(div().text_sm().text_color(rgb(ACCENT)).child(error.clone()))
                },
            )
    }

    fn playback_settings(&self, cx: &Context<Self>) -> gpui::Div {
        let player = self;
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                section("播放")
                    .child(choices(
                        cx,
                        "播放模式",
                        player.queue.order,
                        [
                            (PlayOrder::InOrder, "顺序播放"),
                            (PlayOrder::Single, "单项播放"),
                            (PlayOrder::RepeatOne, "单项循环"),
                            (PlayOrder::RepeatAll, "列表循环"),
                            (PlayOrder::Shuffle, "随机播放"),
                        ],
                        true,
                        |player, value, _, cx| player.set_play_order(value, cx),
                    ))
                    .child(choices(
                        cx,
                        "播放倍速",
                        player.library.speed,
                        SPEEDS.map(|speed| (speed, format!("{speed}×"))),
                        true,
                        |player, speed, _, cx| player.change_speed(speed, cx),
                    ))
                    .child(choices(
                        cx,
                        "每张图片停留时间",
                        player.slide_seconds,
                        slideshow::INTERVALS.map(|seconds| (seconds, format!("{seconds} 秒"))),
                        true,
                        |player, seconds, _, _| player.set_slide_seconds(seconds),
                    )),
            )
            .child(
                section("画面与窗口")
                    .child(choices(
                        cx,
                        "画面比例",
                        player.library.aspect_ratio,
                        [
                            (AspectRatio::Original, "原始"),
                            (AspectRatio::Wide, "16:9"),
                            (AspectRatio::Standard, "4:3"),
                            (AspectRatio::Square, "1:1"),
                            (AspectRatio::Ultrawide, "21:9"),
                        ],
                        true,
                        |player, ratio, window, cx| {
                            player.library.aspect_ratio = ratio;
                            if player.slide.is_none() {
                                player.leave_actual_size(window, cx);
                            }
                            player.save_library();
                            cx.notify();
                        },
                    ))
                    .child(choices(
                        cx,
                        "画面尺寸",
                        player.actual_size,
                        [(false, "适应窗口"), (true, "原始尺寸")],
                        player.frame.is_some() && player.playback.video && !player.album_art,
                        |player, _, window, cx| player.toggle_actual_size(window, cx),
                    )),
            )
    }

    fn subtitle_settings(&self, cx: &Context<Self>) -> gpui::Div {
        let player = self;
        let mut subtitles = section("字幕与音频").child(choices(
            cx,
            "首选字幕语言",
            player.library.subtitle_language.as_str(),
            [
                ("", "自动"),
                ("zh,zho,chi", "中文"),
                ("en,eng", "英语"),
                ("ja,jpn", "日语"),
            ],
            true,
            |player, value, _, cx| {
                if player.control(cx, |media| media.set_subtitle_language(value)) {
                    player.library.subtitle_language = value.into();
                    player.save_library();
                }
            },
        ));
        for (label, property, step, multiplier, unit) in [
            ("字幕大小", c"sub-scale", 0.1, 100.0, "%"),
            ("字幕位置", c"sub-pos", 5.0, 1.0, "%"),
            ("字幕延迟", c"sub-delay", 0.1, 1000.0, " ms"),
            ("音频延迟", c"audio-delay", 0.1, 1000.0, " ms"),
        ] {
            let media = player.media.as_ref().filter(|_| {
                player.playback.ready && (player.playback.video || property == c"audio-delay")
            });
            subtitles = subtitles.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(label))
                    .child(
                        icon_button(
                            (label, 0_usize),
                            Icon::Minus,
                            format!("减小{label}"),
                            media.is_some(),
                        )
                        .when(media.is_some(), |this| {
                            this.on_click(cx.listener(move |player, _, _, cx| {
                                player.adjust(property, -step, cx);
                            }))
                        }),
                    )
                    .child(
                        div()
                            .w(px(76.0))
                            .text_center()
                            .text_color(rgb(MUTED))
                            .child(media.map_or_else(
                                || "—".into(),
                                |media| format!("{:.0}{unit}", media.number(property) * multiplier),
                            )),
                    )
                    .child(
                        icon_button(
                            (label, 1_usize),
                            Icon::Plus,
                            format!("增大{label}"),
                            media.is_some(),
                        )
                        .when(media.is_some(), |this| {
                            this.on_click(cx.listener(move |player, _, _, cx| {
                                player.adjust(property, step, cx);
                            }))
                        }),
                    ),
            );
        }
        let editable = !player.smart.busy();
        let smart = section("智能字幕")
            .child(choices(
                cx,
                "识别语言",
                player.smart.language,
                LANGUAGES
                    .into_iter()
                    .enumerate()
                    .map(|(i, (_, label))| (i, label)),
                editable,
                |player, value, _, _| player.smart.language = value,
            ))
            .child(choices(
                cx,
                "字幕输出",
                player.smart.output,
                [Output::Original, Output::Chinese, Output::Bilingual]
                    .map(|value| (value, value.label())),
                editable,
                |player, value, _, _| player.smart.output = value,
            ))
            .when(player.smart.output != Output::Original, |this| {
                this.child(choices(
                    cx,
                    "翻译引擎",
                    player.smart.translation,
                    [Translation::Ollama, Translation::DeepSeek]
                        .map(|value| (value, value.label())),
                    editable,
                    |player, value, _, _| player.smart.translation = value,
                ))
            });

        div().flex().flex_col().gap_6().children([subtitles, smart])
    }
}

fn section(label: &'static str) -> gpui::Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(label),
    )
}

fn option(
    id: &'static str,
    label: &'static str,
    checked: bool,
    radio: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .cursor_pointer()
        .text_color(rgb(MUTED))
        .hover(|style| style.text_color(rgb(TEXT)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.0))
                .border_1()
                .border_color(rgb(if checked { ACCENT } else { 0x666269 }))
                .map(|this| {
                    if radio {
                        this.rounded_full()
                    } else {
                        this.rounded_sm()
                    }
                })
                .when(checked, |this| {
                    if radio {
                        this.child(div().size(px(8.0)).rounded_full().bg(rgb(ACCENT)))
                    } else {
                        this.bg(rgb(ACCENT)).text_color(rgb(STAGE)).child("✓")
                    }
                }),
        )
        .child(label)
}

fn shortcuts() -> gpui::Div {
    let open = if cfg!(target_os = "macos") {
        "⌘ O"
    } else {
        "Ctrl + O"
    };
    let link = if cfg!(target_os = "macos") {
        "⌘ Shift O"
    } else {
        "Ctrl + Shift + O"
    };
    let settings = if cfg!(target_os = "macos") {
        "⌘ ,"
    } else {
        "Ctrl + ,"
    };
    section("播放快捷键").children(
        [
            ("打开文件", open),
            ("打开链接", link),
            ("设置", settings),
            ("播放或暂停", "空格"),
            ("后退或前进 5 秒", "← / →"),
            ("调节音量", "↑ / ↓"),
            ("静音", "M"),
            ("上一项或下一项", "Page Up / Page Down"),
            ("停止", "X"),
            ("全屏", "F"),
            ("退出全屏", "Esc"),
            ("字幕", "S"),
            ("播放列表", "P"),
            ("截图", "C"),
            ("画中画", "I"),
        ]
        .into_iter()
        .map(|(label, keys)| {
            div()
                .flex()
                .justify_between()
                .gap_3()
                .text_sm()
                .child(label)
                .child(div().text_color(rgb(MUTED)).child(keys))
        }),
    )
}

fn choices<T: Copy + 'static>(
    cx: &Context<Player>,
    label: &'static str,
    selected: impl PartialEq<T>,
    values: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    enabled: bool,
    apply: impl Fn(&mut Player, T, &mut Window, &mut Context<Player>) + Copy + 'static,
) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().w(px(136.0)).text_sm().child(label))
        .children(
            values
                .into_iter()
                .enumerate()
                .map(|(index, (value, text))| {
                    let is_selected = selected == value;
                    let state = if is_selected {
                        ButtonState::Selected
                    } else {
                        enabled.into()
                    };
                    button((label, index), state).child(text.into()).when(
                        enabled && !is_selected,
                        |this| {
                            this.on_click(cx.listener(move |player, _, window, cx| {
                                apply(player, value, window, cx);
                                cx.notify();
                            }))
                        },
                    )
                }),
        )
}

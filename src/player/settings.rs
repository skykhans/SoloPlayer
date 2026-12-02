use gpui::{KeyDownEvent, TitlebarOptions, WeakEntity, WindowBounds, WindowHandle, WindowOptions};

use super::*;
use crate::speech::{LANGUAGES, Output, Translation};

pub(super) struct SettingsWindow {
    player: WeakEntity<Player>,
    main: WindowHandle<Player>,
    focus: FocusHandle,
}

impl Player {
    pub(super) fn open_settings(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let main = window
            .window_handle()
            .downcast::<Player>()
            .expect("player window");
        let display_id = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display_id, size(px(680.0), px(660.0)), cx);
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(player) = owner.upgrade() else {
                return;
            };
            let result = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("设置 · Solo Player".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(440.0), px(400.0))),
                    display_id,
                    ..Default::default()
                },
                |window, cx| {
                    #[cfg(target_os = "windows")]
                    crate::set_window_icon(window);
                    cx.new(|cx| {
                        let mut state = settings_state(player.read(cx));
                        cx.observe(&player, move |_, player, cx| {
                            let next = settings_state(player.read(cx));
                            if state != next {
                                state = next;
                                cx.notify();
                            }
                        })
                        .detach();
                        let focus = cx.focus_handle();
                        focus.focus(window);
                        SettingsWindow {
                            player: owner,
                            main,
                            focus,
                        }
                    })
                },
            );
            player.update(cx, |player, cx| {
                match result {
                    Ok(handle) => player.settings = Some(handle),
                    Err(error) => player.notice = Some(format!("无法打开设置窗口 · {error}")),
                }
                cx.notify();
            });
        });
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

fn settings_state(player: &Player) -> (u64, bool, bool, bool, bool, bool) {
    (
        player.media_generation,
        player.playback.ready,
        player.playback.video,
        player.smart.busy(),
        player.actual_size,
        player.topmost,
    )
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div()
            .id("player-settings")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(|event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .overflow_y_scroll()
            .bg(rgb(SURFACE))
            .text_color(rgb(TEXT))
            .p_5();
        let Some(owner) = self.player.upgrade() else {
            return view;
        };
        let player = owner.read(cx);
        let main = self.main;
        let playback = section("播放")
            .child(choices(
                main,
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
                main,
                "播放倍速",
                player.library.speed,
                SPEEDS.map(|speed| (speed, format!("{speed}×"))),
                true,
                |player, speed, _, cx| player.change_speed(speed, cx),
            ))
            .child(choices(
                main,
                "每张图片停留时间",
                player.slide_seconds,
                slideshow::INTERVALS.map(|seconds| (seconds, format!("{seconds} 秒"))),
                true,
                |player, seconds, _, _| player.set_slide_seconds(seconds),
            ));
        let display = section("画面与窗口")
            .child(choices(
                main,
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
                main,
                "画面尺寸",
                player.actual_size,
                [(false, "适应窗口"), (true, "原始尺寸")],
                player.frame.is_some() && player.playback.video && !player.album_art,
                |player, _, window, cx| player.toggle_actual_size(window, cx),
            ))
            .child(choices(
                main,
                "主窗口置顶",
                player.topmost,
                [(false, "关闭"), (true, "开启")],
                true,
                |_, _, window, cx| window.dispatch_action(Box::new(ToggleTopmost), cx),
            ));
        let mut subtitles = section("字幕与音频").child(choices(
            main,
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
                            this.on_click(move |_, window, cx| {
                                let _ = main
                                    .update(cx, |player, _, cx| player.adjust(property, -step, cx));
                                window.refresh();
                            })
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
                            this.on_click(move |_, window, cx| {
                                let _ = main
                                    .update(cx, |player, _, cx| player.adjust(property, step, cx));
                                window.refresh();
                            })
                        }),
                    ),
            );
        }
        let editable = !player.smart.busy();
        let smart = section("智能字幕")
            .child(choices(
                main,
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
                main,
                "字幕输出",
                player.smart.output,
                [Output::Original, Output::Chinese, Output::Bilingual]
                    .map(|value| (value, value.label())),
                editable,
                |player, value, _, _| player.smart.output = value,
            ))
            .when(player.smart.output != Output::Original, |this| {
                this.child(choices(
                    main,
                    "翻译引擎",
                    player.smart.translation,
                    [Translation::Ollama, Translation::DeepSeek]
                        .map(|value| (value, value.label())),
                    editable,
                    |player, value, _, _| player.smart.translation = value,
                ))
            });
        view = view.child(
            div()
                .flex()
                .flex_col()
                .gap_5()
                .children([playback, display, subtitles, smart]),
        );
        view
    }
}

fn section(label: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .border_1()
        .border_color(rgb(BORDER))
        .rounded_lg()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
}

fn choices<T: Copy + 'static>(
    main: WindowHandle<Player>,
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
                            this.on_click(move |_, window, cx| {
                                let _ = main.update(cx, |player, window, cx| {
                                    apply(player, value, window, cx)
                                });
                                window.refresh();
                            })
                        },
                    )
                }),
        )
}

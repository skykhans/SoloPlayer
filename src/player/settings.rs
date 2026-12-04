use gpui::{KeyDownEvent, Keystroke, rgba};

use super::shortcuts::{self, GROUPS, SHORTCUTS};
use super::*;
use crate::library::{SnapshotFormat, SnapshotMode};
use crate::speech::{LANGUAGES, Output, Translation};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Playback,
    Subtitles,
    Shortcuts,
    Cache,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Playback => "播放与画面",
            Self::Subtitles => "字幕与音频",
            Self::Shortcuts => "快捷键",
            Self::Cache => {
                if cfg!(target_os = "windows") {
                    "文件与缓存"
                } else {
                    "缓存"
                }
            }
        }
    }
}

pub(super) struct Settings {
    page: Page,
    focus: FocusHandle,
    start_on_login: Option<bool>,
    login_error: Option<String>,
    association_error: Option<String>,
    cache_bytes: u64,
    shortcut_group: usize,
    editing_shortcut: Option<&'static str>,
    shortcut_error: Option<String>,
}

impl Settings {
    pub(super) fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }
}

impl Player {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Page::General, window, cx);
    }

    pub(super) fn open_shortcut_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Page::Shortcuts, window, cx);
    }

    pub(super) fn open_subtitle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Page::Subtitles, window, cx);
    }

    fn show_settings(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays(window);
        if let Some(settings) = self.settings.as_mut() {
            settings.page = page;
            settings.editing_shortcut = None;
            settings.shortcut_error = None;
            settings.focus.focus(window);
            cx.notify();
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        let status = desktop::starts_on_login();
        self.settings = Some(Settings {
            page,
            focus,
            start_on_login: status.as_ref().ok().copied(),
            login_error: status
                .err()
                .map(|error| format!("无法读取开机自启状态 · {error}")),
            association_error: None,
            cache_bytes: 0,
            shortcut_group: 0,
            editing_shortcut: None,
            shortcut_error: None,
        });
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    pub(super) fn cache_settings_open(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.page == Page::Cache)
    }

    fn capture_shortcut(&mut self, id: &str, stroke: &Keystroke, cx: &mut Context<Self>) {
        let settings = self.settings.as_mut().unwrap();
        if stroke.key == "escape" {
            settings.editing_shortcut = None;
            settings.shortcut_error = None;
            cx.notify();
            return;
        }
        if stroke.key.is_empty()
            || stroke.key.chars().any(char::is_whitespace)
            || matches!(
                stroke.key.as_str(),
                "control" | "shift" | "alt" | "platform" | "function" | "cmd" | "win"
            )
        {
            return;
        }
        let key = stroke.unparse();
        if cfg!(target_os = "macos") && key == "cmd-q" {
            settings.shortcut_error = Some("Command + Q 用于退出应用".into());
        } else if let Some(conflict) = SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.id != id && shortcut.matches(stroke, &self.library))
        {
            settings.shortcut_error = Some(format!(
                "{}已用于{}",
                shortcuts::label(&key),
                conflict.label
            ));
        } else {
            let shortcut = SHORTCUTS.iter().find(|shortcut| shortcut.id == id).unwrap();
            if key == shortcut.default {
                self.library.shortcuts.remove(id);
            } else {
                self.library.shortcuts.insert(id.into(), key);
            }
            settings.editing_shortcut = None;
            settings.shortcut_error = None;
            shortcuts::bind(&self.library, cx);
            self.save_library();
        }
        cx.notify();
    }

    fn reset_page_defaults(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = Library::default();
        match page {
            Page::General => {
                self.library.clear_history_on_exit = defaults.clear_history_on_exit;
                self.library.close_to_tray = defaults.close_to_tray;
                self.library.detect_clipboard_links = defaults.detect_clipboard_links;
                self.library.incognito = defaults.incognito;
            }
            Page::Playback => {
                self.library.seek_forward = defaults.seek_forward;
                self.library.seek_backward = defaults.seek_backward;
                self.library.remember_position = defaults.remember_position;
                self.library.exact_seek = defaults.exact_seek;
                self.library.pause_when_minimized = defaults.pause_when_minimized;
                self.set_play_order(defaults.play_order, cx);
                self.change_speed(defaults.speed, cx);
                self.set_slide_seconds(slideshow::INTERVALS[1]);
                self.reset_picture(window, cx);
                self.library.snapshot_directory = None;
                self.library.snapshot_format = defaults.snapshot_format;
                self.library.snapshot_mode = defaults.snapshot_mode;
            }
            Page::Subtitles => {
                let _ = self.control(cx, |media| {
                    media.set_subtitle_language(&defaults.subtitle_language)?;
                    media.set_number(c"sub-scale", 1.0)?;
                    media.set_number(c"sub-pos", 100.0)?;
                    media.set_number(c"sub-delay", 0.0)?;
                    media.set_number(c"audio-delay", 0.0)
                });
                self.library.subtitle_language = defaults.subtitle_language;
                if !self.smart.busy() {
                    self.smart.language = 0;
                    self.smart.output = Output::Original;
                    self.smart.translation = Translation::default();
                }
            }
            Page::Shortcuts => {
                self.library.shortcuts.clear();
                if let Some(settings) = self.settings.as_mut() {
                    settings.editing_shortcut = None;
                    settings.shortcut_error = None;
                }
                shortcuts::bind(&self.library, cx);
            }
            Page::Cache => {
                if self.library.cache_directory.is_some() {
                    self.clear_bt_cache(window, cx);
                }
                self.library.cache_directory = None;
                self.library.associated_extensions = defaults.associated_extensions;
            }
        }
        self.save_library();
        cx.notify();
    }

    fn shortcut_settings(&self, settings: &Settings, cx: &Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_5()
                    .border_b_1()
                    .border_color(gpui::rgba(0xffffff14))
                    .children(GROUPS.into_iter().enumerate().map(|(index, title)| {
                        let active = index == settings.shortcut_group;
                        div()
                            .id(("shortcut-group", index))
                            .pb_2()
                            .border_b_2()
                            .border_color(if active {
                                rgb(ACCENT)
                            } else {
                                gpui::rgba(0x00000000)
                            })
                            .text_sm()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if active { TEXT } else { MUTED }))
                            .cursor_pointer()
                            .hover(|style| style.text_color(rgb(TEXT)))
                            .child(title)
                            .on_click(cx.listener(move |player, _, _, cx| {
                                let settings = player.settings.as_mut().unwrap();
                                settings.shortcut_group = index;
                                settings.editing_shortcut = None;
                                settings.shortcut_error = None;
                                cx.notify();
                            }))
                    })),
            )
            .when_some(settings.shortcut_error.as_ref(), |this, error| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xffbc9a))
                        .child(error.clone()),
                )
            })
            .child(
                section(GROUPS[settings.shortcut_group]).children(
                    SHORTCUTS
                        .iter()
                        .filter(|shortcut| shortcut.group == settings.shortcut_group)
                        .map(|shortcut| {
                            let id = shortcut.id;
                            let editing = settings.editing_shortcut == Some(id);
                            let key = shortcuts::label(shortcut.key(&self.library));
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .text_sm()
                                .child(shortcut.label)
                                .child(if shortcut.default == "escape" {
                                    div()
                                        .px_3()
                                        .text_color(rgb(MUTED))
                                        .child(key)
                                        .into_any_element()
                                } else {
                                    styled_button(id, ButtonState::selected(editing))
                                        .min_w(px(108.0))
                                        .child(if editing {
                                            "按新快捷键 · Esc 取消".into()
                                        } else {
                                            key
                                        })
                                        .on_click(cx.listener(move |player, _, window, cx| {
                                            let settings = player.settings.as_mut().unwrap();
                                            settings.editing_shortcut = Some(id);
                                            settings.shortcut_error = None;
                                            settings.focus.focus(window);
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                })
                        }),
                ),
            )
            .when_some(self.library_error.as_ref(), |this, error| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xffbc9a))
                        .child(error.clone()),
                )
            })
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
            Page::Shortcuts => self.shortcut_settings(settings, cx),
            Page::Cache => self.cache_settings(settings, cx),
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
            .key_context("Settings")
            .track_focus(&settings.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|player, _, window, cx| player.close_settings(window, cx)),
            )
            .on_key_down(cx.listener(|player, event: &KeyDownEvent, window, cx| {
                if let Some(id) = player
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.editing_shortcut)
                {
                    if !event.is_held {
                        player.capture_shortcut(id, &event.keystroke, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" {
                    player.close_settings(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(px(736.0))
                    .h(px(470.0))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .overflow_hidden()
                    .rounded_xl()
                    .border_1()
                    .border_color(gpui::rgba(0xffffff1a))
                    .text_color(rgb(TEXT))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w(px(132.0))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .rounded_l_xl()
                            .bg(gpui::rgba(0x1b1b1ed8))
                            .border_r_1()
                            .border_color(gpui::rgba(0xffffff10))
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
                                    Page::Shortcuts,
                                    Page::Cache,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, item)| {
                                    let active = page == item;
                                    button(
                                        ("settings-page", index),
                                        if active {
                                            ButtonState::ActiveTransparent
                                        } else {
                                            ButtonState::Transparent
                                        },
                                    )
                                    .justify_start()
                                    .px_2()
                                    .when(active, |this| {
                                        this.bg(gpui::rgba(0xf4a26124))
                                    })
                                    .when(!active, |this| {
                                        this.hover(|style| style.bg(gpui::rgba(0xffffff10)))
                                    })
                                    .child(item.label())
                                    .on_click(cx.listener(
                                        move |player, _, _, cx| {
                                            let settings = player.settings.as_mut().unwrap();
                                            settings.page = item;
                                            settings.editing_shortcut = None;
                                            settings.shortcut_error = None;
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
                            .bg(gpui::rgba(0x141416d4))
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
                                    .pb_4()
                                    .child(content),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .px_6()
                                    .py_3()
                                    .border_t_1()
                                    .border_color(gpui::rgba(0xffffff10))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        styled_button("reset-page-defaults", ButtonState::Default)
                                            .gap_1p5()
                                            .child(Icon::Replay.element(TEXT).size(px(15.0)))
                                            .child("恢复默认设置")
                                            .on_click(cx.listener(move |player, _, window, cx| {
                                                player.reset_page_defaults(page, window, cx);
                                            })),
                                    ),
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

    fn cache_settings(&self, settings: &Settings, cx: &Context<Self>) -> gpui::Div {
        let thumbnails = self.thumbnails.cached_bytes();
        let torrent = self
            .torrent
            .as_ref()
            .map_or(0, torrent::Worker::cached_bytes);
        let clearable = self.torrent.is_some();
        let list = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                section("BT 缓存目录").child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().truncate().text_sm().child(
                                self.library
                                    .cache_directory
                                    .clone()
                                    .unwrap_or_else(std::env::temp_dir)
                                    .display()
                                    .to_string(),
                            ),
                        )
                        .child(
                            styled_button("choose-cache-directory", ButtonState::Default)
                                .child("更换")
                                .on_click(cx.listener(|player, _, window, cx| {
                                    player.choose_settings_directory(true, window, cx);
                                })),
                        ),
                ),
            )
            .child(
                section("缩略图").child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .text_sm()
                        .child(format!("{:.2} MB", thumbnails as f64 / 1_000_000.0))
                        .child(
                            styled_button("clear-thumbnail-cache", thumbnails.gt(&0).into())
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
                        .text_sm()
                        .child(format!("{:.2} MB", torrent as f64 / 1_000_000.0))
                        .child(
                            styled_button("clear-bt-cache", clearable.into())
                                .child("停止 BT 播放并清除")
                                .when(clearable, |this| {
                                    this.on_click(cx.listener(|player, _, window, cx| {
                                        player.clear_bt_cache(window, cx);
                                        cx.notify();
                                    }))
                                }),
                        ),
                ),
            );
        #[cfg(target_os = "windows")]
        let list = list.child(self.association_settings(settings, cx));
        #[cfg(not(target_os = "windows"))]
        let _ = settings;
        list
    }

    fn clear_bt_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.torrent.is_some() {
            self.save_library();
            self.reset_media(window, cx);
            self.close_mini(cx);
            self.error = None;
            if let Some(settings) = &self.settings {
                settings.focus.focus(window);
            }
        }
    }

    fn choose_settings_directory(
        &mut self,
        cache: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog_open > 0 {
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if cache {
                    "选择 BT 缓存目录"
                } else {
                    "选择截图保存目录"
                }
                .into(),
            ),
        });
        self.dialog_open += 1;
        cx.spawn_in(window, async move |view, cx| {
            let selection = selection.await;
            let _ = view.update_in(cx, |player, window, cx| {
                player.dialog_open = player.dialog_open.saturating_sub(1);
                if let Ok(Ok(Some(paths))) = selection
                    && let Some(path) = paths.into_iter().next()
                {
                    if cache {
                        if player.library.cache_directory.as_ref() != Some(&path) {
                            player.clear_bt_cache(window, cx);
                        }
                        player.library.cache_directory = Some(path);
                    } else {
                        player.library.snapshot_directory = Some(path);
                    }
                    player.save_library();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn snapshot_settings(&self, cx: &Context<Self>) -> gpui::Div {
        section("截图")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(
                        self.library.snapshot_directory.as_ref().map_or_else(
                            || "当前文件目录".to_owned(),
                            |path| path.display().to_string(),
                        ),
                    ))
                    .child(
                        styled_button("choose-snapshot-directory", ButtonState::Default)
                            .child("更换")
                            .on_click(cx.listener(|player, _, window, cx| {
                                player.choose_settings_directory(false, window, cx);
                            })),
                    ),
            )
            .child(choices(
                cx,
                "保存格式",
                self.library.snapshot_format,
                [(SnapshotFormat::Png, "PNG"), (SnapshotFormat::Jpeg, "JPEG")],
                true,
                |player, format, _, _| {
                    player.library.snapshot_format = format;
                    player.save_library();
                },
            ))
            .child(choices(
                cx,
                "截图方式",
                self.library.snapshot_mode,
                [
                    (SnapshotMode::SaveAs, "另存为"),
                    (SnapshotMode::Copy, "复制到剪贴板"),
                    (SnapshotMode::SaveAndCopy, "保存并复制"),
                ],
                true,
                |player, mode, _, _| {
                    player.library.snapshot_mode = mode;
                    player.save_library();
                },
            ))
    }

    #[cfg(target_os = "windows")]
    fn association_settings(&self, settings: &Settings, cx: &Context<Self>) -> gpui::Div {
        use crate::library::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS};

        let all = || VIDEO_EXTENSIONS.iter().chain(AUDIO_EXTENSIONS);
        section("默认播放器")
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child("选择要注册的格式，再到 Windows 默认应用确认。"),
            )
            .child(
                div().flex().flex_wrap().gap_1().children(
                    ["全选", "全不选", "视频", "音频"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            styled_button(("association-filter", index), ButtonState::Default)
                                .child(label)
                                .on_click(cx.listener(move |player, _, _, cx| {
                                    let formats = match index {
                                        0 => all().copied().collect(),
                                        1 => Vec::new(),
                                        2 => VIDEO_EXTENSIONS.to_vec(),
                                        _ => AUDIO_EXTENSIONS.to_vec(),
                                    };
                                    player.library.associated_extensions =
                                        formats.into_iter().map(str::to_owned).collect();
                                    player.save_library();
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .children(
                [("视频", VIDEO_EXTENSIONS), ("音频", AUDIO_EXTENSIONS)]
                    .into_iter()
                    .map(|(label, formats)| {
                        section(label).child(div().flex().flex_wrap().gap_1().children(
                            formats.iter().copied().map(|format| {
                                let selected = self
                                    .library
                                    .associated_extensions
                                    .iter()
                                    .any(|ext| ext == format);
                                styled_button(
                                    SharedString::from(format!("association-{format}")),
                                    ButtonState::selected(selected),
                                )
                                .child(format!(".{format}"))
                                .on_click(cx.listener(
                                    move |player, _, _, cx| {
                                        if selected {
                                            player
                                                .library
                                                .associated_extensions
                                                .retain(|ext| ext != format);
                                        } else {
                                            player
                                                .library
                                                .associated_extensions
                                                .push(format.to_owned());
                                        }
                                        player.save_library();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ))
                    }),
            )
            .child(
                div().flex().child(
                    styled_button("manage-associations", ButtonState::Default)
                        .child("打开默认应用")
                        .on_click(cx.listener(|player, _, _, cx| {
                            let Some(settings) = player.settings.as_mut() else {
                                return;
                            };
                            match desktop::register_file_associations(
                                &player.library.associated_extensions,
                            ) {
                                Ok(()) => {
                                    settings.association_error = None;
                                    cx.open_url(
                                        "ms-settings:defaultapps?registeredAppUser=Solo%20Player",
                                    );
                                }
                                Err(error) => {
                                    settings.association_error =
                                        Some(format!("无法注册文件关联 · {error}"));
                                }
                            }
                            cx.notify();
                        })),
                ),
            )
            .when_some(settings.association_error.as_ref(), |this, error| {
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
                section("启动时").child({
                    let enabled = settings.start_on_login.is_some();
                    option(
                        "start-on-login",
                        "开机自启",
                        settings.start_on_login == Some(true),
                        false,
                    )
                    .when(!enabled, |this| {
                        this.cursor_default().hover(|style| style.text_color(rgb(MUTED)))
                    })
                    .when(enabled, |this| {
                        this.on_click(cx.listener(|player, _, _, cx| {
                            let Some(settings) = player.settings.as_mut() else {
                                return;
                            };
                            let enabled = settings.start_on_login == Some(false);
                            match desktop::set_start_on_login(enabled) {
                                Ok(()) => {
                                    settings.start_on_login = Some(enabled);
                                    settings.login_error = None;
                                }
                                Err(error) => {
                                    settings.login_error =
                                        Some(format!("无法修改开机自启 · {error}"))
                                }
                            }
                            cx.notify();
                        }))
                    })
                }),
            )
            .child(
                section("播放记录")
                    .child(
                        option(
                            "incognito-playback",
                            "无痕播放（不记录播放历史）",
                            prefs.incognito,
                            false,
                        )
                        .on_click(cx.listener(|player, _, _, cx| {
                            player.library.incognito = !player.library.incognito;
                            player.save_library();
                            cx.notify();
                        })),
                    )
                    .child(
                        option(
                            "clear-history-on-exit",
                            "退出时清除本地播放记录",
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
                settings.login_error.as_ref().or(self.library_error.as_ref()),
                |this, error| {
                    this.child(div().text_sm().text_color(rgb(ACCENT)).child(error.clone()))
                },
            )
    }

    fn playback_settings(&self, cx: &Context<Self>) -> gpui::Div {
        let player = self;
        let steps = [3_u32, 5, 10, 15, 30].map(|seconds| (seconds, format!("{seconds} 秒")));
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                section("快进与快退").child(choices(
                    cx,
                    "快进/快退步长",
                    self.library.seek_forward,
                    steps,
                    true,
                    |player, seconds, _, _| {
                        player.library.seek_forward = seconds;
                        player.library.seek_backward = seconds;
                        player.save_library();
                    },
                )),
            )
            .child(
                section("播放进度")
                    .child(
                        option(
                            "remember-position",
                            "记住播放进度",
                            self.library.remember_position,
                            false,
                        )
                        .on_click(cx.listener(|player, _, _, cx| {
                            player.library.remember_position = !player.library.remember_position;
                            player.save_library();
                            cx.notify();
                        })),
                    )
                    .child(
                        option("exact-seek", "精确跳转", self.library.exact_seek, false).on_click(
                            cx.listener(|player, _, _, cx| {
                                player.library.exact_seek = !player.library.exact_seek;
                                player.save_library();
                                cx.notify();
                            }),
                        ),
                    )
                    .when(cfg!(target_os = "windows"), |this| {
                        this.child(
                            option(
                                "pause-when-minimized",
                                "最小化时暂停",
                                self.library.pause_when_minimized,
                                false,
                            )
                            .on_click(cx.listener(
                                |player, _, _, cx| {
                                    player.library.pause_when_minimized =
                                        !player.library.pause_when_minimized;
                                    player.save_library();
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .child(
                section("播放")
                    .child(choices(
                        cx,
                        "播放模式",
                        player.queue.order,
                        PlayOrder::ALL.map(|order| (order, order.label())),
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
                        player.library.slide_seconds,
                        slideshow::INTERVALS.map(|seconds| (seconds, format!("{seconds} 秒"))),
                        true,
                        |player, seconds, _, _| {
                            player.set_slide_seconds(seconds);
                            player.save_library();
                        },
                    )),
            )
            .child(
                section("画面与窗口")
                    .child(choices(
                        cx,
                        "画面比例",
                        player.library.aspect_ratio,
                        AspectRatio::ALL.map(|ratio| (ratio, ratio.label())),
                        true,
                        |player, ratio, window, cx| player.set_aspect_ratio(ratio, window, cx),
                    ))
                    .child(choices(
                        cx,
                        "画面尺寸",
                        player.actual_size,
                        [(false, "适应窗口"), (true, "原始尺寸")],
                        player.is_active_video(),
                        |player, actual, window, cx| {
                            if player.actual_size != actual {
                                player.toggle_actual_size(window, cx);
                            }
                        },
                    )),
            )
            .child(self.snapshot_settings(cx))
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
                player.playback.ready
                    && ((player.playback.video && !player.album_art) || property == c"audio-delay")
            });
            subtitles = subtitles.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(div().flex_1().child(label))
                    .child(
                        stepper_button(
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
                                |media| {
                                    let value = media.number(property) * multiplier;
                                    let value = if value.abs() < 0.5 { 0.0 } else { value };
                                    format!("{value:.0}{unit}")
                                },
                            )),
                    )
                    .child(
                        stepper_button(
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
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .border_1()
        .border_color(gpui::rgba(0xffffff12))
        .bg(gpui::rgba(0xffffff05))
        .child(
            div()
                .pb_1p5()
                .border_b_1()
                .border_color(gpui::rgba(0xffffff0c))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child(label),
        )
}

fn stepper_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let state: ButtonState = enabled.into();
    let label = label.into();
    styled_button(id, state)
        .w(px(30.0))
        .px_0()
        .child(icon.element(state.color()).size(px(16.0)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone())).into())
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
        .items_center()
        .gap_2()
        .child(div().w(px(96.0)).flex_none().text_sm().child(label))
        .child(
            div().flex_1().min_w_0().flex().flex_wrap().gap_1p5().children(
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
                        styled_button((label, index), state).child(text.into()).when(
                            enabled && !is_selected,
                            |this| {
                                this.on_click(cx.listener(move |player, _, window, cx| {
                                    apply(player, value, window, cx);
                                    cx.notify();
                                }))
                            },
                        )
                    }),
            ),
        )
}

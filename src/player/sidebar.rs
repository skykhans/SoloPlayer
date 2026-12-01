use gpui::{App, InteractiveElement, StatefulInteractiveElement, Window};

use super::*;
use crate::library::PlayOrder;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Queue,
    History,
    Audio,
    Chapters,
    Info,
    Settings,
}

impl Page {
    fn details(self) -> (Icon, &'static str) {
        match self {
            Self::Queue => (Icon::List, "播放列表"),
            Self::History => (Icon::History, "播放历史"),
            Self::Audio => (Icon::Audio, "音轨"),
            Self::Chapters => (Icon::Chapters, "章节"),
            Self::Info => (Icon::Info, "媒体信息"),
            Self::Settings => (Icon::Settings, "设置"),
        }
    }
}

impl Player {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, title) = self.page.details();
        div()
            .w(px(270.0))
            .flex_none()
            .min_h_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .child(
                div().flex().justify_between().p_3().children(
                    [
                        Page::Queue,
                        Page::History,
                        Page::Audio,
                        Page::Chapters,
                        Page::Info,
                        Page::Settings,
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, page)| {
                        let (icon, title) = page.details();
                        icon_button(
                            ("panel-page", index),
                            icon,
                            title,
                            ButtonState::selected(self.page == page),
                        )
                        .on_click(cx.listener(move |player, _, _, cx| {
                            player.page = page;
                            cx.notify();
                        }))
                    }),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_h(px(44.0))
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(match self.page {
                        Page::Queue => self.queue_actions(cx),
                        Page::History => div().child(panel_button(
                            "history-clear",
                            Icon::Trash,
                            "清除播放历史",
                            !self.library.history.is_empty(),
                            cx,
                            |player, _, cx| {
                                player.track_history = false;
                                player.library.history.clear();
                                player.save_library();
                                cx.notify();
                            },
                        )),
                        _ => div(),
                    }),
            )
            .child(
                div()
                    .id(("sidebar-rows", self.page as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .child(match self.page {
                        Page::Queue => self.queue_rows(cx),
                        Page::History => self.history_rows(cx),
                        _ => self.media_rows(cx),
                    }),
            )
    }

    fn queue_actions(&self, cx: &mut Context<Self>) -> gpui::Div {
        let (order_icon, order_name) = match self.queue.order {
            PlayOrder::InOrder => (Icon::List, "顺序播放"),
            PlayOrder::Single => (Icon::PlayOnce, "单项播放"),
            PlayOrder::RepeatOne => (Icon::RepeatOne, "单项循环"),
            PlayOrder::RepeatAll => (Icon::Repeat, "列表循环"),
            PlayOrder::Shuffle => (Icon::Shuffle, "随机播放"),
        };
        div().flex().children([
            panel_button(
                "queue-add",
                Icon::Plus,
                "添加文件",
                true,
                cx,
                |player, window, cx| player.pick(Picker::Append, window, cx),
            ),
            panel_button(
                "queue-folder",
                Icon::Folder,
                "导入文件夹",
                true,
                cx,
                |player, window, cx| player.pick(Picker::Folder, window, cx),
            ),
            panel_button(
                "queue-order",
                order_icon,
                format!("当前：{order_name} · 点击切换播放模式"),
                ButtonState::selected(self.queue.order != PlayOrder::InOrder),
                cx,
                |player, _, cx| {
                    player.queue.order = player.queue.order.cycle();
                    player.save_library();
                    cx.notify();
                },
            ),
            panel_button(
                "queue-clear",
                Icon::Trash,
                "清空播放列表",
                !self.queue.items.is_empty(),
                cx,
                |player, _, cx| {
                    player.queue.items.clear();
                    player.queue.current = None;
                    cx.notify();
                },
            ),
        ])
    }

    fn queue_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .when(self.queue.items.is_empty(), |this| {
                this.child(empty("打开媒体或拖放文件到窗口"))
            })
            .children(self.queue.items.iter().enumerate().map(|(index, entry)| {
                let current = self.queue.current == Some(index);
                row(("queue-row", index), current)
                    .on_click(
                        cx.listener(move |player, event: &gpui::ClickEvent, window, cx| {
                            if event.click_count() == 2 {
                                player.play_item(index, true, window, cx);
                            }
                        }),
                    )
                    .child(panel_button(
                        ("queue-play", index),
                        Icon::Play,
                        "播放此项",
                        ButtonState::selected(current),
                        cx,
                        move |player, window, cx| player.play_item(index, true, window, cx),
                    ))
                    .child(row_label(
                        entry.label(),
                        current.then(|| "当前媒体".to_owned()),
                    ))
                    .child(panel_button(
                        ("queue-up", index),
                        Icon::Up,
                        "向上移动",
                        index > 0,
                        cx,
                        move |player, _, cx| {
                            player.queue.move_item(index, -1);
                            cx.notify();
                        },
                    ))
                    .child(panel_button(
                        ("queue-down", index),
                        Icon::Down,
                        "向下移动",
                        index + 1 < self.queue.items.len(),
                        cx,
                        move |player, _, cx| {
                            player.queue.move_item(index, 1);
                            cx.notify();
                        },
                    ))
                    .child(panel_button(
                        ("queue-remove", index),
                        Icon::Trash,
                        "移出播放列表",
                        true,
                        cx,
                        move |player, _, cx| {
                            player.queue.remove(index);
                            cx.notify();
                        },
                    ))
            }))
    }

    fn history_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .when_some(self.library_error.clone(), |this, error| {
                this.child(empty(error))
            })
            .when(self.library.history.is_empty(), |this| {
                this.child(empty("已播放的媒体会出现在这里"))
            })
            .children(
                self.library
                    .history
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let resume = entry.source.clone();
                        let restart = entry.source.clone();
                        let remove = entry.source.clone();
                        row(
                            ("history-row", index),
                            self.source
                                .as_ref()
                                .is_some_and(|source| source.same_history_entry(&entry.source)),
                        )
                        .child(row_label(
                            entry.source.label(),
                            (!entry.source.is_photo()).then(|| {
                                format!("{} / {}", clock(entry.seconds), clock(entry.duration))
                            }),
                        ))
                        .child(panel_button(
                            ("history-resume", index),
                            Icon::Play,
                            "继续播放",
                            true,
                            cx,
                            move |player, window, cx| {
                                player.play_history(&resume, true, window, cx);
                            },
                        ))
                        .child(panel_button(
                            ("history-restart", index),
                            Icon::Replay,
                            "从头播放",
                            true,
                            cx,
                            move |player, window, cx| {
                                player.play_history(&restart, false, window, cx);
                            },
                        ))
                        .child(panel_button(
                            ("history-remove", index),
                            Icon::Trash,
                            "删除此记录",
                            true,
                            cx,
                            move |player, _, cx| {
                                if player
                                    .source
                                    .as_ref()
                                    .is_some_and(|source| source.same_history_entry(&remove))
                                {
                                    player.track_history = false;
                                }
                                player.library.remove_history(&remove);
                                player.save_library();
                                cx.notify();
                            },
                        ))
                    }),
            )
    }

    fn play_history(
        &mut self,
        source: &Source,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Source::File(path) = source
            && source.is_photo()
            && let Some(folder) = path.parent()
        {
            self.open_album(folder, resume, window, cx);
            return;
        }
        let index = self.queue.add(source.clone());
        self.play_item(index, resume, window, cx);
    }

    fn media_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        match self.page {
            Page::Audio => div()
                .when(self.audio_tracks.is_empty(), |this| {
                    this.child(empty("当前媒体没有音轨"))
                })
                .children(self.audio_tracks.iter().map(|track| {
                    let id = track.id;
                    row(("audio-track", id as u64), track.selected)
                        .cursor_pointer()
                        .on_click(cx.listener(move |player, _, _, cx| player.select_audio(id, cx)))
                        .child(row_label(
                            track.label.clone(),
                            track.selected.then(|| "正在使用".into()),
                        ))
                })),
            Page::Chapters => div()
                .when(self.chapters.is_empty(), |this| {
                    this.child(empty("当前媒体没有章节"))
                })
                .when(!self.chapters.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .justify_end()
                            .child(panel_button(
                                "chapter-prev",
                                Icon::Previous,
                                "上一章 · [",
                                true,
                                cx,
                                |player, _, cx| player.step_chapter(-1, cx),
                            ))
                            .child(panel_button(
                                "chapter-next",
                                Icon::Next,
                                "下一章 · ]",
                                true,
                                cx,
                                |player, _, cx| player.step_chapter(1, cx),
                            )),
                    )
                })
                .children(self.chapters.iter().enumerate().map(|(index, chapter)| {
                    let seconds = chapter.seconds;
                    let current = self.playback.position >= seconds
                        && self
                            .chapters
                            .get(index + 1)
                            .is_none_or(|next| self.playback.position < next.seconds);
                    row(("chapter", index), current)
                        .cursor_pointer()
                        .on_click(cx.listener(move |player, _, _, cx| player.seek(seconds, cx)))
                        .child(row_label(chapter.title.clone(), Some(clock(seconds))))
                })),
            Page::Info => {
                let metadata = &self.metadata;
                let duration = self.playback.ready.then(|| clock(self.playback.duration));
                div()
                    .when(!self.playback.ready, |this| this.child(empty("暂无媒体")))
                    .children(
                        [
                            (
                                "文件",
                                self.playback
                                    .ready
                                    .then(|| self.name.as_ref().map(SharedString::as_str))
                                    .flatten(),
                            ),
                            ("标题", metadata.title.as_deref()),
                            ("艺术家", metadata.artist.as_deref()),
                            ("专辑", metadata.album.as_deref()),
                            ("容器", metadata.container.as_deref()),
                            ("分辨率", metadata.resolution.as_deref()),
                            ("视频编码", metadata.video_codec.as_deref()),
                            ("音频编码", metadata.audio_codec.as_deref()),
                            ("时长", duration.as_deref()),
                        ]
                        .into_iter()
                        .filter_map(|(label, value)| {
                            Some(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_sm()
                                    .child(div().text_xs().text_color(rgb(MUTED)).child(label))
                                    .child(value?.to_owned()),
                            )
                        }),
                    )
            }
            Page::Settings => self.settings(cx),
            _ => unreachable!(),
        }
    }

    fn settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let language = match self.library.subtitle_language.as_str() {
            "zh,zho,chi" => "中文",
            "en,eng" => "英语",
            "ja,jpn" => "日语",
            _ => "自动",
        };
        let aspect_ratios = [
            (AspectRatio::Original, "原始"),
            (AspectRatio::Wide, "16:9"),
            (AspectRatio::Standard, "4:3"),
            (AspectRatio::Square, "1:1"),
            (AspectRatio::Ultrawide, "21:9"),
        ];
        let mut rows = div()
            .child(
                div().child(row_label("画面比例", None)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(aspect_ratios.into_iter().map(|(ratio, label)| {
                            button(
                                ("aspect-ratio", ratio as usize),
                                ButtonState::selected(self.library.aspect_ratio == ratio),
                            )
                            .child(label)
                            .on_click(cx.listener(
                                move |player, _, _, cx| {
                                    player.library.aspect_ratio = ratio;
                                    if player.slide.is_none()
                                        && std::mem::take(&mut player.actual_size)
                                    {
                                        player.redraw = true;
                                    }
                                    player.save_library();
                                    cx.notify();
                                },
                            ))
                        })),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(row_label("首选字幕语言", Some(language.into())))
                    .child(panel_button(
                        "subtitle-language",
                        Icon::Repeat,
                        "切换首选语言",
                        true,
                        cx,
                        |player, _, cx| {
                            let next = match player.library.subtitle_language.as_str() {
                                "" => "zh,zho,chi",
                                "zh,zho,chi" => "en,eng",
                                "en,eng" => "ja,jpn",
                                _ => "",
                            };
                            if player.control(cx, |media| media.set_subtitle_language(next)) {
                                player.library.subtitle_language = next.into();
                                player.save_library();
                            }
                        },
                    )),
            );
        for (index, (label, property, step, multiplier, unit)) in [
            ("字幕大小", c"sub-scale", 0.1, 100.0, "%"),
            ("字幕位置", c"sub-pos", 5.0, 1.0, "%"),
            ("字幕延迟", c"sub-delay", 0.1, 1000.0, " ms"),
            ("音频延迟", c"audio-delay", 0.1, 1000.0, " ms"),
        ]
        .into_iter()
        .enumerate()
        {
            let allowed = self.playback.ready && (self.playback.video || index == 3);
            let value = self
                .media
                .as_ref()
                .filter(|_| allowed)
                .map(|media| format!("{:.0}{unit}", media.number(property) * multiplier));
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .child(row_label(label, value))
                    .child(panel_button(
                        ("setting-less", index),
                        Icon::Minus,
                        format!("减小{label}"),
                        allowed,
                        cx,
                        move |player, _, cx| player.adjust(property, -step, cx),
                    ))
                    .child(panel_button(
                        ("setting-more", index),
                        Icon::Plus,
                        format!("增大{label}"),
                        allowed,
                        cx,
                        move |player, _, cx| player.adjust(property, step, cx),
                    )),
            );
        }
        rows
    }
}

pub(super) fn panel_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    state: impl Into<ButtonState>,
    cx: &mut Context<Player>,
    action: impl Fn(&mut Player, &mut Window, &mut Context<Player>) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let state = state.into();
    let enabled = !matches!(state, ButtonState::Disabled);
    icon_button(id, icon, label, state).when(enabled, |this| {
        this.on_click(cx.listener(move |player, _, window, cx| {
            App::stop_propagation(cx);
            action(player, window, cx);
        }))
    })
}

fn empty(detail: impl Into<SharedString>) -> gpui::Div {
    div()
        .p_3()
        .text_sm()
        .text_color(rgb(MUTED))
        .child(detail.into())
}

fn row(id: impl Into<ElementId>, selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .min_h(px(48.0))
        .rounded_md()
        .px_1()
        .hover(|style| style.bg(rgb(0x222223)))
        .when(selected, |this| this.bg(rgb(SELECTED)))
}

fn row_label(title: impl Into<SharedString>, detail: Option<String>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_1()
        .text_sm()
        .child(div().truncate().child(title.into()))
        .when_some(detail, |this, detail| {
            this.child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(detail),
            )
        })
}

use std::collections::VecDeque;

use gpui::{App, InteractiveElement, StatefulInteractiveElement, Window, uniform_list};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HomePage {
    Overview,
    Recent,
    Files,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Queue,
    History,
    Audio,
    Chapters,
    Info,
}

impl Page {
    fn details(self) -> (Icon, &'static str) {
        match self {
            Self::Queue => (Icon::List, "播放列表"),
            Self::History => (Icon::History, "播放历史"),
            Self::Audio => (Icon::Audio, "音轨"),
            Self::Chapters => (Icon::Chapters, "章节"),
            Self::Info => (Icon::Info, "媒体信息"),
        }
    }
}

const THUMBNAIL_SIZE: (u32, u32) = (320, 180);
const THUMBNAIL_CACHE_SIZE: usize = 64;

#[derive(Default)]
pub(super) struct Thumbnails {
    entries: VecDeque<(Source, Option<Arc<RenderImage>>)>,
    loading: Option<gpui::Task<()>>,
}

impl Thumbnails {
    pub(super) fn cached_bytes(&self) -> usize {
        self.entries
            .iter()
            .filter_map(|(_, image)| image.as_ref()?.as_bytes(0))
            .map(<[u8]>::len)
            .sum()
    }

    pub(super) fn clear(&mut self, window: &mut Window) {
        self.loading = None;
        for (_, image) in self.entries.drain(..) {
            if let Some(image) = image {
                let _ = window.drop_image(image);
            }
        }
    }

    fn image(&mut self, source: &Source) -> Option<Arc<RenderImage>> {
        let index = self
            .entries
            .iter()
            .position(|(key, _)| key.same_media(source))?;
        let entry = self.entries.remove(index)?;
        let image = entry.1.clone();
        self.entries.push_back(entry);
        image
    }

    fn contains(&self, source: &Source) -> bool {
        self.entries.iter().any(|(key, _)| key.same_media(source))
    }

    fn insert(&mut self, source: Source, image: Option<Arc<RenderImage>>, window: &mut Window) {
        if self.entries.len() == THUMBNAIL_CACHE_SIZE
            && let Some((_, Some(old))) = self.entries.pop_front()
        {
            let _ = window.drop_image(old);
        }
        self.entries.push_back((source, image));
    }
}

#[derive(Clone)]
struct QueueDrag {
    source: Source,
    image: Option<Arc<RenderImage>>,
}

impl Render for QueueDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(220.0))
            .rounded_md()
            .bg(rgb(SELECTED))
            .shadow_md()
            .child(thumbnail(self.image.clone(), &self.source))
    }
}

impl Player {
    pub(super) fn sidebar(
        &self,
        reserve_window_controls: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (_, title) = self.page.details();
        div()
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .min_h_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(rgb(BORDER))
            .bg(rgb(STAGE))
            .when(reserve_window_controls, |this| this.pt(px(TOOLBAR_HEIGHT)))
            .child(
                div().flex().justify_between().p_3().children(
                    [
                        Page::Queue,
                        Page::History,
                        Page::Audio,
                        Page::Chapters,
                        Page::Info,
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
            .child(if matches!(self.page, Page::Queue | Page::History) {
                self.thumbnail_list(cx).into_any_element()
            } else {
                div()
                    .id(("sidebar-rows", self.page as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .child(self.media_rows(cx))
                    .into_any_element()
            })
    }

    fn queue_actions(&self, cx: &mut Context<Self>) -> gpui::Div {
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

    fn thumbnail_list(&self, cx: &mut Context<Self>) -> gpui::Div {
        let page = self.page;
        let (count, empty_message) = if page == Page::Queue {
            (self.queue.items.len(), "打开媒体或拖放文件到窗口")
        } else {
            (self.library.history.len(), "已播放的媒体会出现在这里")
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .p_3()
            .when_some(
                self.library_error.clone().filter(|_| page == Page::History),
                |this, error| this.child(empty(error)),
            )
            .when(count == 0, |this| this.child(empty(empty_message)))
            .when(count > 0, |this| {
                this.child(
                    uniform_list(
                        ("thumbnail-list", page as usize),
                        count,
                        cx.processor(move |player, range: std::ops::Range<usize>, window, cx| {
                            range
                                .map(|index| {
                                    let source = if page == Page::Queue {
                                        player.queue.items[index].clone()
                                    } else {
                                        player.library.history[index].source.clone()
                                    };
                                    player.load_thumbnail(&source, window, cx);
                                    let image = player.thumbnails.image(&source);
                                    let card = if page == Page::Queue {
                                        player.queue_card(index, source, image, cx)
                                    } else {
                                        player.history_card(index, source, image, cx)
                                    };
                                    div().w_full().pb_2().child(card)
                                })
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0(),
                )
            })
    }

    pub(super) fn home(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let search = self.home_search.read(cx).text.trim().to_lowercase();
        let page = if search.is_empty() {
            self.home_page
        } else {
            HomePage::Files
        };
        let can_go_back = page != HomePage::Overview || !search.is_empty();
        let collapsed = self.home_rail_collapsed;
        let rail_header = div()
            .h(px(60.0))
            .flex_none()
            .flex()
            .items_center()
            .when(collapsed, |this| this.justify_center())
            .when(!collapsed, |this| this.px_5().gap_2p5())
            .child(
                div()
                    .size(px(28.0))
                    .rounded_full()
                    .bg(rgb(ACCENT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::Play.element(STAGE).size(px(14.0))),
            )
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("Solo Player"),
                )
            });
        let rail_header = make_window_drag_area(rail_header, cx);
        let rail = div()
            .w(px(if collapsed { 64.0 } else { 200.0 }))
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(BORDER))
            .bg(rgb(STAGE))
            .child(rail_header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .pt_2()
                    .children(
                        [
                            (HomePage::Overview, Icon::Home, "首页"),
                            (HomePage::Recent, Icon::History, "最近"),
                            (HomePage::Files, Icon::Folder, "文件"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (target, icon, label))| {
                            nav_item(("home-page", index), icon, label, page == target, collapsed)
                                .on_click(cx.listener(move |player, _, window, cx| {
                                    player.home_page = target;
                                    player.home_search.update(cx, |input, cx| input.clear(cx));
                                    player.focus.focus(window);
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .when(collapsed, |this| this.justify_center())
                    .when(!collapsed, |this| this.px_4())
                    .pb_4()
                    .pt_2()
                    .flex()
                    .child(
                        icon_button_with_size(
                            "toggle-home-navigation",
                            Icon::PanelLeft,
                            if collapsed {
                                "展开导航"
                            } else {
                                "收起导航"
                            },
                            ButtonState::Transparent,
                            px(18.0),
                        )
                        .size(px(34.0))
                        .text_color(rgb(MUTED))
                        .hover(|style| style.bg(rgb(0x1b1b1d)).text_color(rgb(TEXT)))
                        .on_click(cx.listener(|player, _, _, cx| {
                            player.home_rail_collapsed = !player.home_rail_collapsed;
                            cx.notify();
                        })),
                    ),
            );
        let top_bar = div()
            .h(px(TOOLBAR_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_6()
            .child(
                icon_button_with_size(
                    "home-back",
                    Icon::Left,
                    "返回首页",
                    can_go_back,
                    px(16.0),
                )
                .size(px(32.0))
                .rounded_lg()
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(0x131315))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(can_go_back, |this| {
                    this.on_click(cx.listener(|player, _, window, cx| {
                        player.home_page = HomePage::Overview;
                        player.home_search.update(cx, |input, cx| input.clear(cx));
                        player.focus.focus(window);
                        cx.notify();
                    }))
                }),
            )
            .child(
                div()
                    .key_context("HomeSearch")
                    .w(px(264.0))
                    .max_w_full()
                    .h(px(32.0))
                    .px_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(0x131315))
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(
                        |player, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => player.focus.focus(window),
                                "v" if event.keystroke.modifiers.secondary() => {
                                    if let Some(text) =
                                        cx.read_from_clipboard().and_then(|item| item.text())
                                    {
                                        player
                                            .home_search
                                            .update(cx, |input, cx| input.insert(&text, cx));
                                    }
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(Icon::Search.element(MUTED).size(px(15.0)))
                    .child(self.home_search.clone()),
            );
        let top_bar = make_window_drag_area(top_bar, cx);
        let content = match page {
            HomePage::Overview => div()
                .id("home-overview")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px_6()
                .pb_4()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_center()
                                .gap_6()
                                .children([
                                    home_tile("home-open", Icon::FolderPlay, "打开文件", Open),
                                    home_tile("home-link", Icon::Link, "打开链接", OpenLink),
                                    home_tile("home-photos", Icon::Album, "打开图片", OpenPhotos),
                                ]),
                        ),
                )
                .child(self.home_recent(false, window, cx))
                .into_any_element(),
            HomePage::Recent => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px_6()
                .pb_4()
                .child(self.home_recent(true, window, cx))
                .into_any_element(),
            HomePage::Files => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px_6()
                .pb_4()
                .child(self.home_files(&search, cx))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .child(rail)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(top_bar)
                    .child(content),
            )
    }

    pub(super) fn home_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let menu = div()
            .absolute()
            .top(px((TOOLBAR_HEIGHT - 36.0) / 2.0))
            .right(px(WINDOW_CONTROLS_WIDTH))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                icon_button(
                    "home-menu",
                    Icon::List,
                    "应用菜单",
                    ButtonState::Transparent,
                )
                .occlude()
                .on_click(cx.listener(|player, _, _, cx| {
                    player.home_menu_open = !player.home_menu_open;
                    cx.notify();
                })),
            )
            .when(self.home_menu_open, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_full()
                        .right_0()
                        .w(px(136.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .p_1()
                        .bg(rgb(SURFACE))
                        .occlude()
                        .child(
                            button("home-menu-shortcuts", ButtonState::Default)
                                .justify_start()
                                .child("键盘快捷键")
                                .on_click(cx.listener(|player, _, window, cx| {
                                    player.open_shortcut_settings(window, cx);
                                })),
                        )
                        .child(
                            button("home-menu-settings", ButtonState::Default)
                                .justify_start()
                                .child("设置")
                                .on_click(cx.listener(|player, _, window, cx| {
                                    player.open_settings(window, cx);
                                })),
                        ),
                )
            });
        if self.home_menu_open {
            div()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|player, _, _, cx| {
                        player.home_menu_open = false;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|player, _, _, cx| {
                        player.home_menu_open = false;
                        cx.notify();
                    }),
                )
                .child(menu)
        } else {
            menu
        }
    }

    fn home_recent(&mut self, full: bool, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let count = self.library.history.len();
        let hidden = self.library.hide_recent;
        div()
            .flex()
            .flex_col()
            .when(full, |this| this.flex_1().min_h_0().gap_3())
            .when(!full, |this| this.flex_none().gap_2p5())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_2()
                    .child(
                        button("show-all-recent", ButtonState::Transparent)
                            .px_0()
                            .gap_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("最近播放")
                            .when(count > 0 && full, |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(MUTED))
                                        .child(count.to_string()),
                                )
                            })
                            .when(!full, |this| {
                                this.child(Icon::Right.element(TEXT).size(px(16.0))).on_click(
                                    cx.listener(|player, _, _, cx| {
                                        player.home_page = HomePage::Recent;
                                        cx.notify();
                                    }),
                                )
                            }),
                    )
                    .child(
                        button("home-hide-recent", ButtonState::Default)
                            .h(px(32.0))
                            .px_3()
                            .gap_1p5()
                            .rounded_lg()
                            .bg(rgb(0x18181a))
                            .border_1()
                            .border_color(rgb(0x252528))
                            .text_color(rgb(MUTED))
                            .hover(|style| style.bg(rgb(0x222225)).text_color(rgb(TEXT)))
                            .child(
                                if hidden { Icon::EyeOff } else { Icon::Eye }
                                    .element(MUTED)
                                    .size(px(15.0)),
                            )
                            .child(if hidden {
                                "显示记录"
                            } else {
                                "隐藏记录"
                            })
                            .on_click(cx.listener(|player, _, _, cx| {
                                player.library.hide_recent = !player.library.hide_recent;
                                player.save_library();
                                cx.notify();
                            })),
                    ),
            )
            .when(!hidden && count == 0, |this| {
                this.child(empty("已播放的媒体会出现在这里"))
            })
            .when(!hidden && count > 0, |this| {
                if full {
                    this.child(
                        uniform_list(
                            "home-recent-list",
                            count,
                            cx.processor(|player, range: std::ops::Range<usize>, window, cx| {
                                range
                                    .map(|index| {
                                        let source = player.library.history[index].source.clone();
                                        player.load_thumbnail(&source, window, cx);
                                        let image = player.thumbnails.image(&source);
                                        div()
                                            .pb_3()
                                            .max_w(px(460.0))
                                            .child(player.home_history_card(index, source, image, cx))
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1()
                        .min_h_0(),
                    )
                } else {
                    this.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_4()
                            .children((0..count.min(3)).map(|index| {
                                let source = self.library.history[index].source.clone();
                                self.load_thumbnail(&source, window, cx);
                                let image = self.thumbnails.image(&source);
                                div()
                                    .flex_1()
                                    .min_w(px(210.0))
                                    .max_w(px(340.0))
                                    .child(self.home_history_card(index, source, image, cx))
                            })),
                    )
                }
            })
    }

    fn home_files(&self, search: &str, cx: &mut Context<Self>) -> gpui::Div {
        let mut matches: Vec<_> = self
            .queue
            .items
            .iter()
            .filter(|source| local_match(source, search))
            .cloned()
            .collect();
        if !self.library.hide_recent {
            for entry in &self.library.history {
                if local_match(&entry.source, search)
                    && !matches
                        .iter()
                        .any(|source| source.same_media(&entry.source))
                {
                    matches.push(entry.source.clone());
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(div().flex().flex_wrap().gap_2().children([
                home_button("files-open", Icon::Folder, "打开文件", Open),
                panel_button(
                    "files-folder",
                    Icon::Plus,
                    "导入文件夹",
                    true,
                    cx,
                    |player, window, cx| player.pick(Picker::Folder, window, cx),
                ),
            ]))
            .when(matches.is_empty(), |this| {
                this.child(empty(if search.is_empty() {
                    "打开或拖入本地媒体"
                } else {
                    "没有匹配的本地媒体"
                }))
            })
            .when(!matches.is_empty(), |this| {
                this.child(
                    uniform_list(
                        "home-files",
                        matches.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|index| {
                                    let source = matches[index].clone();
                                    button(("file-result", index), ButtonState::Default)
                                        .justify_start()
                                        .gap_2()
                                        .child(Icon::Folder.element(MUTED).size(px(16.0)))
                                        .child(div().min_w_0().truncate().child(source.label()))
                                        .on_click(cx.listener(move |player, _, window, cx| {
                                            player.play_history(&source, true, window, cx)
                                        }))
                                })
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0(),
                )
            })
    }

    fn load_thumbnail(&mut self, source: &Source, window: &Window, cx: &mut Context<Self>) {
        if self.dialog_open > 0
            || self.cache_settings_open()
            || self.thumbnails.loading.is_some()
            || self.thumbnails.contains(source)
        {
            return;
        }
        let Source::File(path) = source else { return };
        let path = path.clone();
        let source = source.clone();
        let engine = self.engine.as_ref().ok().cloned();
        self.thumbnails.loading = Some(cx.spawn_in(window, async move |view, cx| {
            let image = cx
                .background_executor()
                .spawn(async move {
                    let frame = if is_photo(&path) {
                        slideshow::decode(&path, Some(THUMBNAIL_SIZE)).ok()
                    } else {
                        engine.and_then(|engine| {
                            crate::preview::file_thumbnail(engine, &path).ok().flatten()
                        })
                    };
                    frame.map(render_image)
                })
                .await;
            let _ = view.update_in(cx, |player, window, cx| {
                player.thumbnails.loading = None;
                player.thumbnails.insert(source, image, window);
                cx.notify();
            });
        }));
    }

    pub(super) fn capture_stream_thumbnail(&mut self, frame: &VideoFrame, window: &mut Window) {
        if !self.cache_settings_open()
            && let Some(source) = &self.source
            && !matches!(source, Source::File(_))
            && !self.thumbnails.contains(source)
        {
            let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
                frame.width,
                frame.height,
                frame.bgra.as_slice(),
            )
            .expect("packed BGRA frame");
            let (width, height) = THUMBNAIL_SIZE;
            let scale = (f64::from(width) / f64::from(frame.width))
                .min(f64::from(height) / f64::from(frame.height))
                .min(1.0);
            let width = (f64::from(frame.width) * scale).round().max(1.0) as u32;
            let height = (f64::from(frame.height) * scale).round().max(1.0) as u32;
            let pixels = image::imageops::resize(
                &pixels,
                width,
                height,
                image::imageops::FilterType::Nearest,
            );
            let image = render_image(VideoFrame {
                width,
                height,
                bgra: pixels.into_raw(),
            });
            self.thumbnails.insert(source.clone(), Some(image), window);
        }
    }

    fn queue_card(
        &self,
        index: usize,
        source: Source,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let target = source.clone();
        let label = source.label();
        thumbnail_card(("queue-row", index), self.queue.current == Some(index))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone().into())).into())
            .on_click(cx.listener(move |player, _, window, cx| {
                player.play_item(index, true, window, cx);
            }))
            .when(self.queue.items.len() > 1, |this| {
                this.on_drag(
                    QueueDrag {
                        source: source.clone(),
                        image: image.clone(),
                    },
                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                )
                .drag_over::<QueueDrag>(move |style, drag, _, _| {
                    if drag.source.same_media(&target) {
                        style
                    } else {
                        style.border_color(rgb(ACCENT))
                    }
                })
                .on_drop(cx.listener(move |player, drag: &QueueDrag, _, cx| {
                    if let Some(from) = player
                        .queue
                        .items
                        .iter()
                        .position(|item| item.same_media(&drag.source))
                        && from != index
                    {
                        player.queue.move_item(from, index);
                        cx.notify();
                    }
                }))
            })
            .child(thumbnail(image, &source))
            .child(card_remove(
                ("queue-remove", index),
                "移出播放列表",
                cx,
                move |player, _, cx| {
                    player.queue.remove(index);
                    cx.notify();
                },
            ))
    }

    fn home_history_card(
        &self,
        index: usize,
        source: Source,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let label = source.label();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.history_card(index, source, image, cx))
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(label),
            )
    }

    fn history_card(
        &self,
        index: usize,
        source: Source,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let entry = &self.library.history[index];
        let label = source.label();
        let resume = source.clone();
        let restart = source.clone();
        let remove = source.clone();
        thumbnail_card(
            ("history-row", index),
            self.source
                .as_ref()
                .is_some_and(|current| current.same_history_entry(&source)),
        )
        .group("history-card")
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone().into())).into())
        .on_click(
            cx.listener(move |player, event: &gpui::ClickEvent, window, cx| {
                player.play_history(&resume, !event.modifiers().shift, window, cx);
            }),
        )
        .child(thumbnail(image, &source))
        .when(
            !source.is_photo()
                && entry.duration.is_finite()
                && entry.duration > 0.0
                && entry.seconds.is_finite(),
            |this| {
                let fraction = (entry.seconds / entry.duration).clamp(0.0, 1.0);
            this.child(
                div()
                    .absolute()
                    .bottom_1()
                    .right_1()
                    .rounded_sm()
                    .px_1()
                    .bg(rgb(STAGE))
                    .text_xs()
                    .text_color(rgb(TEXT))
                    .child(format!(
                        "{} / {}",
                        clock(entry.seconds),
                        clock(entry.duration)
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(3.0))
                    .bg(gpui::rgba(0xffffff28))
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(fraction as f32))
                            .bg(rgb(ACCENT)),
                    ),
            )
        })
        .child(
            div()
                .absolute()
                .top_1()
                .right_1()
                .flex()
                .rounded_md()
                .bg(rgb(STAGE))
                .invisible()
                .group_hover("history-card", |style| style.visible())
                .child(panel_button(
                    ("history-resume", index),
                    Icon::Play,
                    "继续播放",
                    true,
                    cx,
                    move |player, window, cx| player.play_history(&source, true, window, cx),
                ))
                .child(panel_button(
                    ("history-restart", index),
                    Icon::Replay,
                    "从头播放",
                    true,
                    cx,
                    move |player, window, cx| player.play_history(&restart, false, window, cx),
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
                )),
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
        if matches!(source, Source::Torrent(..)) {
            self.play_source(Some(index), source.clone(), resume, window, cx);
        } else {
            self.play_item(index, resume, window, cx);
        }
    }

    pub(super) fn quick_queue(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("选集"))
                    .child(self.queue_actions(cx)),
            )
            .child(
                uniform_list(
                    "quick-queue-rows",
                    self.queue.items.len(),
                    cx.processor(|player, range: std::ops::Range<usize>, window, cx| {
                        range
                            .map(|index| {
                                let source = player.queue.items[index].clone();
                                player.load_thumbnail(&source, window, cx);
                                let image = player.thumbnails.image(&source);
                                let current = player.queue.current == Some(index);
                                button(("quick-queue-item", index), ButtonState::selected(current))
                                    .h(px(66.0))
                                    .w_full()
                                    .justify_start()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .h(px(54.0))
                                            .flex_none()
                                            .rounded_sm()
                                            .overflow_hidden()
                                            .child(thumbnail(image, &source).h_full()),
                                    )
                                    .child(div().min_w_0().truncate().child(source.label()))
                                    .on_click(cx.listener(move |player, _, window, cx| {
                                        player.play_item(index, true, window, cx);
                                    }))
                            })
                            .collect()
                    }),
                )
                .h(px(264.0)),
            )
    }

    pub(super) fn audio_track_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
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
            }))
    }

    fn media_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        match self.page {
            Page::Audio => self.audio_track_rows(cx),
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
            _ => unreachable!(),
        }
    }
}

fn local_match(source: &Source, search: &str) -> bool {
    matches!(source, Source::File(path) | Source::Torrent(torrent::Input::File(path), _)
        if search.is_empty() || path.to_string_lossy().to_lowercase().contains(search))
}

fn make_window_drag_area(element: gpui::Div, cx: &Context<Player>) -> gpui::Div {
    #[cfg(target_os = "windows")]
    {
        element.on_mouse_down(
            MouseButton::Left,
            cx.listener(|player, event: &MouseDownEvent, _, _| {
                player.toolbar_drag = Some(event.position);
            }),
        )
    }
    #[cfg(target_os = "macos")]
    {
        let _ = cx;
        element.on_mouse_down(MouseButton::Left, |_, window, _| {
            tools::start_window_drag(window);
        })
    }
}

fn nav_item(
    id: impl Into<ElementId>,
    icon: Icon,
    label: &'static str,
    selected: bool,
    collapsed: bool,
) -> gpui::Stateful<gpui::Div> {
    let icon_color = if selected { TEXT } else { MUTED };
    if collapsed {
        div()
            .id(id)
            .relative()
            .h(px(44.0))
            .w_full()
            .rounded_lg()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(selected, |this| {
                this.bg(rgb(0x1b1b1d)).child(
                    div()
                        .absolute()
                        .left_0()
                        .w(px(3.0))
                        .h(px(18.0))
                        .rounded_full()
                        .bg(rgb(ACCENT)),
                )
            })
            .when(!selected, |this| this.hover(|style| style.bg(rgb(0x151517))))
            .child(icon.element(icon_color).size(px(18.0)))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(label.into())).into())
    } else {
        div()
            .id(id)
            .relative()
            .h(px(44.0))
            .w_full()
            .px_3p5()
            .rounded_lg()
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .font_weight(if selected {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgb(if selected { TEXT } else { MUTED }))
            .cursor_pointer()
            .when(selected, |this| {
                this.bg(rgb(0x1b1b1d)).child(
                    div()
                        .absolute()
                        .left_0()
                        .w(px(3.0))
                        .h(px(18.0))
                        .rounded_full()
                        .bg(rgb(ACCENT)),
                )
            })
            .when(!selected, |this| {
                this.hover(|style| style.bg(rgb(0x151517)).text_color(rgb(TEXT)))
            })
            .child(icon.element(icon_color).size(px(18.0)))
            .child(label)
    }
}

fn home_button(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    action: impl Action,
) -> gpui::Stateful<gpui::Div> {
    button(id, ButtonState::Default)
        .h(px(48.0))
        .px_4()
        .gap_2()
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon.element(TEXT))
        .child(label)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

fn home_tile(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    action: impl Action,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .w(px(196.0))
        .h(px(196.0))
        .gap_4()
        .rounded_xl()
        .border_1()
        .border_color(rgb(0x222225))
        .bg(rgb(0x18181a))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x212124)).border_color(rgb(0x323236)))
        .child(icon.element(TEXT).size(px(46.0)))
        .child(label)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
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

fn thumbnail_card(id: impl Into<ElementId>, selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .relative()
        .w_full()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(if selected { ACCENT } else { BORDER }))
        .hover(|style| style.border_color(rgb(ACCENT)))
        .cursor_pointer()
}

fn thumbnail(image: Option<Arc<RenderImage>>, source: &Source) -> gpui::Div {
    let icon = match source {
        Source::File(_) if source.is_photo() => Icon::Album,
        Source::File(path)
            if path
                .extension()
                .and_then(|suffix| suffix.to_str())
                .is_some_and(|suffix| {
                    crate::library::AUDIO_EXTENSIONS.contains(&suffix.to_ascii_lowercase().as_str())
                }) =>
        {
            Icon::Audio
        }
        Source::File(_) => Icon::Play,
        _ => Icon::Link,
    };
    div()
        .w_full()
        .h(px(110.0))
        .overflow_hidden()
        .bg(rgb(0x141416))
        .flex()
        .items_center()
        .justify_center()
        .child(match image {
            Some(frame) => img(frame)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => icon.element(MUTED).size(px(26.0)).into_any_element(),
        })
}

fn card_remove(
    id: impl Into<ElementId>,
    label: &'static str,
    cx: &mut Context<Player>,
    action: impl Fn(&mut Player, &mut Window, &mut Context<Player>) + 'static,
) -> gpui::Div {
    div()
        .absolute()
        .top_1()
        .right_1()
        .rounded_md()
        .bg(rgb(STAGE))
        .child(panel_button(id, Icon::Trash, label, true, cx, action))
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

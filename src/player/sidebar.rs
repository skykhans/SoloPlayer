use std::{
    collections::VecDeque,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{App, InteractiveElement, StatefulInteractiveElement, Window, uniform_list};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HomePage {
    Overview,
    Recent,
    Files,
    Index,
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

impl Player {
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

    pub(super) fn home(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let search = self.home_search.read(cx).text.trim().to_lowercase();
        let page = if search.is_empty() {
            self.home_page
        } else if self.home_page == HomePage::Index {
            HomePage::Index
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
                            (HomePage::Index, Icon::FolderPlay, "媒体索引"),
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
                    .when(!collapsed, |this| this.px_3())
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
                        .min_h(px(212.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .gap_6()
                                .children([
                                    home_tile("home-open", Icon::FolderPlay, "打开媒体", Open),
                                    home_tile("home-photos", Icon::Album, "打开图片", OpenPhotos),
                                    home_tile("home-link", Icon::Link, "打开链接", OpenLink),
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
                .pl_6()
                .pr_1()
                .pb_4()
                .child(self.home_recent(true, window, cx))
                .into_any_element(),
            HomePage::Files => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pl_6()
                .pr_1()
                .pb_4()
                .child(self.home_files(&search, window, cx))
                .into_any_element(),
            HomePage::Index => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pl_6()
                .pr_1()
                .pb_4()
                .child(self.home_media_index(&search, window, cx))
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
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        div()
            .flex()
            .flex_col()
            .when(full, |this| this.flex_1().min_h_0().gap_4())
            .when(!full, |this| this.flex_none().gap_2p5())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_2()
                    .when(full, |this| this.pr_4())
                    .child(if full {
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child("最近播放")
                            .when(count > 0, |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(MUTED))
                                        .child(count.to_string()),
                                )
                            })
                            .into_any_element()
                    } else {
                        button("show-all-recent", ButtonState::Transparent)
                            .px_0()
                            .gap_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("最近播放")
                            .child(Icon::Right.element(TEXT).size(px(16.0)))
                            .on_click(cx.listener(|player, _, _, cx| {
                                player.home_page = HomePage::Recent;
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(!full || hidden, |this| {
                                this.child(
                                    home_pill_button(
                                        "home-hide-recent",
                                        if hidden { Icon::EyeOff } else { Icon::Eye },
                                        if hidden { "显示记录" } else { "隐藏记录" },
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |player, _, _, cx| {
                                            player.library.hide_recent =
                                                !player.library.hide_recent;
                                            player.save_library();
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(full, |this| {
                                this.child(
                                    home_pill_button(
                                        "home-clear-recent",
                                        Icon::Trash,
                                        "清空最近播放",
                                        count > 0,
                                    )
                                    .when(count > 0, |this| {
                                        this.on_click(cx.listener(|player, _, _, cx| {
                                            player.track_history = false;
                                            player.library.history.clear();
                                            player.save_library();
                                            cx.notify();
                                        }))
                                    }),
                                )
                            }),
                    ),
            )
            .when(!hidden && count == 0, |this| {
                this.child(empty("已播放的媒体会出现在这里"))
            })
            .when(!hidden && count > 0, |this| {
                let cols = self.home_grid_cols(window);
                if full {
                    let mut today = Vec::new();
                    let mut past_week = Vec::new();
                    let mut earlier = Vec::new();
                    for (index, entry) in self.library.history.iter().enumerate() {
                        if entry.played_at > 0 {
                            let age = now.saturating_sub(entry.played_at);
                            if age < 86_400 {
                                today.push(index);
                            } else if age < 7 * 86_400 {
                                past_week.push(index);
                            } else {
                                earlier.push(index);
                            }
                        } else {
                            earlier.push(index);
                        }
                    }
                    let groups = [("今天", today), ("过去7天", past_week), ("更早", earlier)];
                    let active_groups: Vec<_> = groups
                        .into_iter()
                        .filter(|(_, indices)| !indices.is_empty())
                        .collect();
                    let estimated_rows: usize = active_groups
                        .iter()
                        .map(|(_, indices)| indices.len().div_ceil(cols))
                        .sum();
                    let estimated_total =
                        active_groups.len() as f32 * 40.0 + estimated_rows as f32 * 215.0;
                    let scrollbar = scroll_handle_scrollbar(
                        "home-recent-scrollbar",
                        self.home_recent_scroll.clone(),
                        estimated_total,
                        window,
                        cx,
                    );
                    let has_scrollbar = scrollbar.is_some();
                    this.child(
                        div()
                            .relative()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(
                                div()
                                    .id("home-recent-scroll")
                                    .track_scroll(&self.home_recent_scroll)
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .overflow_y_scroll()
                                    .pr_4()
                                    .when(has_scrollbar, |this| this.pr_5())
                                    .flex()
                                    .flex_col()
                                    .gap_6()
                                    .pb_4()
                                    .children(active_groups.into_iter().map(
                                        |(heading, indices)| {
                                            let rows: Vec<_> = indices
                                                .chunks(cols)
                                                .map(|chunk| {
                                                    equal_grid_row(
                                                        cols,
                                                        chunk.iter().map(|&index| {
                                                            let source = self.library.history
                                                                [index]
                                                                .source
                                                                .clone();
                                                            self.load_thumbnail(
                                                                &source, window, cx,
                                                            );
                                                            let image =
                                                                self.thumbnails.image(&source);
                                                            self.home_history_card(
                                                                index, source, image, cx,
                                                            )
                                                        }),
                                                    )
                                                })
                                                .collect();
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .text_color(rgb(MUTED))
                                                        .child(heading),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_5()
                                                        .children(rows),
                                                )
                                        },
                                    )),
                            )
                            .when_some(scrollbar, |this, bar| this.child(bar)),
                    )
                } else {
                    let visible = count.min(cols);
                    this.child(equal_grid_row(
                        cols,
                        (0..visible).map(|index| {
                            let source = self.library.history[index].source.clone();
                            self.load_thumbnail(&source, window, cx);
                            let image = self.thumbnails.image(&source);
                            self.home_history_card(index, source, image, cx)
                        }),
                    ))
                }
            })
    }

    fn home_files(&mut self, search: &str, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let matches: Vec<(usize, Source)> = self
            .queue
            .items
            .iter()
            .enumerate()
            .filter(|(_, source)| source_match(source, search))
            .map(|(index, source)| (index, source.clone()))
            .collect();
        let total = self.queue.items.len();
        let matched_count = matches.len();
        let cols = self.home_grid_cols(window);
        let row_count = matched_count.div_ceil(cols);
        let matches = Arc::new(matches);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pr_4()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child("文件")
                            .when(matched_count > 0, |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(MUTED))
                                        .child(matched_count.to_string()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                home_pill_button("files-add", Icon::Plus, "添加文件", true)
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.pick(Picker::Append, window, cx);
                                    })),
                            )
                            .child(
                                home_pill_button("files-folder", Icon::Folder, "导入文件夹", true)
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.pick(Picker::Folder, window, cx);
                                    })),
                            )
                            .child(
                                home_pill_button("files-clear", Icon::Trash, "清空列表", total > 0)
                                    .when(total > 0, |this| {
                                        this.on_click(cx.listener(|player, _, _, cx| {
                                            player.queue.items.clear();
                                            player.queue.current = None;
                                            cx.notify();
                                        }))
                                    }),
                            ),
                    ),
            )
            .when(matched_count == 0, |this| {
                this.child(empty(if search.is_empty() {
                    "选集为空，添加文件或导入文件夹"
                } else {
                    "没有匹配的媒体"
                }))
            })
            .when(matched_count > 0, |this| {
                let scroll = self.home_files_scroll.clone();
                let scrollbar = uniform_list_scrollbar(
                    "home-files-scrollbar",
                    &scroll,
                    row_count,
                    215.0,
                    window,
                    cx,
                );
                let has_scrollbar = scrollbar.is_some();
                this.child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(
                            uniform_list(
                                ("home-files-grid", cols),
                                row_count,
                                cx.processor(
                                    move |player, range: std::ops::Range<usize>, window, cx| {
                                        range
                                            .map(|row_index| {
                                                let start = row_index * cols;
                                                let end = (start + cols).min(matches.len());
                                                equal_grid_row(
                                                    cols,
                                                    matches[start..end].iter().map(
                                                        |(queue_index, source)| {
                                                            let source = source.clone();
                                                            player.load_thumbnail(
                                                                &source, window, cx,
                                                            );
                                                            let image =
                                                                player.thumbnails.image(&source);
                                                            player.home_queue_card(
                                                                *queue_index,
                                                                source,
                                                                image,
                                                                cx,
                                                            )
                                                        },
                                                    ),
                                                )
                                                .pb_5()
                                            })
                                            .collect()
                                    },
                                ),
                            )
                            .track_scroll(scroll)
                            .flex_1()
                            .h_full()
                            .pr_4()
                            .when(has_scrollbar, |this| this.pr_5()),
                        )
                        .when_some(scrollbar, |this, bar| this.child(bar)),
                )
            })
    }

    fn home_media_index(
        &mut self,
        search: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let matches: Vec<(usize, PathBuf)> = self
            .library
            .media_index
            .iter()
            .enumerate()
            .filter(|(_, path)| {
                search.is_empty()
                    || path.to_string_lossy().to_lowercase().contains(search)
                    || file_name(path).to_lowercase().contains(search)
            })
            .map(|(index, path)| (index, path.clone()))
            .collect();
        let scanning = self.media_index_scanning;
        let matched_count = matches.len();
        let cols = self.home_grid_cols(window);
        let row_count = matched_count.div_ceil(cols);
        let matches = Arc::new(matches);
        let add_all_matches = matches.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pr_4()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child("媒体索引")
                            .when(matched_count > 0, |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(MUTED))
                                        .child(matched_count.to_string()),
                                )
                            })
                            .when(scanning, |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(MUTED))
                                        .child("扫描中..."),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                home_pill_button(
                                    "index-rescan",
                                    Icon::Replay,
                                    if scanning { "扫描中..." } else { "重新扫描" },
                                    !scanning,
                                )
                                .when(!scanning, |this| {
                                    this.on_click(cx.listener(|player, _, window, cx| {
                                        player.scan_media_index(window, cx);
                                    }))
                                }),
                            )
                            .child(
                                home_pill_button(
                                    "index-add-all",
                                    Icon::Plus,
                                    "全部加入列表",
                                    matched_count > 0,
                                )
                                .when(matched_count > 0, |this| {
                                    this.on_click(cx.listener(move |player, _, _, cx| {
                                        let sources = add_all_matches
                                            .iter()
                                            .map(|(_, path)| Source::from_path(path.clone()));
                                        player.queue.add_batch(sources);
                                        cx.notify();
                                    }))
                                }),
                            ),
                    ),
            )
            .when(matched_count == 0, |this| {
                this.child(empty(if scanning {
                    "正在扫描本机视频文件..."
                } else if search.is_empty() {
                    "未找到本机视频文件，点击重新扫描"
                } else {
                    "没有匹配的媒体"
                }))
            })
            .when(matched_count > 0, |this| {
                let scroll = self.home_index_scroll.clone();
                let scrollbar = uniform_list_scrollbar(
                    "home-index-scrollbar",
                    &scroll,
                    row_count,
                    215.0,
                    window,
                    cx,
                );
                let has_scrollbar = scrollbar.is_some();
                this.child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(
                            uniform_list(
                                ("home-index-grid", cols),
                                row_count,
                                cx.processor(
                                    move |player, range: std::ops::Range<usize>, window, cx| {
                                        range
                                            .map(|row_index| {
                                                let start = row_index * cols;
                                                let end = (start + cols).min(matches.len());
                                                equal_grid_row(
                                                    cols,
                                                    matches[start..end].iter().map(
                                                        |(index, path)| {
                                                            let source =
                                                                Source::from_path(path.clone());
                                                            player.load_thumbnail(
                                                                &source, window, cx,
                                                            );
                                                            let image =
                                                                player.thumbnails.image(&source);
                                                            player.home_index_card(
                                                                *index,
                                                                path.clone(),
                                                                image,
                                                                cx,
                                                            )
                                                        },
                                                    ),
                                                )
                                                .pb_5()
                                            })
                                            .collect()
                                    },
                                ),
                            )
                            .track_scroll(scroll)
                            .flex_1()
                            .h_full()
                            .pr_4()
                            .when(has_scrollbar, |this| this.pr_5()),
                        )
                        .when_some(scrollbar, |this, bar| this.child(bar)),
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

    fn home_grid_cols(&self, window: &Window) -> usize {
        let rail_width = if self.home_rail_collapsed {
            64.0
        } else {
            200.0
        };
        let available = (f32::from(window.viewport_size().width) - rail_width - 48.0).max(240.0);
        ((available + 12.0) / 252.0).floor().max(1.0) as usize
    }

    fn card_zoom_slot(
        &self,
        target: HoveredCard,
        card: gpui::Stateful<gpui::Div>,
    ) -> gpui::AnyElement {
        use gpui::AnimationExt;

        let (id_tag, index) = match target {
            HoveredCard::History(index) => ("history-zoom", index),
            HoveredCard::Queue(index) => ("queue-zoom", index),
            HoveredCard::Index(index) => ("index-zoom", index),
        };
        let slot = div().w_full().h(px(147.0)).child(card);
        if self.hovered_card == Some(target) {
            slot.with_animation(
                (id_tag, index * 2),
                gpui::Animation::new(Duration::from_millis(160))
                    .with_easing(gpui::ease_out_quint()),
                |this, delta| this.p(px(6.0 * (1.0 - delta))),
            )
            .into_any_element()
        } else if self.last_unhovered_card == Some(target) {
            slot.with_animation(
                (id_tag, index * 2 + 1),
                gpui::Animation::new(Duration::from_millis(160))
                    .with_easing(gpui::ease_out_quint()),
                |this, delta| this.p(px(6.0 * delta)),
            )
            .into_any_element()
        } else {
            slot.p(px(6.0)).into_any_element()
        }
    }

    fn home_history_card(
        &self,
        index: usize,
        source: Source,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let label = source.label();
        let card = self.history_card(index, source, image, cx);
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.card_zoom_slot(HoveredCard::History(index), card))
            .child(
                div()
                    .min_w_0()
                    .max_h(px(40.0))
                    .overflow_hidden()
                    .line_height(px(20.0))
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(label),
            )
    }

    fn home_queue_card(
        &self,
        index: usize,
        source: Source,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let label = source.label();
        let tooltip_label = label.clone();
        let selected = self.queue.current == Some(index);
        let local_path = match &source {
            Source::File(path) | Source::Torrent(torrent::Input::File(path), _) => {
                Some(path.clone())
            }
            _ => None,
        };
        let card = thumbnail_card(("home-queue-row", index), selected)
            .group("queue-card")
            .on_hover(cx.listener(move |player, is_hovered: &bool, _, cx| {
                player.update_hovered_card(HoveredCard::Queue(index), *is_hovered, cx);
            }))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip_label.clone().into())).into())
            .on_click(cx.listener(move |player, _, window, cx| {
                player.play_item(index, true, window, cx);
            }))
            .child(thumbnail(image, &source))
                    .child(
                        div()
                            .absolute()
                            .top_1()
                            .right_1()
                            .flex()
                            .p_1()
                            .rounded_lg()
                            .bg(gpui::rgba(0x141416b0))
                            .invisible()
                            .group_hover("queue-card", |style| style.visible())
                            .child(panel_button(
                                ("home-queue-play", index),
                                Icon::Play,
                                "播放",
                                true,
                                cx,
                                move |player, window, cx| {
                                    player.play_item(index, true, window, cx);
                                },
                            ))
                            .child(panel_button(
                                ("home-queue-restart", index),
                                Icon::Replay,
                                "从头播放",
                                true,
                                cx,
                                move |player, window, cx| {
                                    player.play_item(index, false, window, cx);
                                },
                            ))
                            .when_some(local_path, |this, path| {
                                this.child(panel_button(
                                    ("home-queue-reveal", index),
                                    Icon::FolderLocate,
                                    "打开所在目录",
                                    true,
                                    cx,
                                    move |_, _, cx| cx.reveal_path(&path),
                                ))
                            })
                            .child(panel_button(
                                ("home-queue-remove", index),
                                Icon::Trash,
                                "移出播放列表",
                                true,
                                cx,
                                move |player, _, cx| {
                                    player.queue.remove(index);
                                    cx.notify();
                                },
                            )),
                    );
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.card_zoom_slot(HoveredCard::Queue(index), card))
            .child(
                div()
                    .min_w_0()
                    .max_h(px(40.0))
                    .overflow_hidden()
                    .line_height(px(20.0))
                    .text_sm()
                    .text_color(rgb(if selected { TEXT } else { MUTED }))
                    .child(label),
            )
    }

    fn home_index_card(
        &self,
        index: usize,
        path: PathBuf,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let label = file_name(&path);
        let tooltip_label = path.display().to_string();
        let source = Source::from_path(path.clone());
        let selected = self
            .source
            .as_ref()
            .is_some_and(|current| current.same_media(&source));
        let play_source = source.clone();
        let play_action_source = source.clone();
        let queue_source = source.clone();
        let reveal_path = path.clone();

        let card = thumbnail_card(("home-index-row", index), selected)
            .group("index-card")
            .on_hover(cx.listener(move |player, is_hovered: &bool, _, cx| {
                player.update_hovered_card(HoveredCard::Index(index), *is_hovered, cx);
            }))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip_label.clone().into())).into())
            .on_click(cx.listener(move |player, _, window, cx| {
                player.play_history(&play_source, true, window, cx);
            }))
            .child(thumbnail(image, &source))
            .child(
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .flex()
                    .p_1()
                    .rounded_lg()
                    .bg(gpui::rgba(0x141416b0))
                    .invisible()
                    .group_hover("index-card", |style| style.visible())
                    .child(panel_button(
                        ("home-index-play", index),
                        Icon::Play,
                        "播放",
                        true,
                        cx,
                        move |player, window, cx| {
                            player.play_history(&play_action_source, true, window, cx);
                        },
                    ))
                    .child(panel_button(
                        ("home-index-queue", index),
                        Icon::Plus,
                        "加入播放列表",
                        true,
                        cx,
                        move |player, _, cx| {
                            player.queue.add(queue_source.clone());
                            cx.notify();
                        },
                    ))
                    .child(panel_button(
                        ("home-index-reveal", index),
                        Icon::FolderLocate,
                        "打开所在目录",
                        true,
                        cx,
                        move |_, _, cx| cx.reveal_path(&reveal_path),
                    )),
            );

        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.card_zoom_slot(HoveredCard::Index(index), card))
            .child(
                div()
                    .min_w_0()
                    .max_h(px(40.0))
                    .overflow_hidden()
                    .line_height(px(20.0))
                    .text_sm()
                    .text_color(rgb(if selected { TEXT } else { MUTED }))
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
        let local_path = match &source {
            Source::File(path) | Source::Torrent(torrent::Input::File(path), _) => {
                Some(path.clone())
            }
            _ => None,
        };
        thumbnail_card(
            ("history-row", index),
            self.source
                .as_ref()
                .is_some_and(|current| current.same_history_entry(&source)),
        )
        .group("history-card")
        .on_hover(cx.listener(move |player, is_hovered: &bool, _, cx| {
            player.update_hovered_card(HoveredCard::History(index), *is_hovered, cx);
        }))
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
                    .bottom_2()
                    .right_2()
                    .rounded_sm()
                    .px_1()
                    .bg(gpui::rgba(0x141416b0))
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
                    .left_2()
                    .right_2()
                    .bottom_1()
                    .h(px(3.0))
                    .rounded_full()
                    .bg(gpui::rgba(0xffffff28))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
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
                .p_1()
                .rounded_lg()
                .bg(gpui::rgba(0x141416b0))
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
                .when_some(local_path, |this, path| {
                    this.child(panel_button(
                        ("history-reveal", index),
                        Icon::FolderLocate,
                        "打开所在目录",
                        true,
                        cx,
                        move |_, _, cx| cx.reveal_path(&path),
                    ))
                })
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
        let count = self.queue.items.len();
        let list_height = 264.0_f32;
        let row_height = 66.0_f32;
        let total_height = count as f32 * row_height;
        let has_scrollbar = total_height > list_height;

        let base_handle = self.queue_scroll.0.borrow().base_handle.clone();
        let max_offset: f32 = {
            let measured: f32 = base_handle.max_offset().height.into();
            if measured > 0.0 {
                measured
            } else {
                (total_height - list_height).max(0.0)
            }
        };
        let current_offset: f32 = (-f32::from(base_handle.offset().y)).clamp(0.0, max_offset);
        let thumb_height = if total_height > 0.0 {
            (list_height * (list_height / total_height)).clamp(20.0, list_height)
        } else {
            list_height
        };
        let travel = (list_height - thumb_height).max(1.0);
        let thumb_top = if max_offset > 0.0 {
            (current_offset / max_offset) * travel
        } else {
            0.0
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_1p5()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("选集"))
                            .when(count > 0, |this| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(count.to_string()),
                                )
                            }),
                    )
                    .child(self.queue_actions(cx)),
            )
            .when(count == 0, |this| {
                this.child(empty("打开媒体或拖放文件到窗口"))
            })
            .when(count > 0, |this| {
                this.child(
                    div()
                        .flex()
                        .gap_1p5()
                        .h(px(list_height))
                        .child(
                            uniform_list(
                                "quick-queue-rows",
                                count,
                                cx.processor(move |player, range: std::ops::Range<usize>, window, cx| {
                                    range
                                        .map(|index| {
                                            let source = player.queue.items[index].clone();
                                            player.load_thumbnail(&source, window, cx);
                                            let image = player.thumbnails.image(&source);
                                            let current = player.queue.current == Some(index);
                                            button(
                                                ("quick-queue-item", index),
                                                ButtonState::selected(current),
                                            )
                                            .h(px(row_height))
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
                            .track_scroll(self.queue_scroll.clone())
                            .flex_1()
                            .min_w_0()
                            .h_full(),
                        )
                        .when(has_scrollbar, |this| {
                            let click_handle = base_handle.clone();
                            let drag_handle = base_handle.clone();
                            this.child(
                                div()
                                    .id("quick-queue-scrollbar")
                                    .relative()
                                    .flex_none()
                                    .h_full()
                                    .w(px(6.0))
                                    .rounded_full()
                                    .bg(gpui::rgba(0xffffff14))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            let bounds = click_handle.bounds();
                                            let rel_y: f32 =
                                                (event.position.y - bounds.top()).into();
                                            let fraction = ((rel_y - thumb_height * 0.5) / travel)
                                                .clamp(0.0, 1.0);
                                            click_handle.set_offset(point(
                                                px(0.0),
                                                px(-fraction * max_offset),
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                    .on_mouse_move(cx.listener(
                                        move |_, event: &MouseMoveEvent, _, cx| {
                                            if event.pressed_button == Some(MouseButton::Left) {
                                                let bounds = drag_handle.bounds();
                                                let rel_y: f32 =
                                                    (event.position.y - bounds.top()).into();
                                                let fraction =
                                                    ((rel_y - thumb_height * 0.5) / travel)
                                                        .clamp(0.0, 1.0);
                                                drag_handle.set_offset(point(
                                                    px(0.0),
                                                    px(-fraction * max_offset),
                                                ));
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(1.0))
                                            .right(px(1.0))
                                            .top(px(thumb_top))
                                            .h(px(thumb_height))
                                            .rounded_full()
                                            .bg(gpui::rgba(0xffffff58)),
                                    ),
                            )
                        }),
                )
            })
    }
}

fn source_match(source: &Source, search: &str) -> bool {
    if search.is_empty() {
        return true;
    }
    if source.label().to_lowercase().contains(search) {
        return true;
    }
    matches!(source, Source::File(path) | Source::Torrent(torrent::Input::File(path), _)
        if path.to_string_lossy().to_lowercase().contains(search))
}

fn home_pill_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: &'static str,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    button(id, if enabled { ButtonState::Default } else { ButtonState::Disabled })
        .h(px(32.0))
        .px_3()
        .gap_1p5()
        .rounded_lg()
        .bg(rgb(0x18181a))
        .border_1()
        .border_color(rgb(0x252528))
        .text_color(rgb(MUTED))
        .when(enabled, |this| {
            this.hover(|style| style.bg(rgb(0x222225)).text_color(rgb(TEXT)))
        })
        .child(icon.element(MUTED).size(px(15.0)))
        .child(label)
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
            .px_2()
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

fn uniform_list_scrollbar(
    id: &'static str,
    scroll: &UniformListScrollHandle,
    row_count: usize,
    estimated_row_height: f32,
    window: &Window,
    cx: &mut Context<Player>,
) -> Option<gpui::Stateful<gpui::Div>> {
    scroll_handle_scrollbar(
        id,
        scroll.0.borrow().base_handle.clone(),
        row_count as f32 * estimated_row_height,
        window,
        cx,
    )
}

fn scroll_handle_scrollbar(
    id: &'static str,
    base_handle: gpui::ScrollHandle,
    estimated_total: f32,
    window: &Window,
    cx: &mut Context<Player>,
) -> Option<gpui::Stateful<gpui::Div>> {
    let measured_height: f32 = base_handle.bounds().size.height.into();
    let list_height = if measured_height > 0.0 {
        measured_height
    } else {
        (f32::from(window.viewport_size().height) - 180.0).max(200.0)
    };
    let measured_max: f32 = base_handle.max_offset().height.into();
    let max_offset = if measured_max > 0.0 {
        measured_max
    } else {
        (estimated_total - list_height).max(0.0)
    };
    if max_offset <= 0.5 {
        return None;
    }
    let total_height = list_height + max_offset;
    let current_offset: f32 = (-f32::from(base_handle.offset().y)).clamp(0.0, max_offset);
    let thumb_height = (list_height * (list_height / total_height)).clamp(24.0, list_height);
    let travel = (list_height - thumb_height).max(1.0);
    let thumb_top = (current_offset / max_offset) * travel;

    let click_handle = base_handle.clone();
    let drag_handle = base_handle;
    Some(
        div()
            .id(id)
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(6.0))
            .rounded_full()
            .bg(gpui::rgba(0xffffff14))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    let bounds = click_handle.bounds();
                    let rel_y: f32 = (event.position.y - bounds.top()).into();
                    let fraction = ((rel_y - thumb_height * 0.5) / travel).clamp(0.0, 1.0);
                    click_handle.set_offset(point(px(0.0), px(-fraction * max_offset)));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let bounds = drag_handle.bounds();
                    let rel_y: f32 = (event.position.y - bounds.top()).into();
                    let fraction = ((rel_y - thumb_height * 0.5) / travel).clamp(0.0, 1.0);
                    drag_handle.set_offset(point(px(0.0), px(-fraction * max_offset)));
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .left(px(1.0))
                    .right(px(1.0))
                    .top(px(thumb_top))
                    .h(px(thumb_height))
                    .rounded_full()
                    .bg(gpui::rgba(0xffffff58)),
            ),
    )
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

fn equal_grid_row(cols: usize, cells: impl IntoIterator<Item = gpui::Div>) -> gpui::Div {
    let mut row = div().flex().gap_3().w_full();
    let mut count = 0;
    for cell in cells {
        row = row.child(div().flex_1().min_w_0().child(cell));
        count += 1;
    }
    for _ in count..cols {
        row = row.child(div().flex_1().min_w_0());
    }
    row
}

fn thumbnail_card(id: impl Into<ElementId>, _selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .relative()
        .size_full()
        .rounded_xl()
        .overflow_hidden()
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
        .size_full()
        .rounded_xl()
        .overflow_hidden()
        .bg(rgb(0x141416))
        .flex()
        .items_center()
        .justify_center()
        .child(match image {
            Some(frame) => img(frame)
                .size_full()
                .rounded_xl()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => icon.element(MUTED).size(px(26.0)).into_any_element(),
        })
        .child(
            div()
                .absolute()
                .inset(px(-12.0))
                .rounded(px(24.0))
                .border(px(12.0))
                .border_color(rgb(STAGE)),
        )
}

fn empty(detail: impl Into<SharedString>) -> gpui::Div {
    div()
        .p_3()
        .text_sm()
        .text_color(rgb(MUTED))
        .child(detail.into())
}

use gpui::{Size, WeakEntity, WindowBounds, WindowKind, WindowOptions, rgba};

use super::*;

pub(super) struct MiniPlayer {
    player: WeakEntity<Player>,
    focus: FocusHandle,
    frame: Option<Arc<RenderImage>>,
    dimensions: Size<Pixels>,
    doubled: bool,
    topmost: bool,
    drag_origin: Option<Point<Pixels>>,
    #[cfg(target_os = "macos")]
    pointer_inside: bool,
}

impl Player {
    pub(super) fn close_mini(&mut self, cx: &mut Context<Self>) {
        if let Some(mini) = self.mini.take() {
            self.show_main_window(true, cx);
            cx.defer(move |cx| {
                let _ = mini.update(cx, |_, window, _| window.remove_window());
            });
            cx.notify();
        }
    }

    fn show_main_window(&self, visible: bool, cx: &mut Context<Self>) {
        let main = self.main_window;
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, _| {
                tools::set_window_visible(window, visible)
            });
        });
    }

    pub(super) fn picture_in_picture(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.mini.is_some() {
            self.close_mini(cx);
            return;
        }
        let Some(frame) = self.frame.clone() else {
            return;
        };
        if self.album_art || self.slide.is_some() {
            return;
        }
        self.close_overlays(window);
        if window.is_fullscreen() {
            self.fullscreen_controls_until = None;
            window.toggle_fullscreen();
        }
        let player = cx.entity();
        let display = window.display(cx);
        let display_id = display.as_ref().map(|display| display.id());
        let area = display.map_or_else(|| window.bounds(), |display| display.bounds());
        let dimensions = mini_size(&frame, self.library.aspect_ratio, false);
        let bounds = Bounds::new(
            point(
                (area.right() - dimensions.width - px(24.0)).max(area.left()),
                (area.bottom() - dimensions.height - px(64.0)).max(area.top()),
            ),
            dimensions,
        );
        // Opening a window renders its root immediately. Release Player before
        // that first render reads its current frame.
        cx.defer(move |cx| {
            let should_open = player.read_with(cx, |player, _| {
                player.mini.is_none()
                    && player.frame.is_some()
                    && !player.album_art
                    && player.slide.is_none()
            });
            if !should_open {
                return;
            }
            let mini = cx.open_window(
                WindowOptions {
                    kind: WindowKind::PopUp,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    display_id,
                    titlebar: None,
                    focus: true,
                    is_resizable: false,
                    is_minimizable: false,
                    ..Default::default()
                },
                |window, cx| {
                    let owner = player.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        let _ = owner.update(cx, |player, cx| {
                            player.mini = None;
                            player.show_main_window(true, cx);
                            cx.notify();
                        });
                        true
                    });
                    cx.new(|cx| {
                        cx.observe(&player, |_, _, cx| cx.notify()).detach();
                        let focus = cx.focus_handle();
                        focus.focus(window);
                        MiniPlayer {
                            player: player.downgrade(),
                            focus,
                            frame: None,
                            dimensions,
                            doubled: false,
                            topmost: true,
                            drag_origin: None,
                            #[cfg(target_os = "macos")]
                            pointer_inside: false,
                        }
                    })
                },
            );
            let mini = mini.map_err(|error| format!("无法打开画中画 · {error}"));
            let mini = mini.and_then(|mini| {
                if let Ok(Err(error)) =
                    mini.update(cx, |_, window, _| tools::set_topmost(window, true))
                {
                    let _ = mini.update(cx, |_, window, _| window.remove_window());
                    return Err(format!("无法置顶画中画 · {error}"));
                }
                Ok(mini)
            });
            player.update(cx, |player, cx| {
                match mini {
                    Ok(mini) => {
                        player.mini = Some(mini);
                        player.show_main_window(false, cx);
                    }
                    Err(error) => player.notice = Some(error),
                }
                cx.notify();
            });
        });
    }
}

impl Render for MiniPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (frame, ready, caption, aspect_ratio) = self
            .player
            .read_with(cx, |player, _| {
                (
                    player
                        .frame
                        .as_ref()
                        .cloned()
                        .filter(|_| !player.album_art),
                    player.playback.ready,
                    player.smart_caption().map(str::to_owned),
                    player.library.aspect_ratio,
                )
            })
            .unwrap_or_default();
        let changed = match (&self.frame, &frame) {
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        };
        if changed && let Some(old) = std::mem::replace(&mut self.frame, frame) {
            let _ = window.drop_image(old);
        }
        if let Some(frame) = &self.frame {
            let dimensions = mini_size(frame, aspect_ratio, self.doubled);
            if self.dimensions != dimensions {
                self.dimensions = dimensions;
                tools::resize_window(window, cx, true, move |_| dimensions);
            }
        }
        #[cfg(target_os = "windows")]
        let hovered = window.is_window_hovered();
        #[cfg(target_os = "macos")]
        let hovered = self.pointer_inside;
        let content = div()
            .id("mini-root")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(STAGE))
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(|mini, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" | "i" => mini.restore_main_window(cx),
                    "space" => mini.toggle_playback(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .id("mini-video")
                    .absolute()
                    .inset_0()
                    .when_some(self.frame.clone(), |this, frame| {
                        this.child(video_image(frame, None, aspect_ratio, false, 1.0))
                    })
                    .when_some(caption.as_deref(), |this, text| {
                        this.child(smart_subtitles::caption(text, true))
                    })
                    .when(ready, |this| this.cursor_pointer())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|mini, event: &MouseDownEvent, _, _| {
                            mini.drag_origin = Some(event.position);
                        }),
                    )
                    .on_mouse_move(cx.listener(|mini, event: &MouseMoveEvent, window, _| {
                        if event.pressed_button == Some(MouseButton::Left)
                            && let Some(origin) = mini.drag_origin
                            && ((event.position.x - origin.x).abs() >= px(5.0)
                                || (event.position.y - origin.y).abs() >= px(5.0))
                        {
                            mini.drag_origin = None;
                            tools::start_window_drag(window);
                        }
                    }))
                    .on_click(cx.listener(|mini, _, _, cx| {
                        if mini.drag_origin.take().is_some() {
                            mini.toggle_playback(cx);
                        }
                    })),
            )
            .when(hovered, |this| {
                let icon_size = px(16.0);
                this.child(
                    div()
                        .absolute()
                        .top_2()
                        .right_2()
                        .flex()
                        .gap_1()
                        .child(
                            button("mini-size", ButtonState::Default)
                                .h(px(30.0))
                                .w(px(32.0))
                                .text_xs()
                                .bg(rgba(0x181819c0))
                                .occlude()
                                .child(if self.doubled { "2×" } else { "1×" })
                                .on_click(cx.listener(|mini, _, _, cx| {
                                    mini.doubled = !mini.doubled;
                                    cx.notify();
                                })),
                        )
                        .child(
                            icon_button_with_size(
                                "mini-topmost",
                                Icon::Pin,
                                if self.topmost {
                                    "取消置顶"
                                } else {
                                    "画中画置顶"
                                },
                                ButtonState::selected(self.topmost),
                                icon_size,
                            )
                            .h(px(30.0))
                            .w(px(30.0))
                            .when(!self.topmost, |this| this.bg(rgba(0x181819c0)))
                            .occlude()
                            .on_click(cx.listener(
                                |mini, _, window, cx| match tools::set_topmost(
                                    window,
                                    !mini.topmost,
                                ) {
                                    Ok(()) => {
                                        mini.topmost = !mini.topmost;
                                        cx.notify();
                                    }
                                    Err(error) => {
                                        let _ = mini.player.update(cx, |player, cx| {
                                            player.notice =
                                                Some(format!("无法切换画中画置顶 · {error}"));
                                            cx.notify();
                                        });
                                    }
                                },
                            )),
                        )
                        .child(
                            icon_button_with_size(
                                "mini-restore",
                                Icon::RestoreWindow,
                                "恢复主窗口",
                                true,
                                icon_size,
                            )
                            .h(px(30.0))
                            .w(px(30.0))
                            .bg(rgba(0x181819c0))
                            .occlude()
                            .on_click(cx.listener(Self::restore_main)),
                        ),
                )
            });
        #[cfg(target_os = "macos")]
        let content = content.child(track_pointer(cx, |mini| &mut mini.pointer_inside));
        content
    }
}

impl MiniPlayer {
    fn restore_main_window(&mut self, cx: &mut Context<Self>) {
        let _ = self.player.update(cx, |player, cx| player.close_mini(cx));
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        let player = self.player.clone();
        let main_window = player.read_with(cx, |player, _| player.main_window).ok();
        if let Some(main_window) = main_window {
            cx.defer(move |cx| {
                let _ = main_window.update(cx, |_, window, cx| {
                    let _ = player.update(cx, |player, cx| {
                        if player.playback.ready {
                            player.toggle(window, cx);
                        }
                    });
                });
            });
        }
    }

    fn restore_main(&mut self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.restore_main_window(cx);
    }
}

fn mini_size(frame: &RenderImage, aspect_ratio: AspectRatio, doubled: bool) -> Size<Pixels> {
    let (width, height) = aspect_ratio.dimensions().unwrap_or_else(|| {
        let dimensions = frame.size(0);
        (dimensions.width.0, dimensions.height.0)
    });
    let longest_edge = if doubled { 720.0 } else { 360.0 };
    let scale = longest_edge / width.max(height) as f32;
    size(px(width as f32 * scale), px(height as f32 * scale))
}

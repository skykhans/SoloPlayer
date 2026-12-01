use gpui::{WeakEntity, WindowBounds, WindowKind, WindowOptions};

use super::*;

pub(super) struct MiniPlayer {
    player: WeakEntity<Player>,
    frame: Option<Arc<RenderImage>>,
}

impl Player {
    pub(super) fn close_mini(&mut self, cx: &mut Context<Self>) {
        if let Some(mini) = self.mini.take() {
            cx.defer(move |cx| {
                let _ = mini.update(cx, |_, window, _| window.remove_window());
            });
            cx.notify();
        }
    }

    pub(super) fn picture_in_picture(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.mini.is_some() {
            self.close_mini(cx);
            return;
        }
        if self.frame.is_none() || self.album_art || self.slide.is_some() {
            return;
        }
        let player = cx.entity();
        let display = window.display(cx);
        let display_id = display.as_ref().map(|display| display.id());
        let area = display.map_or_else(|| window.bounds(), |display| display.bounds());
        let dimensions = size(px(360.0), px(238.0));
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
            let mini = cx.open_window(
                WindowOptions {
                    kind: WindowKind::PopUp,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    display_id,
                    titlebar: None,
                    focus: false,
                    is_resizable: false,
                    is_minimizable: false,
                    ..Default::default()
                },
                |window, cx| {
                    let owner = player.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        let _ = owner.update(cx, |player, cx| {
                            player.mini = None;
                            cx.notify();
                        });
                        true
                    });
                    cx.new(|cx| {
                        cx.observe(&player, |_, _, cx| cx.notify()).detach();
                        MiniPlayer {
                            player: player.downgrade(),
                            frame: None,
                        }
                    })
                },
            );
            let mini = mini.map_err(|error| format!("无法打开画中画 · {error}"));
            #[cfg(target_os = "windows")]
            let mini = mini.and_then(|mini| {
                if let Ok(Err(error)) = mini.update(cx, |_, window, _| set_topmost(window)) {
                    let _ = mini.update(cx, |_, window, _| window.remove_window());
                    return Err(error);
                }
                Ok(mini)
            });
            player.update(cx, |player, cx| {
                match mini {
                    Ok(mini) => player.mini = Some(mini),
                    Err(error) => player.notice = Some(error),
                }
                cx.notify();
            });
        });
    }
}

impl Render for MiniPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (frame, playback, caption, aspect_ratio) = self
            .player
            .read_with(cx, |player, _| {
                (
                    player
                        .scrub_frame()
                        .or(player.frame.as_ref())
                        .cloned()
                        .filter(|_| !player.album_art),
                    player.playback,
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
        let toggle = self.player.clone();
        let close = self.player.clone();
        let (icon, label) = if playback.ended {
            (Icon::Replay, "重播")
        } else if playback.paused || !playback.ready {
            (Icon::Play, "播放")
        } else {
            (Icon::Pause, "暂停")
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(STAGE))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when_some(self.frame.clone(), |this, frame| {
                        this.child(video_image(frame, aspect_ratio, false))
                    })
                    .when_some(caption.as_deref(), |this, text| {
                        this.child(smart_subtitles::caption(text, true))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .bg(rgb(SURFACE))
                    .child(
                        icon_button(
                            "mini-toggle",
                            icon,
                            label,
                            ButtonState::primary(playback.ready),
                        )
                        .when(playback.ready, |this| {
                            this.on_click(move |_, window, cx| {
                                let _ = toggle.update(cx, |player, cx| {
                                    if player.playback.ready {
                                        player.toggle(window, cx);
                                    }
                                });
                            })
                        }),
                    )
                    .child(
                        div()
                            .id("mini-drag")
                            .flex_1()
                            .h(px(34.0))
                            .flex()
                            .items_center()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_move()
                            })
                            .child(clock(playback.position)),
                    )
                    .child(
                        icon_button("mini-close", Icon::Close, "关闭画中画", true).on_click(
                            move |_, _, cx| {
                                let _ = close.update(cx, |player, cx| player.close_mini(cx));
                            },
                        ),
                    ),
            )
    }
}

#[cfg(target_os = "windows")]
fn set_topmost(window: &Window) -> Result<(), String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        },
    };

    let handle = HasWindowHandle::window_handle(window).map_err(|error| error.to_string())?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err("无法取得画中画窗口".into());
    };
    unsafe {
        SetWindowPos(
            HWND(handle.hwnd.get() as *mut _),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    }
    .map_err(|error| format!("无法置顶画中画 · {error}"))
}

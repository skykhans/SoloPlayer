use std::{ffi::CStr, io::Write, path::Path};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::library::SnapshotFormat;

use super::*;

impl Player {
    pub(super) fn toggle_actual_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.actual_size {
            self.leave_actual_size(window, cx);
        } else {
            self.set_window_scale(Some(1.0), window, cx);
        }
    }

    pub(super) fn set_window_scale(
        &mut self,
        scale_factor: Option<f32>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target_scale) = scale_factor else {
            self.leave_actual_size(window, cx);
            cx.notify();
            return;
        };
        let Some(frame) = self
            .frame
            .as_ref()
            .filter(|_| self.playback.video && !self.album_art)
        else {
            return;
        };
        self.actual_size = (target_scale - 1.0).abs() < f32::EPSILON;
        if !window.is_fullscreen() && !window.is_maximized() {
            let scale_factor = window.scale_factor().max(1.0);
            let viewport = window.viewport_size();
            let stage = self.stage_bounds.get().size;
            let dimensions = self.media.as_ref().and_then(Media::video_size).map_or_else(
                || frame.size(0).map(|edge| px(u32::from(edge) as f32 / scale_factor)),
                |(width, height)| {
                    size(
                        px(width as f32 / scale_factor),
                        px(height as f32 / scale_factor),
                    )
                },
            );
            let target_dimensions = size(
                dimensions.width * target_scale,
                dimensions.height * target_scale,
            );
            let extra = size(viewport.width - stage.width, viewport.height - stage.height);
            if self.previous_viewport.is_none() {
                self.previous_viewport = Some(viewport);
            }
            resize_window(window, cx, false, move |available| {
                let fit = ((available.width - extra.width) / target_dimensions.width)
                    .min((available.height - extra.height) / target_dimensions.height)
                    .clamp(0.0, 1.0);
                size(
                    (target_dimensions.width * fit + extra.width).max(px(MIN_WINDOW_WIDTH)),
                    (target_dimensions.height * fit + extra.height).max(px(MIN_WINDOW_HEIGHT)),
                )
            });
        }
        self.redraw = true;
        cx.notify();
    }

    pub(super) fn leave_actual_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let was_actual = std::mem::take(&mut self.actual_size);
        let previous = self.previous_viewport.take();
        if let Some(previous) = previous
            && !window.is_fullscreen()
            && !window.is_maximized()
        {
            resize_window(window, cx, false, move |available| {
                size(
                    previous.width.min(available.width),
                    previous.height.min(available.height),
                )
            });
        }
        if was_actual || previous.is_some() {
            self.redraw = true;
        }
    }

    pub(super) fn step_chapter(&mut self, direction: i32, cx: &mut Context<Self>) {
        let position = self.timeline_position();
        let chapter = if direction > 0 {
            self.chapters
                .iter()
                .find(|chapter| chapter.seconds > position + 0.1)
        } else {
            self.chapters
                .iter()
                .rfind(|chapter| chapter.seconds < position - 0.1)
        };
        if let Some(chapter) = chapter {
            self.seek(chapter.seconds, cx);
        }
    }

    pub(super) fn adjust(&mut self, property: &'static CStr, delta: f64, cx: &mut Context<Self>) {
        if self.control(cx, |media| {
            let mut value = media.number(property) + delta;
            if property == c"sub-scale" {
                value = value.clamp(0.1, 10.0);
            } else if property == c"sub-pos" {
                value = value.clamp(0.0, 150.0);
            }
            media.set_number(property, value)
        }) {
            self.redraw = true;
            self.render_wakeup.notify_one();
        }
    }

    pub(super) fn snapshot(&mut self, window: &Window, cx: &mut Context<Self>) {
        use crate::library::SnapshotMode;

        let mode = self.library.snapshot_mode;
        if mode == SnapshotMode::SaveAs && self.dialog_open > 0 {
            return;
        }
        let Some(frame) = &self.frame else {
            return;
        };
        let dimensions = frame.size(0);
        let width = u32::from(dimensions.width);
        let height = u32::from(dimensions.height);
        let Some(raw) = frame.as_bytes(0).map(|bytes| bytes.to_vec()) else {
            return;
        };
        let format = self.library.snapshot_format;
        let directory = self.library.snapshot_directory.clone().unwrap_or_else(|| {
            self.path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned)
                .unwrap_or_else(std::env::temp_dir)
        });
        let extension = format.extension();
        let default_name = format!("Solo Player.{extension}");
        let target = if mode == SnapshotMode::SaveAs {
            self.dialog_open += 1;
            Some(cx.prompt_for_new_path(&directory, Some(&default_name)))
        } else {
            None
        };
        cx.spawn_in(window, async move |view, cx| {
            let save_as = if let Some(target) = target {
                let result = target.await;
                let _ = view.update_in(cx, |player, _, _| {
                    player.dialog_open = player.dialog_open.saturating_sub(1);
                });
                let Ok(Ok(Some(path))) = result else {
                    return;
                };
                Some(path)
            } else {
                None
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = encode_snapshot(width, height, raw, format)?;
                    let message = if let Some(path) = save_as {
                        let path = save_snapshot_as(path, &bytes, extension)
                            .map_err(|error| error.to_string())?;
                        format!("已保存截图 · {}", path.display())
                    } else if mode == SnapshotMode::SaveAndCopy {
                        let mut output = tempfile::Builder::new()
                            .prefix("Solo Player-")
                            .suffix(&format!(".{extension}"))
                            .tempfile_in(&directory)
                            .map_err(|error| error.to_string())?;
                        output.write_all(&bytes).map_err(|error| error.to_string())?;
                        let (_, path) = output.keep().map_err(|error| error.to_string())?;
                        format!("已保存并复制截图 · {}", path.display())
                    } else {
                        "已复制截图".to_owned()
                    };
                    Ok::<_, String>((message, bytes))
                })
                .await;
            let _ = view.update_in(cx, |player, _, cx| match result {
                Ok((message, bytes)) => {
                    if mode != SnapshotMode::SaveAs {
                        let format = match format {
                            SnapshotFormat::Png => gpui::ImageFormat::Png,
                            SnapshotFormat::Jpeg => gpui::ImageFormat::Jpeg,
                        };
                        cx.write_to_clipboard(gpui::ClipboardItem::new_image(
                            &gpui::Image::from_bytes(format, bytes),
                        ));
                    }
                    player.show_toast(message, cx);
                }
                Err(error) => player.show_toast(format!("截图失败 · {error}"), cx),
            });
        })
        .detach();
    }
}

fn encode_snapshot(
    width: u32,
    height: u32,
    mut bgra: Vec<u8>,
    format: SnapshotFormat,
) -> Result<Vec<u8>, String> {
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let rgba = image::RgbaImage::from_raw(width, height, bgra).ok_or("无效的视频帧")?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    match format {
        SnapshotFormat::Png => rgba.write_to(&mut bytes, image::ImageFormat::Png),
        SnapshotFormat::Jpeg => {
            image::DynamicImage::ImageRgba8(rgba)
                .to_rgb8()
                .write_to(&mut bytes, image::ImageFormat::Jpeg)
        }
    }
    .map_err(|error| error.to_string())?;
    Ok(bytes.into_inner())
}

fn save_snapshot_as(mut path: PathBuf, bytes: &[u8], extension: &str) -> std::io::Result<PathBuf> {
    let confirmed = path
        .extension()
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(extension));
    if !confirmed {
        path.set_extension(extension);
    }
    let mut output = tempfile::NamedTempFile::new_in(path.parent().expect("snapshot directory"))?;
    output.write_all(bytes)?;
    if confirmed {
        output.persist(&path)?;
    } else {
        output.persist_noclobber(&path)?;
    }
    Ok(path)
}

#[cfg(target_os = "windows")]
fn native_window(window: &Window) -> Result<windows::Win32::Foundation::HWND, String> {
    let handle = HasWindowHandle::window_handle(window).map_err(|error| error.to_string())?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        unreachable!("Windows window handle");
    };
    Ok(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _))
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn native_window(window: &Window) -> Result<*mut objc::runtime::Object, String> {
    use objc::{msg_send, sel, sel_impl};

    let handle = HasWindowHandle::window_handle(window).map_err(|error| error.to_string())?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        unreachable!("AppKit window handle");
    };
    let view = handle.ns_view.as_ptr().cast::<objc::runtime::Object>();
    Ok(unsafe { msg_send![view, window] })
}

#[cfg(target_os = "windows")]
pub(super) fn set_topmost(window: &Window, topmost: bool) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    let order = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            native_window(window)?,
            Some(order),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    }
    .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub(super) fn set_topmost(window: &Window, topmost: bool) -> Result<(), String> {
    use objc::{msg_send, sel, sel_impl};

    let window = native_window(window)?;
    // NSFloatingWindowLevel and NSNormalWindowLevel.
    let level: isize = if topmost { 3 } else { 0 };
    let _: () = unsafe { msg_send![window, setLevel: level] };
    Ok(())
}

pub(super) fn minimize_window(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

        if let Ok(hwnd) = native_window(window) {
            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            return;
        }
    }
    window.minimize_window();
}

pub(super) fn toggle_maximized(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_RESTORE, ShowWindow};

        if let Ok(hwnd) = native_window(window) {
            let cmd = if window.is_maximized() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            let _ = unsafe { ShowWindow(hwnd, cmd) };
            return;
        }
    }
    window.zoom_window();
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub(super) fn hide_window_buttons(window: &Window) {
    use cocoa::{appkit::NSWindowButton, base::id};
    use objc::{msg_send, runtime::YES, sel, sel_impl};

    if let Ok(window) = native_window(window) {
        for kind in [
            NSWindowButton::NSWindowCloseButton,
            NSWindowButton::NSWindowMiniaturizeButton,
            NSWindowButton::NSWindowZoomButton,
        ] {
            let button: id = unsafe { msg_send![window, standardWindowButton: kind] };
            let _: () = unsafe { msg_send![button, setHidden: YES] };
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) fn set_window_visible(window: &Window, visible: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    if let Ok(hwnd) = native_window(window) {
        unsafe {
            let _ = ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
    if visible {
        window.activate_window();
    }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub(super) fn set_window_visible(window: &Window, visible: bool) {
    use objc::{msg_send, sel, sel_impl};

    if let Ok(window) = native_window(window) {
        let sender: *mut objc::runtime::Object = std::ptr::null_mut();
        if visible {
            let _: () = unsafe { msg_send![window, makeKeyAndOrderFront: sender] };
        } else {
            let _: () = unsafe { msg_send![window, orderOut: sender] };
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) fn double_click_interval() -> Duration {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

    Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub(super) fn double_click_interval() -> Duration {
    use objc::{class, msg_send, sel, sel_impl};

    let seconds: f64 = unsafe { msg_send![class!(NSEvent), doubleClickInterval] };
    Duration::from_secs_f64(seconds)
}

#[cfg(target_os = "windows")]
pub(super) fn restore_for_drag(window: &Window, anchor: f32, cx: &gpui::App) {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::{
            GetCursorPos, GetWindowRect, SW_RESTORE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            SetWindowPos, ShowWindow,
        },
    };

    let Ok(hwnd) = native_window(window) else {
        return;
    };
    let title_offset = (16.0 * window.scale_factor()).round() as i32;
    cx.foreground_executor()
        .spawn(async move {
            let mut cursor = POINT::default();
            let mut restored = RECT::default();
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                if GetCursorPos(&mut cursor).is_ok() && GetWindowRect(hwnd, &mut restored).is_ok() {
                    let offset = ((restored.right - restored.left) as f32 * anchor).round() as i32;
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        cursor.x - offset,
                        cursor.y - title_offset,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                    begin_window_move(hwnd);
                }
            }
        })
        .detach();
}

#[cfg(target_os = "windows")]
pub(super) fn start_window_drag(window: &Window) {
    if let Ok(hwnd) = native_window(window) {
        begin_window_move(hwnd);
    }
}

#[cfg(target_os = "windows")]
fn begin_window_move(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{HTCAPTION, PostMessageW, SC_MOVE, WM_SYSCOMMAND},
        },
    };

    unsafe {
        let _ = ReleaseCapture();
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM((SC_MOVE | HTCAPTION) as usize),
            LPARAM(0),
        );
    }
}

#[cfg(target_os = "windows")]
pub(super) fn resize_window(
    window: &Window,
    cx: &gpui::App,
    keep_bottom_right: bool,
    content_size: impl FnOnce(gpui::Size<Pixels>) -> gpui::Size<Pixels> + 'static,
) {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        },
    };

    let Ok(hwnd) = native_window(window) else {
        return;
    };
    let scale = window.scale_factor();
    cx.foreground_executor()
        .spawn(async move {
            let mut bounds = RECT::default();
            let mut client = RECT::default();
            let mut monitor = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            unsafe {
                let display = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                if GetWindowRect(hwnd, &mut bounds).is_ok()
                    && GetClientRect(hwnd, &mut client).is_ok()
                    && GetMonitorInfoW(display, &mut monitor).as_bool()
                {
                    let work = monitor.rcWork;
                    let border_width = bounds.right - bounds.left - client.right;
                    let border_height = bounds.bottom - bounds.top - client.bottom;
                    let dimensions = content_size(size(
                        px((work.right - work.left - border_width) as f32 / scale),
                        px((work.bottom - work.top - border_height) as f32 / scale),
                    ));
                    let width = (f32::from(dimensions.width) * scale).round() as i32 + border_width;
                    let height =
                        (f32::from(dimensions.height) * scale).round() as i32 + border_height;
                    let (x, y) = if keep_bottom_right {
                        (bounds.right - width, bounds.bottom - height)
                    } else {
                        (
                            (bounds.left + bounds.right - width) / 2,
                            (bounds.top + bounds.bottom - height) / 2,
                        )
                    };
                    let x = x.min(work.right - width).max(work.left);
                    let y = y.min(work.bottom - height).max(work.top);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        x,
                        y,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        })
        .detach();
}

#[cfg(target_os = "macos")]
#[allow(deprecated, unexpected_cfgs)]
pub(super) fn resize_window(
    window: &Window,
    cx: &gpui::App,
    keep_bottom_right: bool,
    content_size: impl FnOnce(gpui::Size<Pixels>) -> gpui::Size<Pixels> + 'static,
) {
    use cocoa::{
        appkit::{NSScreen, NSWindow},
        base::{YES, id},
        foundation::{NSPoint, NSRect, NSSize},
    };
    use objc::{msg_send, rc::StrongPtr, sel, sel_impl};

    let Ok(window) = native_window(window) else {
        return;
    };
    let window = unsafe { StrongPtr::retain(window) };
    cx.foreground_executor()
        .spawn(async move {
            let window: id = *window;
            unsafe {
                let frame = window.frame();
                let mut screen: id = msg_send![window, screen];
                if screen.is_null() {
                    screen = NSScreen::mainScreen(cocoa::base::nil);
                }
                if screen.is_null() {
                    return;
                }
                let work: NSRect = screen.visibleFrame();
                let content: NSRect = msg_send![window, contentRectForFrameRect: frame];
                let border_width = frame.size.width - content.size.width;
                let border_height = frame.size.height - content.size.height;
                let dimensions = content_size(size(
                    px((work.size.width - border_width) as f32),
                    px((work.size.height - border_height) as f32),
                ));
                let width = f64::from(f32::from(dimensions.width)) + border_width;
                let height = f64::from(f32::from(dimensions.height)) + border_height;
                let (x, y) = if keep_bottom_right {
                    (frame.origin.x + frame.size.width - width, frame.origin.y)
                } else {
                    (
                        frame.origin.x + (frame.size.width - width) / 2.0,
                        frame.origin.y + (frame.size.height - height) / 2.0,
                    )
                };
                window.setFrame_display_(
                    NSRect::new(
                        NSPoint::new(
                            x.min(work.origin.x + work.size.width - width)
                                .max(work.origin.x),
                            y.min(work.origin.y + work.size.height - height)
                                .max(work.origin.y),
                        ),
                        NSSize::new(width, height),
                    ),
                    YES,
                );
            }
        })
        .detach();
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub(super) fn start_window_drag(window: &Window) {
    use objc::{class, msg_send, runtime::Object, sel, sel_impl};

    if let Ok(window) = native_window(window) {
        unsafe {
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let event: *mut Object = msg_send![app, currentEvent];
            let _: () = msg_send![window, performWindowDragWithEvent: event];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::save_snapshot_as;

    #[test]
    fn snapshot_cannot_replace_a_file_at_a_rewritten_path() {
        let directory = tempfile::tempdir().unwrap();
        let selected = directory.path().join("picture");
        let destination = selected.with_extension("png");
        std::fs::write(&destination, b"existing picture").unwrap();

        let error = save_snapshot_as(selected, b"new screenshot", "png").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&destination).unwrap(), b"existing picture");

        assert_eq!(
            save_snapshot_as(destination.clone(), b"new screenshot", "png").unwrap(),
            destination
        );
        assert_eq!(std::fs::read(destination).unwrap(), b"new screenshot");
    }
}

#[cfg(target_os = "windows")]
mod windows_desktop {
    use std::{cell::Cell, os::windows::ffi::OsStrExt, rc::Rc};

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
            Graphics::{
                Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute},
                Gdi::{
                    ClientToScreen, CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn,
                },
            },
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
            UI::{
                HiDpi::GetDpiForWindow,
                Shell::{
                    DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                    NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
                },
                WindowsAndMessaging::{
                    AppendMenuW, CreatePopupMenu, DestroyMenu, GWL_STYLE, GetClientRect,
                    GetCursorPos, GetWindowLongW, GetWindowRect, HICON, HTBOTTOM, HTBOTTOMLEFT,
                    HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
                    ICON_SMALL, IsIconic, IsZoomed, MF_STRING, PostMessageW,
                    RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW,
                    SetForegroundWindow, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                    TrackPopupMenu, WM_APP, WM_CLOSE,
                    WM_DPICHANGED, WM_GETICON, WM_LBUTTONUP, WM_NCDESTROY, WM_NCHITTEST, WM_NULL,
                    WM_RBUTTONUP, WM_SIZE, WS_THICKFRAME,
                },
            },
        },
        core::{PCWSTR, w},
    };

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("Solo Player");
    const TRAY_MESSAGE: u32 = WM_APP + 0x511;
    const SUBCLASS: usize = TRAY_MESSAGE as usize;

    fn hwnd(window: &Window) -> HWND {
        let handle = HasWindowHandle::window_handle(window).expect("native window handle");
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            unreachable!("Windows window handle");
        };
        HWND(handle.hwnd.get() as *mut _)
    }

    pub(in crate::player) fn configure_window_frame(window: &Window) {
        let hwnd = hwnd(window);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&DWMWA_COLOR_NONE as *const u32).cast(),
                size_of::<u32>() as u32,
            );
            if SetWindowSubclass(hwnd, Some(frame_message), 0, 0).as_bool() {
                update_window_region(hwnd);
            }
        }
    }

    fn is_resizable_window(hwnd: HWND) -> bool {
        unsafe {
            !IsZoomed(hwnd).as_bool()
                && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0
        }
    }

    fn update_window_region(hwnd: HWND) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                return;
            }
            if !is_resizable_window(hwnd) {
                SetWindowRgn(hwnd, None, true);
                return;
            }
            let mut outer = RECT::default();
            let mut client = RECT::default();
            let mut origin = POINT::default();
            if GetWindowRect(hwnd, &mut outer).is_err()
                || GetClientRect(hwnd, &mut client).is_err()
                || !ClientToScreen(hwnd, &mut origin).as_bool()
            {
                return;
            }

            let left = origin.x - outer.left;
            let top = origin.y - outer.top;
            let diameter = (32 * GetDpiForWindow(hwnd) as i32 + 48) / 96;
            let region = CreateRoundRectRgn(
                left,
                top,
                left + client.right + 1,
                top + client.bottom + 1,
                diameter,
                diameter,
            );
            if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }

    unsafe extern "system" fn frame_message(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(frame_message), id);
            }
        }
        let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        match msg {
            WM_SIZE | WM_DPICHANGED => update_window_region(hwnd),
            WM_NCHITTEST
                if (result.0 == HTCLIENT as isize || result.0 == HTTOP as isize)
                    && is_resizable_window(hwnd) =>
            {
                return resize_hit_test(hwnd, lparam);
            }
            _ => {}
        }
        result
    }

    fn resize_hit_test(hwnd: HWND, lparam: LPARAM) -> LRESULT {
        let mut point = POINT {
            x: lparam.0 as i16 as i32,
            y: (lparam.0 >> 16) as i16 as i32,
        };
        let mut client = RECT::default();
        unsafe {
            if !ScreenToClient(hwnd, &mut point).as_bool()
                || GetClientRect(hwnd, &mut client).is_err()
            {
                return LRESULT(HTCLIENT as isize);
            }
        }
        // The rounded region clips away the native resize frame.
        let edge = (6 * unsafe { GetDpiForWindow(hwnd) } as i32 + 48) / 96;
        let left = point.x < edge;
        let right = point.x >= client.right - edge;
        let top = point.y < edge;
        let bottom = point.y >= client.bottom - edge;
        LRESULT(match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => HTCLIENT,
        } as isize)
    }

    pub(in crate::player) fn is_minimized(window: &Window) -> bool {
        unsafe { IsIconic(hwnd(window)).as_bool() }
    }

    pub(in crate::player) fn starts_on_login() -> Result<bool, String> {
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                RRF_RT_REG_SZ,
                None,
                None,
                None,
            )
        };
        match result {
            ERROR_FILE_NOT_FOUND => Ok(false),
            result => result
                .ok()
                .map(|()| true)
                .map_err(|error| error.to_string()),
        }
    }

    pub(in crate::player) fn set_start_on_login(enabled: bool) -> Result<(), String> {
        if enabled {
            return write_registry_string(RUN, NAME, &launch_command("")?);
        }
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        result.ok().map_err(|error| error.to_string())
    }

    fn launch_command(arguments: &str) -> Result<Vec<u16>, String> {
        let path = std::env::current_exe().map_err(|error| error.to_string())?;
        Ok([u16::from(b'"')]
            .into_iter()
            .chain(path.as_os_str().encode_wide())
            .chain([u16::from(b'"')])
            .chain(arguments.encode_utf16())
            .chain([0])
            .collect())
    }

    fn write_registry_string(key: PCWSTR, name: PCWSTR, text: &[u16]) -> Result<(), String> {
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ.0,
                Some(text.as_ptr().cast()),
                std::mem::size_of_val(text) as u32,
            )
        }
        .ok()
        .map_err(|error| error.to_string())
    }

    pub(in crate::player) fn register_file_associations(selected: &[String]) -> Result<(), String> {
        let capabilities = w!("Software\\Solo Player\\Capabilities");
        let associations = w!("Software\\Solo Player\\Capabilities\\FileAssociations");
        let prog_id = w!("SoloPlayer.Media");
        let command = launch_command(" \"%1\"")?;
        // Each value includes the UTF-16 terminator required by REG_SZ.
        let write = |key, name, value: PCWSTR| {
            let value =
                unsafe { std::slice::from_raw_parts(value.as_ptr(), value.as_wide().len() + 1) };
            write_registry_string(key, name, value)
        };
        write(
            w!("Software\\Classes\\SoloPlayer.Media"),
            PCWSTR::null(),
            w!("Solo Player 媒体"),
        )?;
        write_registry_string(
            w!("Software\\Classes\\SoloPlayer.Media\\shell\\open\\command"),
            PCWSTR::null(),
            &command,
        )?;
        write(capabilities, w!("ApplicationName"), NAME)?;
        write(
            capabilities,
            w!("ApplicationDescription"),
            w!("播放本地音频和视频"),
        )?;
        for extension in crate::library::VIDEO_EXTENSIONS
            .iter()
            .chain(crate::library::AUDIO_EXTENSIONS)
        {
            let key: Vec<u16> = [u16::from(b'.')]
                .into_iter()
                .chain(extension.encode_utf16())
                .chain([0])
                .collect();
            let name = PCWSTR(key.as_ptr());
            if selected.iter().any(|value| value == extension) {
                write(associations, name, prog_id)?;
            } else {
                let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, associations, name) };
                if result != ERROR_FILE_NOT_FOUND {
                    result.ok().map_err(|error| error.to_string())?;
                }
            }
        }
        write(w!("Software\\RegisteredApplications"), NAME, capabilities)
    }

    pub(in crate::player) struct Tray {
        state: Rc<TrayState>,
    }

    struct TrayState {
        icon: NOTIFYICONDATAW,
        taskbar_created: u32,
        hidden: Cell<bool>,
        exiting: Cell<bool>,
    }

    impl Tray {
        pub(in crate::player) fn new(window: &Window) -> Result<Self, String> {
            let hwnd = hwnd(window);
            let mut icon = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: TRAY_MESSAGE,
                hIcon: HICON(unsafe {
                    SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_SMALL as usize)), None).0
                        as *mut _
                }),
                ..Default::default()
            };
            let name = unsafe { NAME.as_wide() };
            icon.szTip[..name.len()].copy_from_slice(name);
            let state = Rc::new(TrayState {
                icon,
                taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
                hidden: Cell::new(false),
                exiting: Cell::new(false),
            });
            let installed = unsafe {
                SetWindowSubclass(
                    hwnd,
                    Some(tray_message),
                    SUBCLASS,
                    Rc::as_ptr(&state) as usize,
                )
            };
            installed.ok().map_err(|error| error.to_string())?;
            Ok(Self { state })
        }

        pub(in crate::player) fn hide(&self) -> Result<(), String> {
            unsafe { Shell_NotifyIconW(NIM_ADD, &self.state.icon) }
                .ok()
                .map_err(|error| error.to_string())?;
            self.state.hidden.set(true);
            unsafe {
                let _ = ShowWindow(self.state.icon.hWnd, SW_HIDE);
            }
            Ok(())
        }

        pub(in crate::player) fn take_exit_request(&self) -> bool {
            self.state.exiting.replace(false)
        }
    }

    impl TrayState {
        fn remove_icon(&self) {
            if self.hidden.replace(false) {
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &self.icon);
                }
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            self.state.remove_icon();
            unsafe {
                let _ = RemoveWindowSubclass(self.state.icon.hWnd, Some(tray_message), SUBCLASS);
            }
        }
    }

    unsafe extern "system" fn tray_message(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        data: usize,
    ) -> LRESULT {
        let ptr = data as *const TrayState;
        unsafe { Rc::increment_strong_count(ptr) };
        let state = unsafe { Rc::from_raw(ptr) };
        if msg == TRAY_MESSAGE {
            let command = match lparam.0 as u32 {
                WM_LBUTTONUP => 1,
                WM_RBUTTONUP => tray_menu(hwnd).unwrap_or(0),
                _ => 0,
            };
            match command {
                1 => {
                    state.remove_icon();
                    unsafe {
                        let show = if IsIconic(hwnd).as_bool() {
                            SW_RESTORE
                        } else {
                            SW_SHOW
                        };
                        let _ = ShowWindow(hwnd, show);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                2 => unsafe {
                    if PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok() {
                        state.exiting.set(true);
                    }
                },
                _ => {}
            }
            return LRESULT(0);
        }
        if msg == WM_NCDESTROY {
            state.remove_icon();
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(tray_message), SUBCLASS);
            }
        } else if msg == state.taskbar_created && state.hidden.get() {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &state.icon);
            }
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    fn tray_menu(hwnd: HWND) -> windows::core::Result<i32> {
        let mut pointer = POINT::default();
        unsafe {
            GetCursorPos(&mut pointer)?;
            let menu = CreatePopupMenu()?;
            let result = (|| {
                AppendMenuW(menu, MF_STRING, 1, w!("打开 Solo Player"))?;
                AppendMenuW(menu, MF_STRING, 2, w!("退出 Solo Player"))?;
                let _ = SetForegroundWindow(hwnd);
                let command = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    pointer.x,
                    pointer.y,
                    None,
                    hwnd,
                    None,
                );
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                Ok(command.0)
            })();
            let _ = DestroyMenu(menu);
            result
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) use windows_desktop::*;

#[cfg(target_os = "macos")]
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "macos")]
pub(super) fn starts_on_login() -> Result<bool, String> {
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let service: cocoa::base::id = msg_send![class!(SMAppService), mainAppService];
        let status: isize = msg_send![service, status];
        Ok(status == 1 || status == 2)
    }
}

#[cfg(target_os = "macos")]
pub(super) fn set_start_on_login(enabled: bool) -> Result<(), String> {
    use cocoa::base::{BOOL, YES, id, nil};
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let service: id = msg_send![class!(SMAppService), mainAppService];
        let mut error: id = nil;
        let success: BOOL = if enabled {
            msg_send![service, registerAndReturnError: &mut error]
        } else {
            msg_send![service, unregisterAndReturnError: &mut error]
        };
        if success == YES {
            Ok(())
        } else {
            let description: id = msg_send![error, localizedDescription];
            let utf8: *const std::ffi::c_char = msg_send![description, UTF8String];
            if utf8.is_null() {
                Err("无法修改开机自启状态".into())
            } else {
                Err(std::ffi::CStr::from_ptr(utf8)
                    .to_string_lossy()
                    .into_owned())
            }
        }
    }
}

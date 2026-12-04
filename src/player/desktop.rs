#[cfg(target_os = "windows")]
mod windows_desktop {
    use std::{cell::Cell, os::windows::ffi::OsStrExt, path::PathBuf, rc::Rc};

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::{
        Win32::{
            Foundation::{
                ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
            },
            Graphics::{
                Dwm::{
                    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
                    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
                    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
                },
                Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
            },
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
            },
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW,
                RegGetValueW, RegSetKeyValueW,
            },
            UI::{
                Controls::MARGINS,
                HiDpi::GetDpiForWindow,
                Shell::{
                    Common::COMDLG_FILTERSPEC, DefSubclassProc, FOS_ALLOWMULTISELECT,
                    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog,
                    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                    RemoveWindowSubclass, SIGDN_FILESYSPATH, SetWindowSubclass, Shell_NotifyIconW,
                },
                WindowsAndMessaging::{
                    AppendMenuW, CreatePopupMenu, DestroyMenu, GWL_STYLE, GetCursorPos,
                    GetWindowLongW, GetWindowRect, HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
                    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_SMALL, IsIconic,
                    IsZoomed, MF_STRING, MINMAXINFO, PostMessageW, RegisterWindowMessageW, SW_HIDE,
                    SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                    SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
                    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_GETICON,
                    WM_GETMINMAXINFO, WM_LBUTTONUP, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
                    WM_NULL, WM_RBUTTONUP, WS_THICKFRAME,
                },
            },
        },
        core::{PCWSTR, w},
    };

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("Solo Player");
    const TRAY_MESSAGE: u32 = WM_APP + 0x511;
    const SUBCLASS: usize = TRAY_MESSAGE as usize;
    const FRAME_SUBCLASS: usize = TRAY_MESSAGE as usize + 1;

    fn hwnd(window: &Window) -> HWND {
        let handle = HasWindowHandle::window_handle(window).expect("native window handle");
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            unreachable!("Windows window handle");
        };
        HWND(handle.hwnd.get() as *mut _)
    }

    pub(in crate::player) fn configure_window_frame(window: &Window) {
        let hwnd = hwnd(window);
        let corner = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&DWMWA_COLOR_NONE as *const u32).cast(),
                size_of::<u32>() as u32,
            );
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let _ = SetWindowSubclass(hwnd, Some(frame_message), FRAME_SUBCLASS, 0);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    unsafe extern "system" fn frame_message(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(frame_message), FRAME_SUBCLASS);
            }
        } else if msg == WM_NCCALCSIZE && wparam.0 != 0 && !unsafe { IsZoomed(hwnd).as_bool() } {
            // Keep the client area flush with all four window edges when not maximized so
            // GPUI's non-client insets do not leave thin unpainted black borders around the video.
            return LRESULT(0);
        } else if msg == WM_GETMINMAXINFO {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
            let minmax = lparam.0 as *mut MINMAXINFO;
            if !minmax.is_null() {
                unsafe {
                    (*minmax).ptMinTrackSize.x =
                        (crate::player::MIN_WINDOW_WIDTH * scale).round() as i32;
                    (*minmax).ptMinTrackSize.y =
                        (crate::player::MIN_WINDOW_HEIGHT * scale).round() as i32;
                }
            }
            return res;
        } else if msg == WM_NCHITTEST {
            let hit = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            let resizable = (unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_THICKFRAME.0) != 0;
            if resizable
                && !unsafe { IsZoomed(hwnd).as_bool() }
                && !unsafe { IsIconic(hwnd).as_bool() }
                && matches!(
                    hit.0 as u32,
                    HTCLIENT | HTTOP | HTLEFT | HTRIGHT | HTBOTTOM | 0
                )
            {
                let mut rect = RECT::default();
                let has_rect = unsafe {
                    DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_EXTENDED_FRAME_BOUNDS,
                        (&mut rect as *mut RECT).cast(),
                        size_of::<RECT>() as u32,
                    )
                    .is_ok()
                        || GetWindowRect(hwnd, &mut rect).is_ok()
                };
                let mut fullscreen = false;
                if has_rect {
                    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
                        let m = info.rcMonitor;
                        fullscreen = rect.left <= m.left
                            && rect.top <= m.top
                            && rect.right >= m.right
                            && rect.bottom >= m.bottom;
                    }
                }
                if has_rect && !fullscreen {
                    let x = (lparam.0 & 0xffff) as i16 as i32;
                    let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                    let border = 8;
                    let left = x < rect.left + border;
                    let right = x >= rect.right - border;
                    let top = y < rect.top + border;
                    let bottom = y >= rect.bottom - border;
                    let edge = match (left, right, top, bottom) {
                        (true, _, true, _) => Some(HTTOPLEFT),
                        (_, true, true, _) => Some(HTTOPRIGHT),
                        (true, _, _, true) => Some(HTBOTTOMLEFT),
                        (_, true, _, true) => Some(HTBOTTOMRIGHT),
                        (true, _, _, _) => Some(HTLEFT),
                        (_, true, _, _) => Some(HTRIGHT),
                        (_, _, true, _) => Some(HTTOP),
                        (_, _, _, true) => Some(HTBOTTOM),
                        _ => None,
                    };
                    if let Some(edge) = edge {
                        return LRESULT(edge as isize);
                    }
                }
            }
            return hit;
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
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
            if !self.state.hidden.get() {
                unsafe { Shell_NotifyIconW(NIM_ADD, &self.state.icon) }
                    .ok()
                    .map_err(|error| error.to_string())?;
                self.state.hidden.set(true);
            }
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

    pub(in crate::player) fn window_hwnd(window: &Window) -> isize {
        hwnd(window).0 as isize
    }

    pub(in crate::player) fn system_http_proxy() -> Option<String> {
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
        let mut enabled: u32 = 0;
        let mut enabled_len = size_of::<u32>() as u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyEnable"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut enabled as *mut u32).cast()),
                Some(&mut enabled_len),
            )
        };
        if ok.is_err() || enabled == 0 {
            return None;
        }
        let mut bytes = 0u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyServer"),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
        };
        if ok.is_err() || bytes < 2 {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize) / 2 + 1];
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyServer"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if ok.is_err() {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
        if raw.is_empty() {
            return None;
        }
        let selected = if raw.contains('=') {
            raw.split(';')
                .find_map(|part| part.trim().strip_prefix("http="))
                .or_else(|| {
                    raw.split(';')
                        .find_map(|part| part.trim().strip_prefix("https="))
                })
                .map(str::trim)
                .unwrap_or("")
                .to_owned()
        } else {
            raw
        };
        if selected.is_empty() {
            return None;
        }
        if selected.contains("://") {
            Some(selected)
        } else {
            Some(format!("http://{selected}"))
        }
    }

    pub(in crate::player) fn pick_filtered_files(
        owner_hwnd: isize,
        title: &str,
        filter_name: &str,
        pattern: &str,
        multiple: bool,
    ) -> Result<Option<Vec<PathBuf>>, String> {
        let to_wide = |text: &str| -> Vec<u16> {
            text.encode_utf16().chain([0]).collect()
        };
        let title_w = to_wide(title);
        let filter_name_w = to_wide(filter_name);
        let pattern_w = to_wide(pattern);

        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let should_uninit = com_hr.is_ok();
            let result = (|| -> windows::core::Result<Option<Vec<PathBuf>>> {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let mut options = dialog.GetOptions()?;
                options |= FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
                if multiple {
                    options |= FOS_ALLOWMULTISELECT;
                }
                dialog.SetOptions(options)?;
                dialog.SetTitle(PCWSTR(title_w.as_ptr()))?;
                dialog.SetOkButtonLabel(PCWSTR(title_w.as_ptr()))?;
                let specs = [COMDLG_FILTERSPEC {
                    pszName: PCWSTR(filter_name_w.as_ptr()),
                    pszSpec: PCWSTR(pattern_w.as_ptr()),
                }];
                dialog.SetFileTypes(&specs)?;
                dialog.SetFileTypeIndex(1)?;

                if let Err(error) = dialog.Show(Some(HWND(owner_hwnd as *mut _))) {
                    if error.code() == windows::core::HRESULT::from_win32(ERROR_CANCELLED.0) {
                        return Ok(None);
                    }
                    return Err(error);
                }

                let items = dialog.GetResults()?;
                let count = items.GetCount()?;
                let mut paths = Vec::with_capacity(count as usize);
                for index in 0..count {
                    let item = items.GetItemAt(index)?;
                    let raw = item.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let mut len = 0;
                    while *raw.0.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(raw.0, len);
                    let path = PathBuf::from(String::from_utf16_lossy(slice));
                    CoTaskMemFree(Some(raw.0.cast()));
                    paths.push(path);
                }
                Ok(Some(paths))
            })();
            if should_uninit {
                CoUninitialize();
            }
            result.map_err(|error| error.to_string())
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

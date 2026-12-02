#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod ed2k;
mod icons;
mod library;
mod media;
mod online_subtitles;
mod player;
mod preview;
mod speech;
mod torrent;

use std::path::PathBuf;

use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};
use player::{
    ActualSize, Back, Forward, Fullscreen, LeaveFullscreen, Mute, Next, NextChapter, Open,
    OpenLink, OpenSettings, PictureInPicture, Player, Previous, PreviousChapter, RotateLeft,
    RotateRight, ShowSidebar, ShowSubtitles, Snapshot, Stop, Toggle, VolumeDown, VolumeUp,
};

#[cfg(target_os = "macos")]
gpui::actions!(solo, [Quit]);

fn main() {
    let media_paths = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let library_path = library::Library::data_path();
    let library = library_path
        .as_deref()
        .ok_or_else(|| "无法确定播放记录目录".to_owned())
        .and_then(|path| {
            library::Library::load(path).map_err(|error| format!("无法读取播放记录 · {error}"))
        });
    let app = Application::new().with_assets(icons::IconAssets);
    #[cfg(target_os = "macos")]
    let finder_paths = {
        let (sender, receiver) = std::sync::mpsc::channel();
        app.on_open_urls(move |urls| {
            let paths: Vec<PathBuf> = urls
                .into_iter()
                .filter_map(|url| {
                    gpui::http_client::Url::parse(&url)
                        .ok()?
                        .to_file_path()
                        .ok()
                })
                .collect();
            if !paths.is_empty() {
                let _ = sender.send(paths);
            }
        });
        receiver
    };
    app.run(move |cx: &mut App| {
        let open_key = if cfg!(target_os = "macos") {
            "cmd-o"
        } else {
            "ctrl-o"
        };
        cx.bind_keys([
            KeyBinding::new(open_key, Open, None),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-,"
                } else {
                    "ctrl-,"
                },
                OpenSettings,
                None,
            ),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-shift-o"
                } else {
                    "ctrl-shift-o"
                },
                OpenLink,
                None,
            ),
            KeyBinding::new("space", Toggle, Some("!HomeSearch")),
            KeyBinding::new("left", Back, Some("!HomeSearch")),
            KeyBinding::new("right", Forward, Some("!HomeSearch")),
            KeyBinding::new("up", VolumeUp, Some("!HomeSearch")),
            KeyBinding::new("down", VolumeDown, Some("!HomeSearch")),
            KeyBinding::new("m", Mute, Some("!HomeSearch")),
            KeyBinding::new("f", Fullscreen, Some("!HomeSearch")),
            KeyBinding::new("escape", LeaveFullscreen, Some("!HomeSearch")),
            KeyBinding::new("r", RotateRight, Some("!HomeSearch")),
            KeyBinding::new("shift-r", RotateLeft, Some("!HomeSearch")),
            KeyBinding::new("s", ShowSubtitles, Some("!HomeSearch")),
            KeyBinding::new("p", ShowSidebar, Some("!HomeSearch")),
            KeyBinding::new("pageup", Previous, Some("!HomeSearch")),
            KeyBinding::new("pagedown", Next, Some("!HomeSearch")),
            KeyBinding::new("x", Stop, Some("!HomeSearch")),
            KeyBinding::new("c", Snapshot, Some("!HomeSearch")),
            KeyBinding::new("i", PictureInPicture, Some("!HomeSearch")),
            KeyBinding::new("z", ActualSize, Some("!HomeSearch")),
            KeyBinding::new("[", PreviousChapter, Some("!HomeSearch")),
            KeyBinding::new("]", NextChapter, Some("!HomeSearch")),
        ]);
        #[cfg(target_os = "macos")]
        {
            use gpui::{Menu, MenuItem};
            use player::{ExportVideo, ExtractAudio, OpenPhotos, ResetRotation, ToggleTopmost};
            cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.set_menus(vec![
                Menu {
                    name: "Solo Player".into(),
                    items: vec![MenuItem::action("退出 Solo Player", Quit)],
                },
                Menu {
                    name: "文件".into(),
                    items: vec![
                        MenuItem::action("打开文件…", Open),
                        MenuItem::action("打开链接…", OpenLink),
                        MenuItem::action("打开图片…", OpenPhotos),
                        MenuItem::action("提取当前音轨为 WAV…", ExtractAudio),
                        MenuItem::action("导出视频为 MP4…", ExportVideo),
                    ],
                },
                Menu {
                    name: "播放".into(),
                    items: vec![
                        MenuItem::action("播放或暂停", Toggle),
                        MenuItem::action("停止", Stop),
                        MenuItem::action("上一项", Previous),
                        MenuItem::action("下一项", Next),
                    ],
                },
                Menu {
                    name: "画面".into(),
                    items: vec![
                        MenuItem::action("向左旋转 90°", RotateLeft),
                        MenuItem::action("向右旋转 90°", RotateRight),
                        MenuItem::action("恢复方向", ResetRotation),
                        MenuItem::action("字幕", ShowSubtitles),
                        MenuItem::action("侧边栏", ShowSidebar),
                        MenuItem::action("全屏", Fullscreen),
                        MenuItem::action("切换窗口置顶", ToggleTopmost),
                        MenuItem::action("原始尺寸或适应窗口", ActualSize),
                        MenuItem::action("画中画", PictureInPicture),
                        MenuItem::action("保存截图…", Snapshot),
                    ],
                },
            ]);
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let (width, height) = library
            .as_ref()
            .ok()
            .and_then(|library| library.window_size)
            .unwrap_or((1040.0, 680.0));
        let min_size = size(px(player::MIN_WINDOW_WIDTH), px(player::MIN_WINDOW_HEIGHT));
        let bounds = Bounds::centered(
            None,
            size(
                px(width).max(min_size.width),
                px(height).max(min_size.height),
            ),
            cx,
        );
        let player = cx
            .open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Solo Player".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(min_size),
                    ..Default::default()
                },
                |window, cx| {
                    #[cfg(target_os = "windows")]
                    set_window_icon(window);
                    cx.new(|cx| Player::new(media_paths, library_path, library, window, cx))
                },
            )
            .expect("open Solo Player window");
        #[cfg(target_os = "macos")]
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let paths: Vec<_> = finder_paths.try_iter().flatten().collect();
                if !paths.is_empty()
                    && player
                        .update(cx, |player, window, cx| {
                            player.add_paths(paths, true, window, cx);
                            window.activate_window();
                        })
                        .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        #[cfg(not(target_os = "macos"))]
        let _ = player;
        cx.activate(true);
    });
}

#[cfg(target_os = "windows")]
fn set_window_icon(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::{
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW,
                SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_SETICON,
            },
        },
        core::PCWSTR,
    };

    let handle = HasWindowHandle::window_handle(window).expect("native window handle");
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        unreachable!("Windows window handle");
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    unsafe {
        let module = GetModuleHandleW(None).expect("Solo Player module");
        for (kind, width, height) in [
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            (ICON_BIG, SM_CXICON, SM_CYICON),
        ] {
            let icon = LoadImageW(
                Some(HINSTANCE(module.0)),
                PCWSTR(101 as *const u16),
                IMAGE_ICON,
                GetSystemMetrics(width),
                GetSystemMetrics(height),
                LR_SHARED,
            )
            .expect("Solo Player icon resource");
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
}

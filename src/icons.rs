use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Svg, prelude::*, px, rgb, svg};

pub struct IconAssets;

macro_rules! icons {
    ($($name:ident => $path:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub enum Icon {
            $($name),+
        }

        impl Icon {
            pub fn element(self, color: u32) -> Svg {
                let path = match self {
                    $(Self::$name => concat!("icons/", stringify!($name), ".svg")),+
                };
                svg().path(path).size(px(22.0)).flex_shrink_0().text_color(rgb(color))
            }
        }

        impl AssetSource for IconAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                let svg = match path {
                    $(concat!("icons/", stringify!($name), ".svg") => concat!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">"#,
                        r#"<path fill="none" stroke="black" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d=""#,
                        $path,
                        r#""/></svg>"#,
                    ),)+
                    _ => return Ok(None),
                };
                Ok(Some(Cow::Borrowed(svg.as_bytes())))
            }

            fn list(&self, path: &str) -> Result<Vec<SharedString>> {
                Ok([$(concat!("icons/", stringify!($name), ".svg")),+]
                    .into_iter()
                    .filter(|name| name.starts_with(path))
                    .map(SharedString::from)
                    .collect())
            }
        }
    };
}

icons! {
    Folder => "M3 18V6a2 2 0 0 1 2-2h4l2 3h7a2 2 0 0 1 2 2v1 M3 18l3-8h16l-3 8a2 2 0 0 1-2 1H5a2 2 0 0 1-2-1Z",
    FolderLocate => "M3 17V6a2 2 0 0 1 2-2h4l2 3h8a2 2 0 0 1 2 2v2 M3 17a2 2 0 0 0 2 2h7 M14 20l6-6m0 0h-4m4 0v4",
    FolderPlay => "M3 17V6a2 2 0 0 1 2-2h4l2 3h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z M10.5 11.2 15 13.8l-4.5 2.6Z",
    Home => "M3 10l9-7 9 7v10H3zm6 10v-6h6v6",
    Eye => "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
    EyeOff => "M3 3l18 18 M10.6 10.6a2 2 0 0 0 2.8 2.8 M9.9 5.1A10.6 10.6 0 0 1 12 5c6.5 0 10 7 10 7a18.5 18.5 0 0 1-3.2 4.3 M6.6 6.6A18.4 18.4 0 0 0 2 12s3.5 7 10 7a10.4 10.4 0 0 0 4.9-1.2",
    PanelLeft => "M3 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5Z M9 3v18",
    Gif => "M3 5h18v14H3zM8 9H6v6h3v-3H8m4-3v6m6-6h-3v6m0-3h2",
    Album => "M5 4h12a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Zm-2 11 4-4 4 4 3-3 5 4m-9-8h.01M7 21h12a3 3 0 0 0 3-3V8",
    Link => "M10 8l3-3a4 4 0 0 1 6 6l-3 3 M8 10l-3 3a4 4 0 0 0 6 6l3-3 M8.5 15.5l7-7",
    Search => "M19 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 5 5",
    Play => "M7 4.5 19 12 7 19.5Z",
    Pause => "M8 5v14 M16 5v14",
    Replay => "M3 5v6h6 M3.5 11a8.5 8.5 0 1 1 2 7",
    Back => "m11 5-7 7 7 7m9-14-7 7 7 7",
    Forward => "m4 5 7 7-7 7m9-14 7 7-7 7",
    Volume => "M3 9v6h4l5 4V5L7 9Z M15 9a4 4 0 0 1 0 6m3-9a8 8 0 0 1 0 12",
    Muted => "M3 9v6h4l5 4V5L7 9Z M16 9l6 6m0-6-6 6",
    Fullscreen => "M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6",
    ExitFullscreen => "M3 9h6V3m6 0v6h6m0 6h-6v6m-6 0v-6H3",
    MaximizeWindow => "M4 4h16v16H4z",
    RestoreWindow => "M8 6V3h13v13h-3M3 8h13v13H3z",
    RotateLeft => "M3 3v6h6 M3 9a9 9 0 0 1 10-5 M10 12h10v8H10Z",
    RotateRight => "M21 3v6h-6 M21 9a9 9 0 0 0-10-5 M4 12h10v8H4Z",
    ResetRotation => "M3 4v5h5 M3 9a8 8 0 0 1 13-4 M5 12h14a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z",
    FlipHorizontal => "M12 3v18 M8 7l-5 5 5 5V7Z M16 7l5 5-5 5V7Z",
    FlipVertical => "M3 12h18 M7 8l5-5 5 5H7Z M7 16l5 5 5-5H7Z",
    Subtitles => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M6 11h5m3 0h4M6 15h12",
    SubtitlesOff => "M8 5h12a1 1 0 0 1 1 1v10m-5 3H4a1 1 0 0 1-1-1V8m3 7h5M3 3l18 18",
    CaptionFile => "M5 3h9l5 5v13H5ZM14 3v5h5M8 13h8m-8 4h8",
    Waveform => "M3 10v4m4-7v10m5-14v18m5-14v10m4-7v4",
    List => "M3 6h1m-1 6h1m-1 6h1M8 6h13M8 12h13M8 18h13",
    History => "M3 5v6h6 M3.5 11a8.5 8.5 0 1 1 2 7M12 7v5l3 2",
    Previous => "M5 5v14 M19 5 8 12l11 7Z",
    Next => "M19 5v14 M5 5l11 7-11 7Z",
    Plus => "M5 12h14M12 5v14",
    Minus => "M5 12h14",
    Left => "m15 5-7 7 7 7",
    Right => "m9 5 7 7-7 7",
    Trash => "M4 6h16m-11 0V3h6v3M6 9l1 11h10l1-11m-8 1v7m4-7v7",
    Stop => "M6 6h12v12H6Z",
    Audio => "M9 17V5l11-2v12M9 17c0 1.4-1.6 2.5-3.5 2.5S2 18.4 2 17s1.6-2.5 3.5-2.5S9 15.6 9 17Zm11-2c0 1.4-1.6 2.5-3.5 2.5S13 16.4 13 15s1.6-2.5 3.5-2.5S20 13.6 20 15Z",
    Camera => "M3 8a1 1 0 0 1 1-1h4l2-3h4l2 3h4a1 1 0 0 1 1 1v11H3Z M16 13a4 4 0 1 1-8 0 4 4 0 1 1 8 0Z",
    ExportAudio => "M8 14V5l8-2v7M8 14a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM16 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM17 14v7m-4-4 4 4 4-4",
    ExportVideo => "M11 17H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v7M8 8l4 2.5L8 13Zm9 6v7m-4-4 4 4 4-4",
    Settings => "M10 2.5h4l.6 2.8 1.5.9 2.7-.8 2 3.4-2 2v2.4l2 2-2 3.4-2.7-.8-1.5.9-.6 2.8h-4l-.6-2.8-1.5-.9-2.7.8-2-3.4 2-2v-2.4l-2-2 2-3.4 2.7.8 1.5-.9Z M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
    Close => "m6 6 12 12m0-12L6 18",
    Pin => "M9 4h6m-5 0v6l-3 4v2h10v-2l-3-4V4m-2 12v5",
    PictureInPicture => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M12 11h6v5h-6Z",
    PlayInOrder => "M4 6h14l-3-3m3 3-3 3 M4 12h16 M4 18h10",
    PlaySingle => "M4 12h12m0 0-4-4m4 4-4 4 M20 6v12",
    RepeatAll => "M17 2l4 4-4 4 M3 11v-1a4 4 0 0 1 4-4h14 M7 22l-4-4 4-4 M21 13v1a4 4 0 0 1-4 4H3",
    RepeatOne => "M17 2l4 4-4 4 M3 11v-1a4 4 0 0 1 4-4h14 M7 22l-4-4 4-4 M21 13v1a4 4 0 0 1-4 4H3 M11 10h1v4",
    Shuffle => "M16 3h5v5 M4 20L21 3 M21 16v5h-5 M15 15l6 6 M4 4l5 5",
}

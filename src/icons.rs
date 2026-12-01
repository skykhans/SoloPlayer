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
                svg().path(path).size(px(20.0)).flex_shrink_0().text_color(rgb(color))
            }
        }

        impl AssetSource for IconAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                let svg = match path {
                    $(concat!("icons/", stringify!($name), ".svg") => concat!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">"#,
                        r#"<path fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#,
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
    Album => "M5 4h12a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Zm-2 11 4-4 4 4 3-3 5 4m-9-8h.01M7 21h12a3 3 0 0 0 3-3V8",
    Link => "M10 8l3-3a4 4 0 0 1 6 6l-3 3 M8 10l-3 3a4 4 0 0 0 6 6l3-3 M8.5 15.5l7-7",
    Search => "M19 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 5 5",
    Play => "M7 4.5 19 12 7 19.5Z",
    PlayOnce => "M5 6l9 6-9 6ZM17 12h4v4h-4Z",
    Pause => "M8 5v14 M16 5v14",
    Replay => "M3 5v6h6 M3.5 11a8.5 8.5 0 1 1 2 7",
    Back => "m11 5-7 7 7 7m9-14-7 7 7 7",
    Forward => "m4 5 7 7-7 7m9-14 7 7-7 7",
    Volume => "M3 9v6h4l5 4V5L7 9Z M15 9a4 4 0 0 1 0 6m3-9a8 8 0 0 1 0 12",
    Muted => "M3 9v6h4l5 4V5L7 9Z M16 9l6 6m0-6-6 6",
    Fullscreen => "M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6",
    ExitFullscreen => "M3 9h6V3m6 0v6h6m0 6h-6v6m-6 0v-6H3",
    RotateLeft => "M3 3v6h6 M3 9a9 9 0 0 1 10-5 M10 12h10v8H10Z",
    RotateRight => "M21 3v6h-6 M21 9a9 9 0 0 0-10-5 M4 12h10v8H4Z",
    ResetRotation => "M3 4v5h5 M3 9a8 8 0 0 1 13-4 M5 12h14a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z",
    Subtitles => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M6 11h5m3 0h4M6 15h12",
    SubtitlesOff => "M8 5h12a1 1 0 0 1 1 1v10m-5 3H4a1 1 0 0 1-1-1V8m3 7h5M3 3l18 18",
    Translate => "M3 5h12M9 3v2m4 0c-1 5-4 8-9 10m2-7c1 3 3 5 6 6m1 6 4-9 4 9m-6.5-3h5",
    CaptionFile => "M5 3h9l5 5v13H5ZM14 3v5h5M8 13h8m-8 4h8",
    Waveform => "M3 10v4m4-7v10m5-14v18m5-14v10m4-7v4",
    Sidebar => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M14 5v14m3-9h1m-1 4h1",
    List => "M3 6h1m-1 6h1m-1 6h1M8 6h13M8 12h13M8 18h13",
    History => "M3 5v6h6 M3.5 11a8.5 8.5 0 1 1 2 7M12 7v5l3 2",
    Previous => "M5 5v14 M19 5 8 12l11 7Z",
    Next => "M19 5v14 M5 5l11 7-11 7Z",
    Plus => "M5 12h14M12 5v14",
    Minus => "M5 12h14",
    Up => "m5 15 7-7 7 7",
    Down => "m5 9 7 7 7-7",
    Left => "m15 5-7 7 7 7",
    Right => "m9 5 7 7-7 7",
    Trash => "M4 6h16m-11 0V3h6v3M6 9l1 11h10l1-11m-8 1v7m4-7v7",
    Repeat => "M4 11V6h16l-3-3m3 3-3 3M20 13v5H4l3-3m-3 3 3 3",
    RepeatOne => "M4 11V6h16l-3-3m3 3-3 3M20 13v5H4l3-3m-3 3 3 3m3-10 2-1v4",
    Shuffle => "M3 6h4l10 12h4l-3-3m3 3-3 3M3 18h4l3-3m4-6 3-3h4l-3-3m3 3-3 3",
    Stop => "M6 6h12v12H6Z",
    Audio => "M9 17V5l11-2v12M9 17c0 1.4-1.6 2.5-3.5 2.5S2 18.4 2 17s1.6-2.5 3.5-2.5S9 15.6 9 17Zm11-2c0 1.4-1.6 2.5-3.5 2.5S13 16.4 13 15s1.6-2.5 3.5-2.5S20 13.6 20 15Z",
    Chapters => "M6 3h13a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm2 5h7m-7 4h7m-7 4h5",
    Info => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 8h.01M12 11v5",
    Camera => "M3 8a1 1 0 0 1 1-1h4l2-3h4l2 3h4a1 1 0 0 1 1 1v11H3Z M16 13a4 4 0 1 1-8 0 4 4 0 1 1 8 0Z",
    ExportAudio => "M8 14V5l8-2v7M8 14a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM16 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM17 14v7m-4-4 4 4 4-4",
    ExportVideo => "M11 17H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v7M8 8l4 2.5L8 13Zm9 6v7m-4-4 4 4 4-4",
    Settings => "M4 6h16M4 12h16M4 18h16M8 4v4m8 2v4m-5 2v4",
    Clock => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 7v5l4 2",
    Close => "m6 6 12 12m0-12L6 18",
    PictureInPicture => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M12 11h6v5h-6Z",
    ActualSize => "M3 6a1 1 0 0 1 1-1h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z M9 10h6v4H9Z",
}

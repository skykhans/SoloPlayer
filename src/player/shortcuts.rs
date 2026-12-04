use gpui::{App, KeyBinding, Keystroke};

use super::*;

pub(super) const GROUPS: [&str; 4] = ["播放", "画面与声音", "文件", "其他"];

pub(super) struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub group: usize,
    pub default: &'static str,
    context: &'static str,
    bind: fn(&str, &str) -> KeyBinding,
}

macro_rules! shortcut {
    ($action:ident, $label:literal, $group:literal, $key:expr, $context:expr) => {
        Shortcut {
            id: stringify!($action),
            label: $label,
            group: $group,
            default: $key,
            context: $context,
            bind: |key, context| KeyBinding::new(key, $action, Some(context)),
        }
    };
}

const PLAYBACK: &str = "!HomeSearch && !Settings";
const GLOBAL: &str = "!Settings";

pub(super) const SHORTCUTS: &[Shortcut] = &[
    shortcut!(Toggle, "播放或暂停", 0, "space", PLAYBACK),
    shortcut!(Stop, "停止", 0, "ctrl-s", PLAYBACK),
    shortcut!(Back, "快退", 0, "left", PLAYBACK),
    shortcut!(Forward, "快进", 0, "right", PLAYBACK),
    shortcut!(BackThirty, "快退 30 秒", 0, "ctrl-left", PLAYBACK),
    shortcut!(ForwardThirty, "快进 30 秒", 0, "ctrl-right", PLAYBACK),
    shortcut!(StepBack, "后退一帧", 0, "a", PLAYBACK),
    shortcut!(StepForward, "前进一帧", 0, "d", PLAYBACK),
    shortcut!(Previous, "上一项", 0, "up", PLAYBACK),
    shortcut!(Next, "下一项", 0, "down", PLAYBACK),
    shortcut!(PreviousChapter, "上一章节", 0, "[", PLAYBACK),
    shortcut!(NextChapter, "下一章节", 0, "]", PLAYBACK),
    shortcut!(VolumeUp, "增加音量", 1, "ctrl-up", PLAYBACK),
    shortcut!(VolumeDown, "减小音量", 1, "ctrl-down", PLAYBACK),
    shortcut!(Mute, "静音", 1, "m", PLAYBACK),
    shortcut!(Fullscreen, "全屏", 1, "ctrl-enter", PLAYBACK),
    shortcut!(ToggleEnhance, "画质增强", 1, "f9", PLAYBACK),
    shortcut!(LeaveFullscreen, "退出全屏或关闭面板", 1, "escape", PLAYBACK),
    shortcut!(RotateLeft, "向左旋转", 1, "shift-r", PLAYBACK),
    shortcut!(RotateRight, "向右旋转", 1, "r", PLAYBACK),
    shortcut!(ActualSize, "原始尺寸", 1, "z", PLAYBACK),
    shortcut!(Open, "打开媒体", 2, platform_key("cmd-o", "ctrl-o"), GLOBAL),
    shortcut!(
        OpenLink,
        "打开链接",
        2,
        platform_key("cmd-shift-o", "ctrl-shift-o"),
        GLOBAL
    ),
    shortcut!(
        OpenSettings,
        "设置",
        3,
        platform_key("cmd-,", "f2"),
        GLOBAL
    ),
    shortcut!(ShowSubtitles, "字幕", 3, "s", PLAYBACK),
    shortcut!(Snapshot, "截图", 3, "f8", PLAYBACK),
    shortcut!(PictureInPicture, "画中画", 3, "i", PLAYBACK),
];

const fn platform_key(mac: &'static str, windows: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        windows
    }
}

impl Shortcut {
    pub fn key<'a>(&self, library: &'a Library) -> &'a str {
        if self.default == "escape" {
            return self.default;
        }
        library
            .shortcuts
            .get(self.id)
            .map(String::as_str)
            .filter(|key| {
                !key.is_empty()
                    && !key.chars().any(char::is_whitespace)
                    && Keystroke::parse(key).is_ok()
            })
            .unwrap_or(self.default)
    }

    pub fn matches(&self, stroke: &Keystroke, library: &Library) -> bool {
        self.binding(library)
            .match_keystrokes(std::slice::from_ref(stroke))
            == Some(false)
    }

    fn binding(&self, library: &Library) -> KeyBinding {
        let key = self.key(library);
        let context = if key == self.default {
            self.context
        } else {
            PLAYBACK
        };
        (self.bind)(key, context)
    }
}

pub(crate) fn bind(library: &Library, cx: &mut App) {
    cx.clear_key_bindings();
    cx.bind_keys(SHORTCUTS.iter().map(|shortcut| shortcut.binding(library)));
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-q", crate::Quit, None)]);
}

pub(super) fn hint(id: &str, library: &Library) -> Option<String> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.id == id)
        .map(|shortcut| label(shortcut.key(library)))
}

pub(super) fn label(key: &str) -> String {
    let Ok(stroke) = Keystroke::parse(key) else {
        return key.to_owned();
    };
    let modifiers = stroke.modifiers;
    let mut parts = Vec::new();
    for (active, name) in [
        (modifiers.control, "Ctrl"),
        (modifiers.alt, platform_key("Option", "Alt")),
        (modifiers.shift, "Shift"),
        (modifiers.platform, platform_key("Command", "Win")),
        (modifiers.function, "Fn"),
    ] {
        if active {
            parts.push(name.to_owned());
        }
    }
    parts.push(match stroke.key.as_str() {
        "space" => "空格".into(),
        "enter" => "Enter".into(),
        "escape" => "Esc".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        key => key.to_uppercase(),
    });
    parts.join(" + ")
}

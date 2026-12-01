use std::{ffi::CStr, path::Path};

use gpui::KeyDownEvent;

use super::*;
use crate::player::sidebar::panel_button;

impl Player {
    pub(super) fn step_chapter(&mut self, direction: i32, cx: &mut Context<Self>) {
        let position = self.playback.position;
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
        self.control(cx, |media| {
            media.set_number(property, media.number(property) + delta)
        });
    }

    pub(super) fn select_audio(&mut self, id: i64, cx: &mut Context<Self>) {
        let previous = self.selected_audio().map(|track| track.id);
        if self.control(cx, |media| media.select_audio(id))
            && let Some(media) = &self.media
        {
            self.audio_tracks = media.audio_tracks();
            self.metadata = media.metadata();
            if previous != self.selected_audio().map(|track| track.id) {
                self.smart_audio_changed();
            }
        }
    }

    pub(super) fn snapshot(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        let directory = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(std::env::temp_dir);
        let target = cx.prompt_for_new_path(&directory, Some("Solo Player.png"));
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Ok(Some(mut path))) = target.await else {
                return;
            };
            path.set_extension("png");
            let name = path.display().to_string();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dimensions = frame.size(0);
                    let mut rgba = frame.as_bytes(0).expect("player frame").to_vec();
                    for pixel in rgba.chunks_exact_mut(4) {
                        pixel.swap(0, 2);
                    }
                    image::save_buffer(
                        path,
                        &rgba,
                        u32::from(dimensions.width),
                        u32::from(dimensions.height),
                        image::ColorType::Rgba8,
                    )
                })
                .await;
            let _ = view.update_in(cx, |player, _, cx| {
                player.notice = Some(match result {
                    Ok(()) => format!("已保存截图 · {name}"),
                    Err(error) => format!("无法保存截图 · {error}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn jump_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(input) = self.jump_input.as_mut() else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" => self.confirm_jump(cx),
            "backspace" => {
                input.pop();
                self.notice = None;
                cx.notify();
            }
            _ => {
                if let Some(text) = &event.keystroke.key_char
                    && input.len() < 16
                    && text.chars().all(|character| {
                        character.is_ascii_digit() || matches!(character, ':' | '.')
                    })
                {
                    input.push_str(text);
                    self.notice = None;
                    cx.notify();
                }
            }
        }
    }

    fn confirm_jump(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.jump_input.as_deref() else {
            return;
        };
        match parse_time(input) {
            Some(seconds) if seconds <= self.playback.duration => {
                self.jump_input = None;
                self.notice = None;
                self.seek(seconds, cx);
            }
            _ => {
                self.notice = Some(format!(
                    "请输入 00:00 到 {} 之间的时间",
                    clock(self.playback.duration)
                ));
                cx.notify();
            }
        }
    }

    pub(super) fn jump_bar(&self, input: &str, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_5()
            .py_1()
            .text_sm()
            .child("跳转到时间")
            .child(
                div()
                    .min_w(px(130.0))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(ACCENT))
                    .when(input.is_empty(), |this| this.text_color(rgb(MUTED)))
                    .child(if input.is_empty() {
                        "时:分:秒".to_owned()
                    } else {
                        format!("{input}▏")
                    }),
            )
            .child(panel_button(
                "jump-confirm",
                Icon::Forward,
                "跳转 · Enter",
                true,
                cx,
                |player, _, cx| player.confirm_jump(cx),
            ))
            .child(panel_button(
                "jump-cancel",
                Icon::Close,
                "取消 · Esc",
                true,
                cx,
                |player, _, cx| {
                    player.jump_input = None;
                    player.notice = None;
                    cx.notify();
                },
            ))
    }
}

fn parse_time(input: &str) -> Option<f64> {
    let mut parts = input.rsplit(':');
    let seconds: f64 = parts.next()?.parse().ok()?;
    let (minutes, hours) = match parts.next() {
        None => (0, 0),
        Some(minutes) if seconds < 60.0 => {
            let minutes: u32 = minutes.parse().ok()?;
            match parts.next() {
                None => (minutes, 0),
                Some(hours) if minutes < 60 => (minutes, hours.parse::<u32>().ok()?),
                _ => return None,
            }
        }
        _ => return None,
    };
    (parts.next().is_none() && seconds.is_finite() && seconds >= 0.0)
        .then_some(f64::from(hours) * 3600.0 + f64::from(minutes) * 60.0 + seconds)
}

#[cfg(test)]
mod tests {
    use super::parse_time;

    #[test]
    fn parses_seconds_and_clock() {
        assert_eq!(parse_time("62.5"), Some(62.5));
        assert_eq!(parse_time("2:03"), Some(123.0));
        assert_eq!(parse_time("1:02:03.5"), Some(3723.5));
        for value in ["", "1:60", "1:60:00", "1:2:3:4", "NaN", "-1"] {
            assert_eq!(parse_time(value), None);
        }
    }
}

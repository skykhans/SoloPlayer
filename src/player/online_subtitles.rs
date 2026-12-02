use std::path::Path;

use super::*;
use crate::online_subtitles::{self, Match};

#[derive(Default)]
pub(super) struct Search {
    matches: Vec<Match>,
    task: Option<gpui::Task<()>>,
    status: Option<Result<String, String>>,
}

impl Search {
    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }
}

impl Player {
    fn search_subtitles(&mut self, cx: &mut Context<Self>) {
        let file_name = self.source.as_ref().map(Source::label).unwrap_or_default();
        let stem = Path::new(&file_name)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(&file_name)
            .to_owned();
        let title = self
            .metadata
            .title
            .clone()
            .filter(|title| !title.trim().is_empty() && title != &file_name)
            .unwrap_or_else(|| search_title(&stem));
        let language = self.library.subtitle_language.clone();
        let path = self.path.clone();
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles.matches.clear();
        self.online_subtitles.status = Some(Ok(format!("正在搜索字幕 · {title}")));
        self.online_subtitles.task = Some(cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move {
                    runtime()?.block_on(online_subtitles::search(
                        &title,
                        &language,
                        path.as_deref(),
                    ))
                })
                .await;
            let _ = view.update(cx, |player, cx| {
                player.online_subtitles.task = None;
                player.online_subtitles.status = None;
                match response {
                    Ok(results) if results.is_empty() => {
                        player.online_subtitles.status =
                            Some(Ok("没有找到符合条件的在线字幕".into()));
                    }
                    Ok(results) => player.online_subtitles.matches = results,
                    Err(error) => player.online_subtitles.status = Some(Err(error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn download_subtitle(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles.status = Some(Ok(format!("正在获取字幕 · {name}")));
        self.online_subtitles.task = Some(cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move { runtime()?.block_on(online_subtitles::download(id)) })
                .await;
            let _ = view.update(cx, |player, cx| {
                player.online_subtitles.task = None;
                player.online_subtitles.status = None;
                match response {
                    Ok(url) => player.add_subtitle(url.as_str(), &name, cx),
                    Err(error) => player.online_subtitles.status = Some(Err(error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn online_subtitle_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let enabled =
            !self.subtitle_loading() && !self.online_subtitles.busy() && !self.smart.busy();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                button("online-subtitles", enabled.into())
                    .border_1()
                    .border_color(rgb(BORDER))
                    .gap_2()
                    .child(Icon::Search.element(TEXT).size(px(16.0)))
                    .child("搜索当前媒体")
                    .when(enabled, |this| {
                        this.on_click(cx.listener(|player, _, _, cx| player.search_subtitles(cx)))
                    }),
            )
            .when_some(self.online_subtitles.status.as_ref(), |this, status| {
                let (message, color) = match status {
                    Ok(message) => (message, MUTED),
                    Err(message) => (message, 0xffbc9a),
                };
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(color))
                        .child(message.clone()),
                )
            })
            .when(!self.online_subtitles.matches.is_empty(), |this| {
                this.child(
                    div().children(self.online_subtitles.matches.iter().filter_map(|result| {
                        let (id, name) = result.file()?;
                        let label = if result.release.is_empty() {
                            name
                        } else {
                            &result.release
                        };
                        let name = name.to_owned();
                        Some(
                            button(("online-subtitle", id as usize), enabled.into())
                                .w_full()
                                .justify_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(format!("{} · {label}", result.language)),
                                )
                                .when(result.moviehash_match, |this| {
                                    this.child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(ACCENT))
                                            .child("文件匹配"),
                                    )
                                })
                                .when(enabled, |this| {
                                    this.on_click(cx.listener(move |player, _, _, cx| {
                                        player.download_subtitle(id, name.clone(), cx);
                                    }))
                                }),
                        )
                    })),
                )
            })
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())
}

fn search_title(stem: &str) -> String {
    let title = stem
        .split(['.', ' ', '_'])
        .take_while(|word| {
            !matches!(
                word.to_ascii_lowercase().as_str(),
                "2160p" | "1080p" | "720p" | "480p" | "bluray" | "webrip" | "web-dl" | "hdtv"
            )
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        stem.to_owned()
    } else {
        title
    }
}

use std::path::Path;

use super::*;
use crate::online_subtitles::{self, Match};

#[derive(Default)]
pub(super) struct Search {
    matches: Vec<Match>,
    task: Option<gpui::Task<()>>,
    status: Option<String>,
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
        self.online_subtitles.status = Some(format!("正在搜索字幕 · {title}"));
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
                        player.online_subtitles.status = Some("没有找到符合条件的在线字幕".into());
                    }
                    Ok(results) => {
                        let automatic = results
                            .iter()
                            .find(|result| result.moviehash_match)
                            .or_else(|| {
                                let mut exact = results
                                    .iter()
                                    .filter(|result| result.release.eq_ignore_ascii_case(&stem));
                                let first = exact.next()?;
                                exact.next().is_none().then_some(first)
                            })
                            .and_then(Match::file)
                            .map(|(id, name)| (id, name.to_owned()));
                        player.online_subtitles.matches = results;
                        if let Some((id, name)) = automatic {
                            player.download_subtitle(id, name, cx);
                        }
                    }
                    Err(error) => player.subtitle_failed(error, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn download_subtitle(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles.status = Some(format!("正在获取字幕 · {name}"));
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
                    Err(error) => player.subtitle_failed(error, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn search_subtitle_button(
        &self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        icon_button(
            "online-subtitles",
            Icon::Search,
            "搜索并匹配在线字幕",
            enabled,
        )
        .when(enabled, |this| {
            this.on_click(cx.listener(|player, _, _, cx| player.search_subtitles(cx)))
        })
    }

    pub(super) fn online_subtitle_results(
        &self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .when_some(self.online_subtitles.status.as_ref(), |this, status| {
                this.child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(status.clone()),
                )
            })
            .when(!self.online_subtitles.matches.is_empty(), |this| {
                this.child(
                    div()
                        .id("online-subtitle-results")
                        .max_h(px(90.0))
                        .overflow_y_scroll()
                        .children(self.online_subtitles.matches.iter().filter_map(|result| {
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
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .child(format!("{} · {label}", result.language)),
                                    )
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

use std::future::Future;

use tokio::sync::oneshot;

use super::*;
use crate::online_subtitles::{self, SubtitleItem};

#[derive(Default)]
pub(super) struct Search {
    matches: Vec<SubtitleItem>,
    task: Option<(oneshot::Sender<()>, gpui::Task<()>)>,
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
        let title = self
            .metadata
            .title
            .clone()
            .filter(|title| !title.trim().is_empty() && title != &file_name)
            .unwrap_or_else(|| search_title(&file_name));
        let language = self.library.subtitle_language.clone();
        let path = self.path.clone();
        #[cfg(target_os = "windows")]
        let proxy = desktop::system_http_proxy();
        #[cfg(not(target_os = "windows"))]
        let proxy: Option<String> = None;
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles.matches.clear();
        self.online_subtitles.status = Some(Ok(format!("正在免费字幕库中搜索 · {title}")));
        let (active, cancelled) = oneshot::channel();
        let task = cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move {
                    run_request(
                        cancelled,
                        online_subtitles::search(
                            &title,
                            &file_name,
                            &language,
                            path.as_deref(),
                            proxy.as_deref(),
                        ),
                    )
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
        });
        self.online_subtitles.task = Some((active, task));
        cx.notify();
    }

    fn download_subtitle(&mut self, item: SubtitleItem, cx: &mut Context<Self>) {
        let name = item.name.clone();
        #[cfg(target_os = "windows")]
        let proxy = desktop::system_http_proxy();
        #[cfg(not(target_os = "windows"))]
        let proxy: Option<String> = None;
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles.status = Some(Ok(format!("正在下载字幕 · {name}")));
        let (active, cancelled) = oneshot::channel();
        let task = cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move {
                    run_request(cancelled, online_subtitles::download(&item, proxy.as_deref()))
                })
                .await;
            let _ = view.update(cx, |player, cx| {
                player.online_subtitles.task = None;
                player.online_subtitles.status = None;
                match response {
                    Ok(path) => match path.to_str() {
                        Some(location) => player.add_subtitle(location, &name, cx),
                        None => {
                            player.online_subtitles.status =
                                Some(Err("下载的字幕路径无法转换为 UTF-8".into()));
                        }
                    },
                    Err(error) => player.online_subtitles.status = Some(Err(error)),
                }
                cx.notify();
            });
        });
        self.online_subtitles.task = Some((active, task));
        cx.notify();
    }

    pub(super) fn online_subtitle_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let enabled = self.can_edit_subtitles();
        let state: ButtonState = enabled.into();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                styled_button("online-subtitles", state)
                    .gap_2()
                    .child(Icon::Search.element(state.color()).size(px(16.0)))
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
                    div().flex().flex_col().gap_1().children(
                        self.online_subtitles
                            .matches
                            .iter()
                            .enumerate()
                            .map(|(index, item)| {
                                let item_clone = item.clone();
                                let meta = format!(
                                    "{} · {} · {}",
                                    item.source,
                                    item.language,
                                    item.format.to_ascii_uppercase()
                                );
                                button(("online-subtitle", index), enabled.into())
                                    .w_full()
                                    .h_auto()
                                    .py_1p5()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_1()
                                            .min_w_0()
                                            .flex_col()
                                            .child(div().truncate().child(item.name.clone()))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(MUTED))
                                                    .child(meta),
                                            ),
                                    )
                                    .when(item.exact_match, |this| {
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
                                            player.download_subtitle(item_clone.clone(), cx);
                                        }))
                                    })
                            }),
                    ),
                )
            })
    }
}

fn run_request<T>(
    cancelled: oneshot::Receiver<()>,
    request: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?
        .block_on(async {
            tokio::select! {
                biased;
                _ = cancelled => Err("已取消在线字幕请求".into()),
                result = request => result,
            }
        })
}

fn search_title(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map_or(file_name, |(stem, _)| stem);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_owner_cancels_an_in_flight_subtitle_request() {
        let (active, cancelled) = oneshot::channel();
        let result = run_request(cancelled, async {
            drop(active);
            tokio::task::yield_now().await;
            Ok(())
        });
        assert_eq!(result, Err("已取消在线字幕请求".into()));
    }

    #[test]
    fn search_title_uses_the_entire_decoded_remote_filename() {
        let source = Source::from_link(
            "https://example.com/videos/%E7%94%B5%E5%BD%B1%20a%2Fb%5Cc.1080p.mp4",
        )
        .unwrap();
        assert_eq!(search_title(&source.label()), "电影 a/b\\c");
    }
}

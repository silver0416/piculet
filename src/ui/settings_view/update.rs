//! 「一般」頁的「版本與更新」與「關於」。

use super::*;
use crate::state::{UpdateStatus, VERSION};

const SOURCE_URL: &str = "https://github.com/silver0416/piculet";
const LICENSE_URL: &str = "https://github.com/silver0416/piculet/blob/main/LICENSE";
const THIRD_PARTY_URL: &str =
    "https://github.com/silver0416/piculet/releases/latest/download/THIRD-PARTY-LICENSES.html";

/// 新版那一列右邊的動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offer {
    /// 「更新內容」與「下載更新」；`asset` 為 false 時沒有可在程式內下載的檔案，改成「前往下載」。
    Available { asset: bool },
    Downloading,
    Ready,
    Installing,
    Failed,
}

fn offer(status: &UpdateStatus, asset: bool) -> Offer {
    match status {
        UpdateStatus::Downloading { .. } => Offer::Downloading,
        UpdateStatus::Ready => Offer::Ready,
        UpdateStatus::Installing => Offer::Installing,
        UpdateStatus::Failed(_) => Offer::Failed,
        UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::UpToDate | UpdateStatus::Available => {
            Offer::Available { asset }
        }
    }
}

fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { (done as f64 / total as f64).clamp(0.0, 1.0) as f32 }
}

impl SettingsView {
    pub(super) fn render_update(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let auto_check = state.settings.auto_update_check;
        let update = &state.update;
        let status = update.status.clone();
        let just_updated = update.just_updated;
        let found = update.info.as_ref().map(|i| (i.version.clone(), i.asset.is_some()));

        // 版本：目前的狀態、版本號、「檢查更新」。
        let note = match status {
            UpdateStatus::UpToDate => {
                Some(tr!(zh_tw: "已是最新版本", zh_cn: "已是最新版本", ja: "最新バージョンです", en: "Up to date"))
            }
            UpdateStatus::Idle if just_updated => {
                Some(tr!(zh_tw: "已更新", zh_cn: "已更新", ja: "更新済み", en: "Updated"))
            }
            _ => None,
        };
        let shown = since_change("update-note", note, anim::ENTER, window, cx);
        let checking = status == UpdateStatus::Checking;
        let locked = matches!(status, UpdateStatus::Downloading { .. } | UpdateStatus::Ready | UpdateStatus::Installing);
        let version = div()
            .flex()
            .items_center()
            .gap(px(SPACE_3))
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .opacity(anim::ease_out(shown))
                        .text_size(px(FS_SM))
                        .text_color(TEXT)
                        .child(icon(Icon::CircleCheck, ICON_SIZE, PRIMARY))
                        .child(note),
                )
            })
            .child(mono(div()).text_size(px(FS_SM)).text_color(TEXT_DIM).child(format!("v{VERSION}")))
            .child(
                Btn::new("check-update")
                    .icon(Icon::RefreshCw)
                    .busy(checking)
                    .disabled(checking || locked)
                    .label(tr!(zh_tw: "檢查更新", zh_cn: "检查更新", ja: "更新を確認", en: "Check for updates"))
                    .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.check_update(cx)))),
            );

        // 新版：動作跟著狀態換，下載時多一條進度。
        let row_value = found.map(|(version, asset)| (version, offer(&status, asset), status.clone()));
        let new_version = reveal_some("update-offer", row_value, window, cx, |(version, offer, status), window, cx| {
            let shown = since_change("update-actions", offer, anim::ENTER, window, cx);
            let label = tr!(
                zh_tw: format!("可更新至 v{version}"),
                zh_cn: format!("可更新至 v{version}"),
                ja: format!("v{version} に更新可能"),
                en: format!("v{version} available"),
            );
            let actions = self.update_actions(offer, &status).opacity(anim::ease_out(shown));
            let progress = match status {
                UpdateStatus::Downloading { done, total } => Some(fraction(done, total)),
                _ => None,
            };
            let progress = reveal_some("update-progress", progress, window, cx, |fraction, window, cx| {
                let fraction = glide("update-fraction", fraction, anim::EXPAND, window, cx);
                div().pb(px(14.)).child(progress_bar(fraction)).into_any_element()
            });
            div().child(row(label, actions)).children(progress).into_any_element()
        });
        let error = match status {
            UpdateStatus::Failed(message) => Some(message),
            _ => None,
        };
        let error = reveal_error("update-error", error, window, cx);

        let st = self.state.clone();
        let auto_check = Switch::new("auto-update-check", auto_check).on_toggle(move |on, _, cx| {
            let on = *on;
            st.update(cx, |s, cx| s.update_settings(cx, |c| c.auto_update_check = on));
        });
        group(
            group_title(tr!(
                zh_tw: "版本與更新",
                zh_cn: "版本与更新",
                ja: "バージョンと更新",
                en: "Version and updates",
            )),
            false,
        )
        .child(row(tr!(zh_tw: "版本", zh_cn: "版本", ja: "バージョン", en: "Version"), version))
        .children(new_version)
        .children(error)
        .child(row(
            tr!(
                zh_tw: "自動檢查更新",
                zh_cn: "自动检查更新",
                ja: "更新を自動的に確認",
                en: "Check for updates automatically",
            ),
            auto_check,
        ))
    }

    fn update_actions(&self, offer: Offer, status: &UpdateStatus) -> Div {
        let state = &self.state;
        let act = |f: fn(&mut AppState, &mut Context<AppState>)| {
            let state = state.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, f)
        };
        let release_page = |s: &mut AppState, cx: &mut Context<AppState>| s.open_release_page(cx);
        let to_download_page = || {
            Btn::new("update-page")
                .primary()
                .icon(Icon::ExternalLink)
                .label(tr!(zh_tw: "前往下載", zh_cn: "前往下载", ja: "ダウンロードページ", en: "Go to download"))
                .on_click(act(release_page))
        };
        let restart = || {
            Btn::new("update-install").primary().icon(Icon::RefreshCw).label(tr!(
                zh_tw: "重新啟動並更新",
                zh_cn: "重启并更新",
                ja: "再起動して更新",
                en: "Restart and update",
            ))
        };
        let checking = *status == UpdateStatus::Checking;
        let actions = div().flex().items_center().gap(px(SPACE_2));
        match offer {
            Offer::Available { asset } => actions
                .child(
                    Btn::new("update-notes")
                        .label(tr!(zh_tw: "更新內容", zh_cn: "更新内容", ja: "更新内容", en: "Release notes"))
                        .on_click(act(release_page)),
                )
                .child(if asset {
                    Btn::new("update-download")
                        .primary()
                        .icon(Icon::Download)
                        .disabled(checking)
                        .label(tr!(
                            zh_tw: "下載更新",
                            zh_cn: "下载更新",
                            ja: "更新をダウンロード",
                            en: "Download update",
                        ))
                        .on_click(act(|s, cx| s.download_update(cx)))
                } else {
                    to_download_page()
                }),
            Offer::Downloading => {
                let percent = match status {
                    UpdateStatus::Downloading { done, total } => (fraction(*done, *total) * 100.0).floor() as u32,
                    _ => 0,
                };
                actions
                    .child(
                        mono(div())
                            .mr(px(SPACE_1))
                            .text_size(px(FS_SM))
                            .text_color(TEXT_DIM)
                            .child(format!("{percent}%")),
                    )
                    .child(
                        Btn::new("update-cancel")
                            .icon(Icon::X)
                            .label(words::cancel())
                            .on_click(act(|s, cx| s.cancel_update_download(cx))),
                    )
            }
            Offer::Ready => actions.child(restart().on_click(act(|s, cx| s.install_update(cx)))),
            Offer::Installing => actions.child(restart().busy(true).disabled(true)),
            Offer::Failed => actions
                .child(Btn::new("update-retry").icon(Icon::RefreshCw).label(words::retry()).on_click(act(|s, cx| {
                    // 沒有可在程式內下載的檔案時，重新檢查一次。
                    if s.update.info.as_ref().is_some_and(|i| i.asset.is_some()) {
                        s.download_update(cx);
                    } else {
                        s.check_update(cx);
                    }
                })))
                .child(to_download_page()),
        }
    }

    pub(super) fn render_about(&self) -> Div {
        let link = |id: &'static str, label: &'static str, value: &'static str, url: &'static str| {
            let open = Btn::new(id)
                .round()
                .icon(Icon::ExternalLink)
                .tooltip(label)
                .on_click(move |_, _, cx| cx.open_url(url));
            let value = div().text_size(px(FS_SM)).text_color(TEXT_DIM).child(value);
            row(label, div().flex().items_center().gap(px(SPACE_3)).child(value).child(open))
        };
        group(group_title(tr!(zh_tw: "關於", zh_cn: "关于", ja: "アプリ情報", en: "About")), false)
            .child(link(
                "open-source",
                tr!(zh_tw: "原始碼", zh_cn: "源代码", ja: "ソースコード", en: "Source code"),
                "GitHub",
                SOURCE_URL,
            ))
            .child(link(
                "open-license",
                tr!(zh_tw: "授權條款", zh_cn: "许可证", ja: "ライセンス", en: "License"),
                "Apache-2.0",
                LICENSE_URL,
            ))
            .child(link(
                "open-third-party",
                tr!(
                    zh_tw: "第三方授權",
                    zh_cn: "第三方许可",
                    ja: "サードパーティライセンス",
                    en: "Third-party licenses",
                ),
                "",
                THIRD_PARTY_URL,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Offer, fraction, offer};
    use crate::state::UpdateStatus;

    #[test]
    fn offers_follow_the_update_status() {
        assert_eq!(offer(&UpdateStatus::Available, true), Offer::Available { asset: true });
        assert_eq!(offer(&UpdateStatus::Available, false), Offer::Available { asset: false });
        assert_eq!(offer(&UpdateStatus::Downloading { done: 1, total: 2 }, true), Offer::Downloading);
        assert_eq!(offer(&UpdateStatus::Failed("x".into()), true), Offer::Failed);
        // 已知有新版時重新檢查，那一列留著。
        assert_eq!(offer(&UpdateStatus::Checking, true), Offer::Available { asset: true });
    }

    #[test]
    fn download_fraction_is_safe() {
        assert_eq!(fraction(0, 0), 0.0);
        assert_eq!(fraction(1, 4), 0.25);
        assert_eq!(fraction(9, 4), 1.0);
    }
}

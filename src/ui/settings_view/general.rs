//! 「一般」頁：介面語言、開機時自動啟動、版本與更新、關於。

use super::*;
use st_config::UiLanguage;

/// 介面語言選單裡每一項的名稱：一律用該語言自己的寫法（不跟著目前語言翻），
/// 只有「系統預設」這幾個字跟著目前語言，括號裡是系統語言自己的名稱。
fn language_label(choice: UiLanguage, system: Lang) -> String {
    match choice.lang() {
        Some(lang) => lang.native_name().to_string(),
        None => {
            let name = system.native_name();
            tr!(
                zh_tw: format!("系統預設（{name}）"),
                zh_cn: format!("系统默认（{name}）"),
                ja: format!("システムの既定（{name}）"),
                en: format!("System default ({name})"),
            )
        }
    }
}

impl SettingsView {
    pub(super) fn render_general(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let settings = &self.state.read(cx).settings;
        let (current, autostart) = (settings.language, settings.launch_at_startup);
        let system = st_i18n::system_lang();
        let language = self.dropdown(
            MenuId::Language,
            Select::new("ui-language", language_label(current, system)),
            |this, _, cx| this.open_menu(MenuId::Language, cx),
            |window, cx| {
                let items = UiLanguage::ALL
                    .into_iter()
                    .map(|choice| MenuItem {
                        label: language_label(choice, system).into(),
                        selected: choice == current,
                        mark: None,
                        // 選了立刻存進設定，主程式馬上套用。
                        on_pick: Some(Box::new(cx.listener(move |this, _, window, cx| {
                            this.close_menu(window, cx);
                            this.set(cx, |st| st.language = choice);
                        }))),
                    })
                    .collect();
                self.menu_list(items, window, cx)
            },
            window,
            cx,
        );
        let startup = Switch::new("autostart", autostart).on_toggle(cx.listener(|this, on: &bool, _, cx| {
            let on = *on;
            this.autostart_msg = this.state.update(cx, |s, cx| s.set_launch_at_startup(on, cx)).err();
            cx.notify();
        }));
        let error = reveal_error("autostart-error", self.autostart_msg.clone(), window, cx);
        PageView::new(
            div()
                .flex()
                .flex_col()
                .child(row(
                    tr!(zh_tw: "介面語言", zh_cn: "界面语言", ja: "表示言語", en: "Interface language"),
                    language,
                ))
                .child(row(
                    tr!(
                        zh_tw: "開機時自動啟動",
                        zh_cn: "开机时自动启动",
                        ja: "Windows の起動時に自動起動",
                        en: "Launch at startup",
                    ),
                    startup,
                ))
                .children(error)
                .child(self.render_update(window, cx))
                .child(self.render_about()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::language_label;
    use st_config::UiLanguage;
    use st_i18n::Lang;

    #[test]
    fn languages_use_their_own_names() {
        // 四種語言一律用自己的名稱；只有「系統預設」跟著目前語言，括號裡是系統語言的名稱。
        for ui in [Lang::ZhTw, Lang::En, Lang::Ja] {
            st_i18n::scoped(ui, || {
                assert_eq!(language_label(UiLanguage::ZhCn, Lang::Ja), "简体中文");
                assert_eq!(language_label(UiLanguage::En, Lang::Ja), "English");
            });
        }
        assert_eq!(language_label(UiLanguage::System, Lang::Ja), "系統預設（日本語）");
        let en = st_i18n::scoped(Lang::En, || language_label(UiLanguage::System, Lang::ZhTw));
        assert_eq!(en, "System default (繁體中文)");
    }
}

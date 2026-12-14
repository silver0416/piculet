//! 「顯示」頁：回應顯示在哪裡、回應視窗的外觀。字幕的外觀在「字幕」頁。

use super::*;
use st_config::MIN_BACKGROUND_OPACITY;

const MODES: [DisplayMode; 3] = [DisplayMode::Window, DisplayMode::Subtitle, DisplayMode::Overlay];
/// 三個選項英文最長的「Over the original」也放得下的寬。
const MODES_W: f32 = 372.0;

impl SettingsView {
    pub(super) fn render_display(&self, cx: &mut Context<Self>) -> PageView {
        let settings = &self.state.read(cx).settings;
        let selected = MODES.iter().position(|m| *m == settings.display_mode).unwrap_or(0);
        let opacity = settings.response_window.background_opacity;
        let state = self.state.clone();
        let mode = Seg::new("display-mode", MODES.map(display_mode_label)).selected(selected).width(MODES_W).on_change(
            move |ix, _, cx| state.update(cx, |s, cx| s.update_settings(cx, |st| st.display_mode = MODES[ix])),
        );
        let opacity = opacity_stepper("response-opacity", &self.state, opacity, MIN_BACKGROUND_OPACITY, |st| {
            &mut st.response_window.background_opacity
        });
        PageView::new(div().flex().flex_col().child(row(display_mode_title(), mode)).child(
            group(group_title(display_mode_label(DisplayMode::Window)), false)
                .child(row(background_opacity_label(), opacity)),
        ))
    }
}

//! 「快捷鍵」頁：螢幕擷取（含擷取範圍）、範圍擷取、快捷設定、自訂快捷鍵（在 `shortcuts.rs`），以及錄製快捷鍵。

use super::*;
use st_config::CaptureRect;
use st_platform::Hotkey;

/// 錄製中的脈動多久重畫一次。
const PULSE_FRAME: Duration = Duration::from_millis(33);

/// 設定的是哪一個快捷鍵。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum HotkeyTarget {
    /// 螢幕擷取。
    Main,
    /// 範圍擷取。
    Region,
    /// 開關「快捷設定」小視窗。
    Quick,
    /// 自訂快捷鍵的 id。
    Shortcut(String),
}

/// 錄製鈕的最小寬度：值長短不一，右邊仍然對齊成一欄。
const RECORDER_MIN_W: f32 = 168.0;

/// 擷取範圍是「固定範圍」時多出來的兩列（螢幕擷取與自訂快捷鍵共用）。
pub(super) struct FixedRegionRows {
    /// 元素 id 的前綴。
    pub id: &'static str,
    pub region: Option<CaptureRect>,
    /// 下次執行時先重新選取。
    pub repick: bool,
    /// 正在選取的就是這一個。
    pub picking: bool,
    /// 有框選進行中（不一定是這一個）：按鈕不能按。
    pub selecting: bool,
}

impl FixedRegionRows {
    /// 第一列是目前的範圍與選取的按鈕，第二列是「下次執行時重新選取」。
    /// 還沒有範圍時下次一定要先選取，開關固定顯示成開、不能切。
    pub(super) fn render(
        self,
        on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_repick: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Div {
        let unset = self.region.is_none();
        let value = mono(div())
            .text_size(px(FS_SM))
            .text_color(TEXT_DIM)
            .whitespace_nowrap()
            .child(region_text(self.region.as_ref()));
        let pick = Btn::new((self.id, 0usize))
            .icon(Icon::Scan)
            .label(if self.picking {
                tr!(zh_tw: "選取中…", zh_cn: "选择中…", ja: "選択中…", en: "Selecting…")
            } else if unset {
                tr!(zh_tw: "選取", zh_cn: "选择", ja: "選択", en: "Select")
            } else {
                tr!(zh_tw: "重新選取", zh_cn: "重新选择", ja: "再選択", en: "Reselect")
            })
            .disabled(self.selecting)
            .on_click(on_pick);
        let repick =
            Switch::new(format!("{}-repick", self.id), unset || self.repick).disabled(unset).on_toggle(on_repick);
        div()
            .child(row(
                fixed_area_label(),
                div().flex().items_center().gap(px(SPACE_3)).child(value).child(pick),
            ))
            .child(row(
                tr!(
                    zh_tw: "下次執行時重新選取",
                    zh_cn: "下次执行时重新选择",
                    ja: "次回実行時に再選択",
                    en: "Reselect on next use",
                ),
                repick,
            ))
    }
}

impl SettingsView {
    /// 正在錄製這一個。
    pub(super) fn is_recording(&self, target: &HotkeyTarget, cx: &App) -> bool {
        self.state.read(cx).recording_hotkey && self.recording.0 == *target
    }

    /// 設定快捷鍵（空字串＝清除），失敗的原因記在 `hotkey_msgs`。
    fn set_hotkey(&mut self, target: &HotkeyTarget, text: &str, cx: &mut Context<Self>) {
        let result = self.state.update(cx, |s, cx| match target {
            HotkeyTarget::Main => s.set_hotkey(text, cx),
            HotkeyTarget::Region => s.set_region_hotkey(text, cx),
            HotkeyTarget::Quick => s.set_quick_hotkey(text, cx),
            HotkeyTarget::Shortcut(id) => s.set_shortcut_hotkey(id, text, cx),
        });
        match result {
            Ok(()) => self.hotkey_msgs.remove(target),
            Err(e) => self.hotkey_msgs.insert(target.clone(), e),
        };
    }

    /// 錄製中按下按鍵。
    fn on_hotkey_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).recording_hotkey {
            return;
        }
        cx.stop_propagation();
        let ks = &ev.keystroke;
        let m = ks.modifiers;
        let key = ks.key.as_str();
        if matches!(key, "control" | "shift" | "alt" | "platform" | "function" | "cmd" | "win" | "super") {
            return;
        }
        if key == "escape" && !m.modified() {
            self.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
            window.focus(&self.focus);
            return;
        }
        let target = self.recording.0.clone();
        match Hotkey::from_gpui(m.control, m.alt, m.shift, m.platform, key) {
            Some(hotkey) => {
                self.set_hotkey(&target, &hotkey.to_string(), cx);
                window.focus(&self.focus);
            }
            None => {
                let message = tr!(
                    zh_tw: "不支援此按鍵組合，請加上 Ctrl、Alt、Shift 或 Win",
                    zh_cn: "不支持此按键组合，请加上 Ctrl、Alt、Shift 或 Win",
                    ja: "このキーの組み合わせは使用できません。Ctrl、Alt、Shift、Win のいずれかを追加してください",
                    en: "This key combination isn't supported. Add Ctrl, Alt, Shift, or Win.",
                );
                self.hotkey_msgs.insert(target, message.into());
            }
        }
        cx.notify();
    }

    pub(super) fn start_recording(&mut self, target: HotkeyTarget, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_recording(&target, cx) {
            return;
        }
        self.hotkey_msgs.remove(&target);
        self.recording = (target, Instant::now());
        window.focus(&self.record_focus);
        if !self.state.read(cx).recording_hotkey {
            self.state.update(cx, |s, cx| s.begin_hotkey_recording(cx));
        }
        // 脈動很慢，每秒重畫約 30 次就夠順，不必跟著螢幕更新率重畫整頁。
        self.record_pulse = (!reduced_motion()).then(|| {
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(PULSE_FRAME).await;
                    let recording = this.update(cx, |this, cx| {
                        cx.notify();
                        this.state.read(cx).recording_hotkey
                    });
                    if !recording.unwrap_or(false) {
                        break;
                    }
                }
            })
        });
        cx.notify();
    }

    /// 錄製鈕：目前的快捷鍵；點一下開始錄製，錄製中外框緩慢脈動，錄到之後新的按鍵淡入。
    pub(super) fn hotkey_recorder(
        &self,
        target: HotkeyTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let recording = self.is_recording(&target, cx);
        let settings = &self.state.read(cx).settings;
        let (id, current): (ElementId, String) = match &target {
            HotkeyTarget::Main => ("recorder-main".into(), settings.hotkey.clone()),
            HotkeyTarget::Region => ("recorder-region".into(), settings.region_hotkey.clone()),
            HotkeyTarget::Quick => ("recorder-quick".into(), settings.quick_settings_hotkey.clone()),
            HotkeyTarget::Shortcut(id) => (
                ElementId::Name(format!("recorder-{id}").into()),
                settings.shortcut(id).map(|s| s.hotkey.clone()).unwrap_or_default(),
            ),
        };
        let current = current.trim().to_string();
        let (touch, on, entered) = window.with_id(id.clone(), |window| {
            (
                touch("touch", window, cx),
                fade("recording", recording, window, cx),
                since_change("value", (recording, current.clone()), anim::POP_FADE, window, cx),
            )
        });
        let pulse = if recording && !reduced_motion() {
            let period = anim::RECORD_PULSE.as_secs_f32();
            1.0 - anim::wave(self.recording.1.elapsed().as_secs_f32() / period)
        } else {
            1.0
        };
        let border = Rgba { a: on, ..anim::lerp_color(BORDER_STRONG, PRIMARY, pulse) };
        let bg = anim::lerp_color(anim::lerp_color(CONTROL_HOVER, BORDER_STRONG, touch.hover), CONTROL, on);
        let el = div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(SPACE_2))
            .min_w(px(RECORDER_MIN_W))
            .h(px(BTN_H))
            .px(px(14.))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_size(px(FS_SM))
            .text_color(TEXT_STRONG);
        let start = cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.start_recording(target.clone(), window, cx)
        });
        let el = if recording {
            touch
                .hover_only()
                .wrap(el.cursor_pointer())
                .track_focus(&self.record_focus)
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_hotkey_key(ev, window, cx)))
        } else {
            touch.button(el.active(|s| s.bg(CONTROL)), start)
        };
        let value = if recording {
            div().child(tr!(
                zh_tw: "請輸入快捷鍵…",
                zh_cn: "请输入快捷键…",
                ja: "キーを入力…",
                en: "Press shortcut…",
            ))
        } else if current.is_empty() {
            div().text_color(TEXT_DIM).child(words::not_set())
        } else {
            mono(div()).child(current)
        };
        el.child(icon(Icon::Keyboard, ICON_SIZE, if recording { PRIMARY } else { TEXT_DIM }))
            .child(value.whitespace_nowrap().opacity(anim::ease_out(entered)))
            .into_any_element()
    }

    /// 清除快捷鍵。
    pub(super) fn clear_hotkey_button(
        &self,
        id: &'static str,
        label: &'static str,
        target: HotkeyTarget,
        unset: bool,
        cx: &mut Context<Self>,
    ) -> Btn {
        Btn::new(id).label(label).disabled(unset).on_click(cx.listener(move |this, _, window, cx| {
            this.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
            this.set_hotkey(&target, "", cx);
            window.focus(&this.focus);
            cx.notify();
        }))
    }

    /// 這個快捷鍵的錯誤：剛才設定失敗的原因，或目前沒有註冊成功的原因。
    pub(super) fn hotkey_error(&self, target: &HotkeyTarget, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        self.hotkey_msgs.get(target).cloned().or_else(|| match target {
            HotkeyTarget::Main => state.hotkey_error.clone(),
            HotkeyTarget::Region => state.region_hotkey_error.clone(),
            HotkeyTarget::Quick => state.quick_hotkey_error.clone(),
            HotkeyTarget::Shortcut(id) => state.shortcut_errors.get(id).cloned(),
        })
    }

    pub(super) fn render_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let state = self.state.read(cx);
        let capture = state.settings.capture.clone();
        let region_unset = state.settings.region_hotkey.trim().is_empty();
        let quick_unset = state.settings.quick_settings_hotkey.trim().is_empty();
        let selecting = state.selecting_region;
        let fixed = capture.fixed_region_enabled;

        // 背景服務沒有啟動：整頁的快捷鍵都不能用，放在最上面。
        let alert = reveal_some("system-error", state.system_error.clone(), window, cx, |error, _, _| {
            let title = tr!(
                zh_tw: "背景服務未啟動",
                zh_cn: "后台服务未启动",
                ja: "バックグラウンドサービスが起動していません",
                en: "Background service isn't running",
            );
            div().pb(px(SPACE_4)).child(alert_error(title, error)).into_any_element()
        });

        let main_error = self.hotkey_error(&HotkeyTarget::Main, cx);
        let region_error = self.hotkey_error(&HotkeyTarget::Region, cx);
        let st = self.state.clone();
        let area = Seg::new("capture-area", [screen_area_label(), fixed_area_label()])
            .selected(usize::from(fixed))
            .width(CONTROL_W)
            .on_change(move |ix, _, cx| {
                st.update(cx, |s, cx| s.update_settings(cx, |c| c.capture.fixed_region_enabled = ix == 1));
            });
        let fixed_rows = Reveal::new("main-fixed-region", fixed).show(window, cx, |_, _| {
            let (pick, repick) = (self.state.clone(), self.state.clone());
            FixedRegionRows {
                id: "main-region",
                region: capture.fixed_region,
                repick: capture.fixed_region_repick,
                picking: selecting && self.shortcuts.picking.is_none(),
                selecting,
            }
            .render(
                move |_, _, cx| pick.update(cx, |s, cx| s.pick_fixed_region(cx)),
                move |on, _, cx| {
                    let on = *on;
                    repick.update(cx, |s, cx| s.update_settings(cx, |c| c.capture.fixed_region_repick = on));
                },
            )
            .into_any_element()
        });
        let screen = group(
            group_title(tr!(zh_tw: "螢幕擷取", zh_cn: "屏幕截取", ja: "画面キャプチャ", en: "Screen capture")),
            true,
        )
        .child(row(hotkey_title(), self.hotkey_recorder(HotkeyTarget::Main, window, cx)))
        .children(reveal_error("main-hotkey-error", main_error, window, cx))
        .child(row(capture_area_title(), area))
        .children(fixed_rows);

        let clear = self.clear_hotkey_button(
            "clear-region-hotkey",
            tr!(zh_tw: "清除", zh_cn: "清除", ja: "クリア", en: "Clear"),
            HotkeyTarget::Region,
            region_unset,
            cx,
        );
        let recorder = self.hotkey_recorder(HotkeyTarget::Region, window, cx);
        let region = group(
            group_title(tr!(zh_tw: "範圍擷取", zh_cn: "区域截取", ja: "範囲キャプチャ", en: "Region capture")),
            false,
        )
        .child(row(
            hotkey_title(),
            div().flex().items_center().gap(px(SPACE_2)).child(clear).child(recorder),
        ))
        .children(reveal_error("region-hotkey-error", region_error, window, cx));

        let quick_error = self.hotkey_error(&HotkeyTarget::Quick, cx);
        let clear = self.clear_hotkey_button(
            "clear-quick-hotkey",
            tr!(zh_tw: "清除", zh_cn: "清除", ja: "クリア", en: "Clear"),
            HotkeyTarget::Quick,
            quick_unset,
            cx,
        );
        let recorder = self.hotkey_recorder(HotkeyTarget::Quick, window, cx);
        let quick = group(group_title(crate::state::quick_settings_name()), false)
            .child(row(
                hotkey_title(),
                div().flex().items_center().gap(px(SPACE_2)).child(clear).child(recorder),
            ))
            .children(reveal_error("quick-hotkey-error", quick_error, window, cx));

        let shortcuts = self.render_shortcuts(window, cx);
        PageView::new(
            div().flex().flex_col().children(alert).child(screen).child(region).child(quick).child(shortcuts),
        )
    }
}

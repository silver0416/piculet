// release 版不開主控台視窗。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;
mod ui;
mod windows;

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Application, AsyncApp};
use st_platform::{SystemEvent, SystemService};

use crate::state::{AppState, tray_tooltip};
use crate::windows::WindowManager;

/// 更新後的重新啟動最多等舊版結束多久。
const OLD_VERSION_EXIT_TIMEOUT: Duration = Duration::from_secs(15);

fn main() {
    // GPUI 用 log 回報內部錯誤；RUST_LOG 沒設時只印 warn 以上。release 版沒有主控台，不會顯示。
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // 開機自動啟動時帶 --background：只在系統匣待命，不開設定視窗。
    let background = std::env::args().any(|a| a == "--background");

    // 更新後的重新啟動：舊版可能還在結束，等它放開單一實例鎖。
    let updated_from = st_update::previous_from_args(std::env::args_os());
    let mut instance = st_platform::acquire_single_instance();
    let deadline = Instant::now() + OLD_VERSION_EXIT_TIMEOUT;
    while instance.is_none() && updated_from.is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        instance = st_platform::acquire_single_instance();
    }
    let Some(_instance) = instance else {
        // 已經在執行：請它把設定視窗叫出來。
        st_platform::signal_existing_instance();
        return;
    };

    if !cfg!(debug_assertions)
        && let Err(e) = st_platform::sync_installed_version(env!("CARGO_PKG_VERSION"))
    {
        log::warn!("同步安裝版的登錄版本失敗：{e}");
    }

    // 改名遷移（PixCue、screenTrans → Piculet）：舊的設定資料夾與 PaddleOCR 模型資料夾改名成新的，API 金鑰等設定照舊。
    for result in st_config::migrate_legacy_dirs() {
        match result {
            Ok(dir) => log::warn!("已把舊名稱的資料夾搬到 {}", dir.display()),
            Err(e) => log::warn!("搬移舊名稱的資料夾失敗：{e}"),
        }
    }

    // 介面語言：先用系統語言讀設定（全新安裝時的預設值，例如目標語言、內建提示詞，跟著系統語言），
    // 讀完再換成設定裡選的語言，沒改過的內建提示詞也換成該語言。
    st_i18n::set_current(st_i18n::system_lang());
    let mut settings = st_config::Settings::load();
    let lang = settings.language.resolve();
    st_i18n::set_current(lang);
    settings.localize(lang);
    let first_run = settings.api_key.trim().is_empty();
    // 開機啟動以登錄檔為準（使用者可能從工作管理員關掉）；開著就順便更新成目前執行檔的路徑。
    // 舊名稱（PixCue、screenTrans）的開機啟動值換成新名稱：舊值刪掉、改登記 Piculet。
    // debug 版兩者都不改，免得開發時把開機啟動指到 target\debug、或刪掉使用者正在用的舊版設定。
    let legacy_autostart = !cfg!(debug_assertions) && st_platform::remove_legacy_autostart();
    settings.launch_at_startup = st_platform::is_autostart_enabled() || legacy_autostart;
    if settings.launch_at_startup && !cfg!(debug_assertions) {
        let _ = st_platform::set_autostart(true);
    }

    Application::new().with_assets(ui::Assets).run(move |cx| {
        ui::init(cx);
        state::set_component_locale(lang);

        let (system, events, system_error) = match SystemService::start(&tray_tooltip(&settings.hotkey)) {
            Ok((service, rx)) => (Some(Rc::new(service)), Some(rx), None),
            Err(e) => (None, None, Some(e.to_string())),
        };
        let state = cx.new(|_| AppState::new(settings, system, system_error));
        state.update(cx, |s, cx| {
            s.register_saved_hotkey();
            s.preload_models(cx);
            s.preload_ocr_languages(cx);
            s.start_auto_update(cx);
        });
        let wm = WindowManager::new(state.clone(), cx);

        // 背景服務起不來時（沒有快捷鍵與系統匣），一定要開設定視窗讓使用者看到錯誤，
        // 否則程式會隱形地占著單一實例鎖。
        let service_failed = state.read(cx).system_error.is_some();
        if !background || first_run || service_failed {
            wm.update(cx, |wm, cx| wm.show_settings(cx));
        }

        if let Some(previous) = updated_from {
            state.update(cx, |s, cx| s.finish_update(previous, cx));
        }

        if let Some(events) = events {
            let state = state.clone();
            let wm = wm.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(event) = events.recv().await {
                    if event == SystemEvent::CaptureNow {
                        // 等系統匣選單淡出，免得選單被截進圖裡。
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                    }
                    let quit = event == SystemEvent::Quit;
                    let ok = cx.update(|cx| match event {
                        SystemEvent::HotkeyPressed | SystemEvent::CaptureNow => {
                            // 錄製新快捷鍵期間，已經排進來的舊熱鍵事件不算數。
                            if !state.read(cx).recording_hotkey {
                                state.update(cx, |s, cx| s.trigger(cx));
                            }
                        }
                        SystemEvent::RegionHotkeyPressed => {
                            // 框選擷取：錄製新快捷鍵期間一樣不算數。
                            if !state.read(cx).recording_hotkey {
                                state.update(cx, |s, cx| s.trigger_region(cx));
                            }
                        }
                        SystemEvent::CustomHotkeyPressed(hotkey) => {
                            if !state.read(cx).recording_hotkey {
                                state.update(cx, |s, cx| s.on_custom_hotkey(hotkey, cx));
                            }
                        }
                        SystemEvent::QuickSettingsHotkeyPressed => {
                            // 同一個快捷鍵開關「快捷設定」；錄製新快捷鍵期間一樣不算數。
                            if !state.read(cx).recording_hotkey {
                                wm.update(cx, |wm, cx| wm.toggle_quick_settings(cx));
                            }
                        }
                        SystemEvent::OpenQuickSettings => {
                            wm.update(cx, |wm, cx| wm.show_quick_settings(None, cx));
                        }
                        SystemEvent::EscapePressed => {
                            wm.update(cx, |wm, cx| wm.dismiss_subtitle(cx));
                        }
                        SystemEvent::OpenSettings => {
                            wm.update(cx, |wm, cx| wm.show_settings(cx));
                        }
                        SystemEvent::StopWatch => {
                            state.update(cx, |s, cx| s.stop_watch(cx));
                        }
                        SystemEvent::OpenUpdate => {
                            wm.update(cx, |wm, cx| wm.show_update(cx));
                        }
                        SystemEvent::Quit => {
                            state.update(cx, |s, cx| s.quit(cx));
                        }
                    });
                    // Quit 之後已排入的事件（擷取、開設定）都不再處理。
                    if ok.is_err() || quit {
                        break;
                    }
                }
            })
            .detach();
        }
    });
}

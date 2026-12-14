//! 程式內更新的流程：定時檢查 → 下載 → 替換執行檔並重新啟動。實際的連網與檔案操作在 `st-update`。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{AsyncApp, Context, Task, WeakEntity};
use st_i18n::tr;
use st_update::{StagedUpdate, UpdateError, UpdateInfo};

use super::{AppEvent, AppState};

/// 目前的版本號。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 啟動後先讓擷取與視窗就緒，再檢查更新。
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// 程式常駐在系統匣，所以定時看看距離上次檢查夠久了沒有；也讓剛打開的「自動檢查更新」在一段時間內生效。
const POLL_INTERVAL: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateStatus {
    /// 這次執行還沒檢查過。
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// 有新版（[`Update::info`]），還沒下載。
    Available,
    Downloading { done: u64, total: u64 },
    /// 已下載並驗證，重新啟動就會換成新版。
    Ready,
    /// 正在替換執行檔，成功後程式會結束並開啟新版。
    Installing,
    /// 檢查、下載或替換失敗（目前介面語言的說明）。`info` 有值時可以重新下載，或到 Release 頁下載。
    Failed(String),
}

#[derive(Default)]
pub struct Update {
    pub status: UpdateStatus,
    /// 比目前新的版本；檢查到之後一直保留。
    pub info: Option<UpdateInfo>,
    /// 這次啟動剛從舊版更新過來。
    pub just_updated: bool,
    staged: Option<StagedUpdate>,
    cancel: Option<Arc<AtomicBool>>,
    last_check: Option<Instant>,
    task: Option<Task<()>>,
    auto_task: Option<Task<()>>,
}

impl Update {
    /// 正在進行、不能開始別的動作。
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
        )
    }
}

enum DownloadMsg {
    Progress(u64, u64),
    End(Result<StagedUpdate, String>),
}

impl AppState {
    /// 定時自動檢查（設定「自動檢查更新」）。啟動時呼叫一次。
    pub fn start_auto_update(&mut self, cx: &mut Context<Self>) {
        if !st_update::enabled() {
            return;
        }
        self.update.auto_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(FIRST_CHECK_DELAY).await;
            loop {
                let alive = this.update(cx, |this, cx| {
                    let due = this.update.last_check.is_none_or(|at| at.elapsed() >= CHECK_INTERVAL);
                    // 已經知道有新版就不用再查。
                    if this.settings.auto_update_check && due && this.update.info.is_none() {
                        this.run_update_check(false, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(POLL_INTERVAL).await;
            }
        }));
    }

    /// 「檢查更新」按鈕。
    pub fn check_update(&mut self, cx: &mut Context<Self>) {
        self.run_update_check(true, cx);
    }

    /// 自動檢查失敗時不打擾使用者，維持原本的狀態；手動檢查才顯示錯誤。
    fn run_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.update.is_busy() || self.update.status == UpdateStatus::Ready {
            return;
        }
        let before = std::mem::replace(&mut self.update.status, UpdateStatus::Checking);
        let before = if matches!(before, UpdateStatus::Failed(_)) { UpdateStatus::Idle } else { before };
        self.update.last_check = Some(Instant::now());
        cx.notify();
        let lang = st_i18n::current();
        let check = cx.background_executor().spawn(async move {
            st_i18n::scoped(lang, || st_update::check(VERSION).map_err(|e| e.to_string()))
        });
        self.update.task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = check.await;
            this.update(cx, |this, cx| {
                this.update.task = None;
                match result {
                    Ok(Some(info)) => this.on_update_found(info, manual, cx),
                    Ok(None) => this.update.status = UpdateStatus::UpToDate,
                    Err(message) if manual => this.update.status = UpdateStatus::Failed(message),
                    Err(message) => {
                        log::warn!("自動檢查更新失敗：{message}");
                        this.update.status = before;
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn on_update_found(&mut self, info: UpdateInfo, manual: bool, cx: &mut Context<Self>) {
        let version = info.version.clone();
        self.update.info = Some(info);
        self.update.status = UpdateStatus::Available;
        let Some(system) = self.system.clone() else { return };
        system.set_update(Some(&version));
        // 每個新版本只通知一次；手動檢查時使用者正看著結果，不用通知。
        if self.settings.notified_update != version {
            if !manual {
                system.notify(
                    tr!(zh_tw: "有可用的更新", zh_cn: "有可用的更新", ja: "更新があります", en: "Update available"),
                    &format!("Piculet v{version}"),
                );
            }
            self.update_settings(cx, |s| s.notified_update = version);
        }
    }

    /// 下載新版。進度在 [`UpdateStatus::Downloading`]，完成後是 [`UpdateStatus::Ready`]。
    pub fn download_update(&mut self, cx: &mut Context<Self>) {
        // 上一個下載（含剛取消、還在收尾的）結束前不開新的。
        if self.update.is_busy() || self.update.cancel.is_some() {
            return;
        }
        let Some(info) = self.update.info.clone() else { return };
        let Some(total) = info.asset.as_ref().map(|a| a.size) else { return };
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(e) => {
                self.update.status = UpdateStatus::Failed(UpdateError::Io(e.to_string()).to_string());
                cx.notify();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let lang = st_i18n::current();
        let (tx, rx) = async_channel::unbounded::<DownloadMsg>();
        let spawned = std::thread::Builder::new().name("update-download".into()).spawn({
            let cancel = cancel.clone();
            move || {
                let result = st_i18n::scoped(lang, || {
                    st_update::download(&info, &exe, &cancel, &mut |done, total| {
                        let _ = tx.try_send(DownloadMsg::Progress(done, total));
                    })
                    .map_err(|e| e.to_string())
                });
                let _ = tx.send_blocking(DownloadMsg::End(result));
            }
        });
        if let Err(e) = spawned {
            self.update.status = UpdateStatus::Failed(e.to_string());
            cx.notify();
            return;
        }
        self.update.cancel = Some(cancel.clone());
        self.update.status = UpdateStatus::Downloading { done: 0, total };
        cx.notify();
        self.update.task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(first) = rx.recv().await {
                // 一次把已到的訊息都拿出來，進度只用最新的。
                let mut last = first;
                while !matches!(last, DownloadMsg::End(_)) {
                    match rx.try_recv() {
                        Ok(more) => last = more,
                        Err(_) => break,
                    }
                }
                let ended = matches!(last, DownloadMsg::End(_));
                let alive = this.update(cx, |this, cx| {
                    let cancelled = cancel.load(Ordering::SeqCst);
                    match last {
                        DownloadMsg::Progress(done, total) if !cancelled => {
                            this.update.status = UpdateStatus::Downloading { done, total };
                        }
                        DownloadMsg::Progress(..) => {}
                        DownloadMsg::End(result) => {
                            this.update.cancel = None;
                            this.update.task = None;
                            match result {
                                // 取消的同時剛好下載完：不留檔案。
                                Ok(staged) if cancelled => {
                                    let _ = std::fs::remove_file(&staged.path);
                                    this.update.status = UpdateStatus::Available;
                                }
                                Ok(staged) => {
                                    this.update.staged = Some(staged);
                                    this.update.status = UpdateStatus::Ready;
                                }
                                Err(_) if cancelled => this.update.status = UpdateStatus::Available,
                                Err(message) => this.update.status = UpdateStatus::Failed(message),
                            }
                        }
                    }
                    cx.notify();
                });
                if ended || alive.is_err() {
                    break;
                }
            }
        }));
    }

    /// 停止下載（已下載的部分會刪掉）。
    pub fn cancel_update_download(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.update.cancel.as_ref() {
            cancel.store(true, Ordering::SeqCst);
            self.update.status = UpdateStatus::Available;
            cx.notify();
        }
    }

    /// 換成下載好的新版並重新啟動。失敗時維持目前的版本，顯示原因。
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        if self.update.status != UpdateStatus::Ready {
            return;
        }
        let Some(staged) = self.update.staged.take() else { return };
        self.update.status = UpdateStatus::Installing;
        cx.notify();
        // 新版一啟動就會讀設定檔，先寫好。
        self.flush_save();
        let lang = st_i18n::current();
        let install = cx.background_executor().spawn(async move {
            st_i18n::scoped(lang, || {
                let exe = std::env::current_exe().map_err(|e| UpdateError::Io(e.to_string()).to_string())?;
                st_update::install(&staged, &exe).map_err(|e| e.to_string())
            })
        });
        self.update.task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = install.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => this.quit(cx),
                Err(message) => {
                    this.update.status = UpdateStatus::Failed(message);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// 這次啟動是更新後的重新啟動：刪除舊檔，並打開設定視窗的「版本與更新」。
    pub fn finish_update(&mut self, previous: PathBuf, cx: &mut Context<Self>) {
        let finish = cx.background_executor().spawn(async move {
            let exe = std::env::current_exe().ok()?;
            st_update::finish(&previous, &exe)
        });
        // 不放進 `update.task`：同時按「檢查更新」時會被換掉，就不會顯示「已更新」。
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Some(finished) = finish.await else { return };
            if !finished.removed {
                log::warn!("更新後無法刪除舊版執行檔");
            }
            this.update(cx, |this, cx| {
                this.update.just_updated = true;
                cx.emit(AppEvent::OpenUpdate);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 用瀏覽器開啟新版的 Release 頁（更新內容與手動下載）；沒有新版時是所有版本的頁面。
    pub fn open_release_page(&self, cx: &mut Context<Self>) {
        let url = self.update.info.as_ref().map_or(st_update::RELEASES_URL, |i| i.page_url.as_str());
        cx.open_url(url);
    }
}

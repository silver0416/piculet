use crate::{InstallError, capability_tag};
use st_i18n::{Lang, tr};
use std::mem::size_of;
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{Error, HRESULT, Owned, PCWSTR, w};

fn script(lang: Lang) -> String {
    let tag = capability_tag(lang);
    // Import the OS copy of DISM explicitly so elevated commands never resolve a user module.
    format!(
        concat!(
            "$n = 'Language.OCR~~~{tag}~0.0.1.0'; try {{ ",
            r"Import-Module -Name ($PSHOME + '\Modules\Dism\Dism.psd1') -ErrorAction Stop; ",
            r"if ((Dism\Get-WindowsCapability -Online -Name $n -ErrorAction Stop).State -eq 'Installed') {{ exit 0 }}; ",
            r"$null = Dism\Add-WindowsCapability -Online -Name $n -ErrorAction Stop; exit 0 ",
            "}} catch {{ exit 1 }}",
        ),
        tag = tag,
    )
}

fn parameters(lang: Lang) -> String {
    let script = script(lang);
    format!(
        r#"-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -Command "{script}""#
    )
}

pub(crate) fn install(lang: Lang) -> Result<(), InstallError> {
    let process = start(lang)?;
    let status = unsafe { WaitForSingleObject(*process, INFINITE) };
    if status == WAIT_FAILED {
        return Err(windows_error(Error::from_win32()));
    }
    if status != WAIT_OBJECT_0 {
        return Err(InstallError::Failed(tr!(
            zh_tw: format!("等待安裝程序時回傳狀態 {}", status.0),
            zh_cn: format!("等待安装进程时返回状态 {}", status.0),
            ja: format!("インストールの待機ステータス {}", status.0),
            en: format!("Installation wait returned status {}", status.0),
        )));
    }
    let mut code = 0;
    unsafe { GetExitCodeProcess(*process, &mut code) }.map_err(windows_error)?;
    check_exit_code(code)
}

fn start(lang: Lang) -> Result<Owned<HANDLE>, InstallError> {
    let directory = system_directory()?;
    let mut executable = directory[..directory.len() - 1].to_vec();
    executable.extend(
        r"\WindowsPowerShell\v1.0\powershell.exe"
            .encode_utf16()
            .chain([0]),
    );
    let parameters: Vec<_> = parameters(lang).encode_utf16().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(executable.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(windows_error)?;
    let launched = unsafe { ShellExecuteExW(&mut info) };
    unsafe { CoUninitialize() };
    launched.map_err(launch_error)?;
    if info.hProcess.is_invalid() {
        return Err(InstallError::Failed(
            tr!(
                zh_tw: "Windows 未回傳安裝程序的控制代碼",
                zh_cn: "Windows 未返回安装进程的句柄",
                ja: "Windows からインストールプロセスのハンドルが返されませんでした",
                en: "Windows did not return a handle for the installation process",
            )
            .into(),
        ));
    }
    // SEE_MASK_NOCLOSEPROCESS transfers ownership of this handle to the caller.
    Ok(unsafe { Owned::new(info.hProcess) })
}

fn system_directory() -> Result<Vec<u16>, InstallError> {
    let mut path = vec![0; 260];
    loop {
        let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
        if length == 0 {
            return Err(windows_error(Error::from_win32()));
        }
        if length < path.len() {
            path.truncate(length + 1);
            return Ok(path);
        }
        path.resize(length + 1, 0);
    }
}

fn launch_error(error: Error) -> InstallError {
    if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
        InstallError::Declined
    } else {
        windows_error(error)
    }
}

fn windows_error(error: Error) -> InstallError {
    let code = error.code().0 as u32;
    InstallError::Failed(tr!(
        zh_tw: format!("Windows 錯誤 0x{code:08X}"),
        zh_cn: format!("Windows 错误 0x{code:08X}"),
        ja: format!("Windows エラー 0x{code:08X}"),
        en: format!("Windows error 0x{code:08X}"),
    ))
}

fn check_exit_code(code: u32) -> Result<(), InstallError> {
    if code == 0 {
        Ok(())
    } else {
        Err(InstallError::Failed(tr!(
            zh_tw: format!("結束代碼 {code}"),
            zh_cn: format!("退出代码 {code}"),
            ja: format!("終了コード {code}"),
            en: format!("Exit code {code}"),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

    #[test]
    fn command_uses_only_the_four_fixed_windows_capabilities() {
        for (lang, capability) in [
            (Lang::ZhTw, "Language.OCR~~~zh-TW~0.0.1.0"),
            (Lang::ZhCn, "Language.OCR~~~zh-CN~0.0.1.0"),
            (Lang::Ja, "Language.OCR~~~ja-JP~0.0.1.0"),
            (Lang::En, "Language.OCR~~~en-US~0.0.1.0"),
        ] {
            let args = parameters(lang);
            let script = args
                .strip_prefix("-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -Command \"")
                .and_then(|script| script.strip_suffix('"'))
                .unwrap();
            let (name, body) = script
                .strip_prefix("$n = '")
                .and_then(|script| script.split_once("'; "))
                .unwrap();
            assert_eq!(name, capability);
            assert_eq!(
                body,
                concat!(
                    "try { ",
                    r"Import-Module -Name ($PSHOME + '\Modules\Dism\Dism.psd1') -ErrorAction Stop; ",
                    r"if ((Dism\Get-WindowsCapability -Online -Name $n -ErrorAction Stop).State -eq 'Installed') { exit 0 }; ",
                    r"$null = Dism\Add-WindowsCapability -Online -Name $n -ErrorAction Stop; exit 0 ",
                    "} catch { exit 1 }",
                ),
            );
        }
    }

    #[test]
    fn maps_only_shell_cancellation_to_declined() {
        let error = |code| Error::from_hresult(HRESULT::from_win32(code));
        assert_eq!(
            launch_error(error(ERROR_CANCELLED.0)),
            InstallError::Declined
        );
        assert!(matches!(
            launch_error(error(ERROR_ACCESS_DENIED.0)),
            InstallError::Failed(_)
        ));
    }

    #[test]
    fn treats_every_nonzero_process_exit_as_failure() {
        st_i18n::scoped(Lang::ZhTw, || {
            assert_eq!(check_exit_code(0), Ok(()));
            assert_eq!(
                check_exit_code(1),
                Err(InstallError::Failed("結束代碼 1".into()))
            );
            assert_eq!(
                check_exit_code(1223),
                Err(InstallError::Failed("結束代碼 1223".into()))
            );
        });
    }
}

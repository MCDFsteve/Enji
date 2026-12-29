//! Platform-specific application of a downloaded & verified update package.

use super::InstallMode;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Detached updater has been launched and is waiting for this process to
    /// exit so it can swap files and relaunch the updated app.
    ExitNow,
    /// Handed off to the OS installer, package manager, or system Files/Share
    /// sheet; the app can stay running.
    OpenedExternal,
}

pub fn apply_update(mode: InstallMode, package_path: &Path) -> Result<ApplyOutcome, String> {
    if !package_path.is_file() {
        return Err("更新包文件不存在，请重新下载".to_string());
    }
    match mode {
        InstallMode::WindowsPortableZip => apply_windows_zip(package_path),
        InstallMode::WindowsMsi => apply_windows_msi(package_path),
        InstallMode::MacosDmg => apply_macos_dmg(package_path),
        InstallMode::LinuxAppImage => apply_linux_appimage(package_path),
        InstallMode::LinuxTarXz => apply_linux_tar_xz(package_path),
        InstallMode::LinuxDeb => open_via_platform(package_path),
        InstallMode::AndroidApk => open_android_apk(package_path),
        InstallMode::IosIpaToFiles => open_via_platform(package_path),
        InstallMode::OpenReleasePage => Err("当前平台暂不支持应用内安装".to_string()),
    }
}

fn open_via_platform(path: &Path) -> Result<ApplyOutcome, String> {
    bern::platform::open_path(path).map_err(|e| e.message)?;
    Ok(ApplyOutcome::OpenedExternal)
}

fn open_android_apk(path: &Path) -> Result<ApplyOutcome, String> {
    match bern::platform::open_path(path) {
        Ok(()) => Ok(ApplyOutcome::OpenedExternal),
        Err(err) => {
            if err.message.contains("Allow installing apps") {
                Err("请在系统设置中允许安装未知应用，返回后再次点击安装".to_string())
            } else {
                Err(err.message)
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn apply_windows_zip(zip_path: &Path) -> Result<ApplyOutcome, String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序路径：{e}"))?;
    let target_dir = exe
        .parent()
        .ok_or_else(|| "无法定位当前程序目录".to_string())?;
    let updates_dir = zip_path
        .parent()
        .ok_or_else(|| "无法定位更新临时目录".to_string())?;
    let stage_dir = updates_dir.join(format!("stage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage_dir);
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("无法创建解压目录：{e}"))?;

    extract_zip_safely(zip_path, &stage_dir)?;
    let payload_dir = unwrap_single_dir(&stage_dir);

    let pid = std::process::id();
    let script_path = updates_dir.join(format!("apply-update-{pid}.cmd"));
    let script = format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         setlocal\r\n\
         set \"PID={pid}\"\r\n\
         set \"SRC={src}\"\r\n\
         set \"DST={dst}\"\r\n\
         set \"EXE={exe}\"\r\n\
         set \"STAGE={stage}\"\r\n\
         for /L %%i in (1,1,60) do (\r\n\
           tasklist /FI \"PID eq %PID%\" 2>nul | find \"%PID%\" >nul\r\n\
           if errorlevel 1 goto :copy\r\n\
           timeout /t 1 /nobreak >nul\r\n\
         )\r\n\
         :copy\r\n\
         xcopy /E /Y /I /Q \"%SRC%\\*\" \"%DST%\\\" >nul\r\n\
         start \"\" \"%EXE%\"\r\n\
         rmdir /S /Q \"%STAGE%\" >nul 2>&1\r\n\
         del /F /Q \"%~f0\" >nul 2>&1\r\n",
        pid = pid,
        src = payload_dir.display(),
        dst = target_dir.display(),
        exe = exe.display(),
        stage = stage_dir.display(),
    );
    std::fs::write(&script_path, script).map_err(|e| format!("无法写入更新脚本：{e}"))?;

    std::process::Command::new("cmd.exe")
        .args(["/C", &script_path.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("无法启动更新脚本：{e}"))?;

    Ok(ApplyOutcome::ExitNow)
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_zip(_zip_path: &Path) -> Result<ApplyOutcome, String> {
    Err("当前系统不是 Windows".to_string())
}

#[cfg(target_os = "windows")]
fn apply_windows_msi(msi_path: &Path) -> Result<ApplyOutcome, String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序路径：{e}"))?;
    let updates_dir = msi_path
        .parent()
        .ok_or_else(|| "无法定位更新临时目录".to_string())?;
    let pid = std::process::id();
    let script_path = updates_dir.join(format!("apply-msi-{pid}.cmd"));
    let script = format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         setlocal\r\n\
         set \"PID={pid}\"\r\n\
         for /L %%i in (1,1,60) do (\r\n\
           tasklist /FI \"PID eq %PID%\" 2>nul | find \"%PID%\" >nul\r\n\
           if errorlevel 1 goto :install\r\n\
           timeout /t 1 /nobreak >nul\r\n\
         )\r\n\
         :install\r\n\
         msiexec /i \"{msi}\" /passive /norestart\r\n\
         if exist \"{exe}\" start \"\" \"{exe}\"\r\n\
         del /F /Q \"%~f0\" >nul 2>&1\r\n",
        pid = pid,
        msi = msi_path.display(),
        exe = exe.display(),
    );
    std::fs::write(&script_path, script).map_err(|e| format!("无法写入安装脚本：{e}"))?;

    std::process::Command::new("cmd.exe")
        .args(["/C", &script_path.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("无法启动安装脚本：{e}"))?;

    Ok(ApplyOutcome::ExitNow)
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_msi(_msi_path: &Path) -> Result<ApplyOutcome, String> {
    Err("当前系统不是 Windows".to_string())
}

#[cfg(target_os = "windows")]
fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("无法打开更新包：{e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("更新包格式损坏：{e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩项失败：{e}"))?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("更新包含有非法路径".to_string());
        };
        let out_path = dest_dir.join(enclosed);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("创建目录失败：{e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建父目录失败：{e}"))?;
            }
            let mut out =
                std::fs::File::create(&out_path).map_err(|e| format!("解压文件失败：{e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("写入解压文件失败：{e}"))?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn unwrap_single_dir(dir: &Path) -> std::path::PathBuf {
    let entries: Vec<_> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    if entries.len() == 1 && entries[0].path().is_dir() {
        entries[0].path()
    } else {
        dir.to_path_buf()
    }
}

#[cfg(target_os = "macos")]
fn apply_macos_dmg(dmg_path: &Path) -> Result<ApplyOutcome, String> {
    use std::process::Command;

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let current_app = exe
        .ancestors()
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
        .map(Path::to_path_buf);

    // If running from a dev build outside a `.app` bundle, just open the DMG.
    let Some(target_app) = current_app else {
        Command::new("open")
            .arg(dmg_path)
            .spawn()
            .map_err(|e| format!("无法打开镜像文件：{e}"))?;
        return Ok(ApplyOutcome::OpenedExternal);
    };

    let updates_dir = dmg_path
        .parent()
        .ok_or_else(|| "无法定位更新缓存目录".to_string())?;
    let pid = std::process::id();
    let mount_dir = updates_dir.join(format!("mnt-{pid}"));
    let stage_dir = updates_dir.join(format!("stage-{pid}"));
    let _ = std::fs::remove_dir_all(&mount_dir);
    let _ = std::fs::remove_dir_all(&stage_dir);
    std::fs::create_dir_all(&mount_dir).map_err(|e| format!("无法创建挂载目录：{e}"))?;
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("无法创建暂存目录：{e}"))?;

    let attach = Command::new("hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noverify",
            "-mountpoint",
        ])
        .arg(&mount_dir)
        .arg(dmg_path)
        .output()
        .map_err(|e| format!("挂载 DMG 失败：{e}"))?;
    if !attach.status.success() {
        let _ = std::fs::remove_dir_all(&mount_dir);
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err("挂载更新镜像失败".to_string());
    }

    let copy_result = (|| -> Result<std::path::PathBuf, String> {
        let app_in_dmg = std::fs::read_dir(&mount_dir)
            .map_err(|e| format!("无法读取镜像内容：{e}"))?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .ok_or_else(|| "更新镜像中未找到应用程序包".to_string())?;

        let app_name = app_in_dmg
            .file_name()
            .ok_or_else(|| "应用包名称无效".to_string())?;
        let staged_app = stage_dir.join(app_name);
        let status = Command::new("ditto")
            .arg(&app_in_dmg)
            .arg(&staged_app)
            .status()
            .map_err(|e| format!("解压应用包失败：{e}"))?;
        if !status.success() {
            return Err("复制新版本应用失败".to_string());
        }
        let _ = Command::new("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&staged_app)
            .status();
        Ok(staged_app)
    })();

    let _ = Command::new("hdiutil")
        .args(["detach", "-force"])
        .arg(&mount_dir)
        .output();
    let _ = std::fs::remove_dir_all(&mount_dir);

    let staged_app = match copy_result {
        Ok(p) => p,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(err);
        }
    };

    let script_path = updates_dir.join(format!("apply-macos-{pid}.sh"));
    let script = r#"#!/bin/sh
PID="$1"
DST="$2"
SRC="$3"
STAGE="$4"
SELF="$5"

i=0
while kill -0 "$PID" 2>/dev/null && [ "$i" -lt 120 ]; do
  sleep 0.25
  i=$((i + 1))
done

PARENT="$(dirname "$DST")"
if [ -w "$PARENT" ] && { [ ! -e "$DST" ] || [ -w "$DST" ]; }; then
  rm -rf "$DST.bak"
  if mv "$DST" "$DST.bak" && mv "$SRC" "$DST"; then
    rm -rf "$DST.bak"
  else
    [ -d "$DST.bak" ] && mv "$DST.bak" "$DST"
    exit 1
  fi
else
  /usr/bin/osascript -e 'on run argv' \
    -e 'set dst to item 1 of argv' \
    -e 'set src to item 2 of argv' \
    -e 'do shell script "rm -rf " & quoted form of (dst & ".bak") & " && mv " & quoted form of dst & " " & quoted form of (dst & ".bak") & " && mv " & quoted form of src & " " & quoted form of dst & " && rm -rf " & quoted form of (dst & ".bak") with administrator privileges' \
    -e 'end run' "$DST" "$SRC" || exit 1
fi

xattr -dr com.apple.quarantine "$DST" >/dev/null 2>&1 || true
open -n "$DST"
rm -rf "$STAGE" "$SELF"
"#;
    std::fs::write(&script_path, script).map_err(|e| format!("无法写入更新脚本：{e}"))?;

    Command::new("/bin/sh")
        .arg(&script_path)
        .arg(pid.to_string())
        .arg(&target_app)
        .arg(&staged_app)
        .arg(&stage_dir)
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("无法启动更新进程：{e}"))?;

    Ok(ApplyOutcome::ExitNow)
}

#[cfg(not(target_os = "macos"))]
fn apply_macos_dmg(_dmg_path: &Path) -> Result<ApplyOutcome, String> {
    Err("当前系统不是 macOS".to_string())
}

#[cfg(target_os = "linux")]
fn apply_linux_appimage(new_appimage: &Path) -> Result<ApplyOutcome, String> {
    use std::os::unix::fs::PermissionsExt;

    let current = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "未检测到当前 AppImage 路径".to_string())?;
    let parent = current
        .parent()
        .ok_or_else(|| "无法定位 AppImage 目录".to_string())?;
    let tmp = parent.join(format!(".enji-update-{}.AppImage", std::process::id()));

    std::fs::copy(new_appimage, &tmp).map_err(|e| format!("准备新 AppImage 失败：{e}"))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置可执行权限失败：{e}"))?;
    std::fs::rename(&tmp, &current).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换 AppImage 失败：{e}")
    })?;

    std::process::Command::new(&current)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("OWD")
        .env_remove("ARGV0")
        .spawn()
        .map_err(|e| format!("启动新版本失败：{e}"))?;

    Ok(ApplyOutcome::ExitNow)
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_appimage(_new_appimage: &Path) -> Result<ApplyOutcome, String> {
    Err("当前系统不是 Linux".to_string())
}

#[cfg(target_os = "linux")]
fn apply_linux_tar_xz(archive_path: &Path) -> Result<ApplyOutcome, String> {
    use std::process::Command;

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let target_dir = exe
        .parent()
        .ok_or_else(|| "无法定位程序目录".to_string())?;
    let updates_dir = archive_path
        .parent()
        .ok_or_else(|| "无法定位更新目录".to_string())?;
    let pid = std::process::id();
    let stage_dir = updates_dir.join(format!("stage-{pid}"));
    let _ = std::fs::remove_dir_all(&stage_dir);
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("无法创建解压目录：{e}"))?;

    let status = Command::new("tar")
        .args(["-xJf"])
        .arg(archive_path)
        .arg("-C")
        .arg(&stage_dir)
        .status()
        .map_err(|e| format!("解压更新包失败：{e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err("解压 .tar.xz 更新包失败".to_string());
    }

    let payload_dir = unwrap_single_dir(&stage_dir);
    let script_path = updates_dir.join(format!("apply-linux-{pid}.sh"));
    let script = r#"#!/bin/sh
PID="$1"
SRC="$2"
DST="$3"
EXE="$4"
STAGE="$5"
SELF="$6"

i=0
while kill -0 "$PID" 2>/dev/null && [ "$i" -lt 120 ]; do
  sleep 0.25
  i=$((i + 1))
done

cp -a "$SRC/." "$DST/" || exit 1
chmod +x "$EXE" >/dev/null 2>&1 || true
nohup "$EXE" >/dev/null 2>&1 &
rm -rf "$STAGE" "$SELF"
"#;
    std::fs::write(&script_path, script).map_err(|e| format!("无法写入更新脚本：{e}"))?;

    Command::new("/bin/sh")
        .arg(&script_path)
        .arg(pid.to_string())
        .arg(&payload_dir)
        .arg(target_dir)
        .arg(&exe)
        .arg(&stage_dir)
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("无法启动更新脚本：{e}"))?;

    Ok(ApplyOutcome::ExitNow)
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_tar_xz(_archive_path: &Path) -> Result<ApplyOutcome, String> {
    Err("当前系统不是 Linux".to_string())
}

//! Online update discovery, Ed25519 manifest verification, resumable download
//! with SHA-256 verification, and platform-specific installation/restart.

pub mod installer;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::{Duration, Instant},
};

pub const GITHUB_REPO_URL: &str = "https://github.com/MCDFsteve/Enji";
pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/MCDFsteve/Enji/releases/latest";
pub const GITHUB_RELEASES_LATEST_URL: &str =
    "https://github.com/MCDFsteve/Enji/releases/latest";

/// Primary domestic mirror (HTTP IP direct, strictly Ed25519 + SHA-256 verified).
pub const CN_MIRROR_BASE: &str = "http://43.142.85.190/enji-updates";
/// Upstream overseas mirror (HTTPS, strictly Ed25519 + SHA-256 verified).
pub const JP_MIRROR_BASE: &str = "https://plugins.aimes-soft.com/enji-updates";
/// Ed25519 verifying key paired with the upstream signing key.
pub const MANIFEST_PUBLIC_KEY_HEX: &str =
    "e6959c54a2c9efd7d48ed632396bb88c88124f4d4591d07eb16bbcd7899c2001";

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    WindowsPortableZip,
    WindowsMsi,
    MacosDmg,
    LinuxAppImage,
    LinuxTarXz,
    LinuxDeb,
    AndroidApk,
    IosIpaToFiles,
    OpenReleasePage,
}

impl InstallMode {
    pub fn supports_in_app_download(self) -> bool {
        !matches!(self, InstallMode::OpenReleasePage)
    }

    pub fn download_label(self, english: bool) -> &'static str {
        match self {
            InstallMode::IosIpaToFiles => {
                if english {
                    "Download IPA to Files"
                } else {
                    "下载 IPA 到「文件」"
                }
            }
            _ => {
                if english {
                    "Download Update"
                } else {
                    "下载更新"
                }
            }
        }
    }

    pub fn action_label(self, english: bool) -> &'static str {
        match self {
            InstallMode::WindowsPortableZip
            | InstallMode::WindowsMsi
            | InstallMode::MacosDmg
            | InstallMode::LinuxAppImage
            | InstallMode::LinuxTarXz => {
                if english {
                    "Restart to Update"
                } else {
                    "立即重启更新"
                }
            }
            InstallMode::LinuxDeb | InstallMode::AndroidApk => {
                if english {
                    "Install Update"
                } else {
                    "立即安装"
                }
            }
            InstallMode::IosIpaToFiles => {
                if english {
                    "Save to Files / Share"
                } else {
                    "另存到「文件」/ 分享"
                }
            }
            InstallMode::OpenReleasePage => {
                if english {
                    "Download on GitHub"
                } else {
                    "前往 GitHub 下载"
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadSource {
    pub url: String,
    /// HTTP mirrors MUST have a signed SHA-256 hash before downloading.
    pub requires_sha256: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchedAsset {
    pub name: String,
    pub version: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub install_mode: InstallMode,
    pub sources: Vec<DownloadSource>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub asset: Option<MatchedAsset>,
}

#[derive(Clone, Debug)]
pub enum DownloadEvent {
    Progress { downloaded: u64, total: u64 },
    Verifying,
}

#[derive(Deserialize)]
struct SignedManifest {
    schema: u32,
    version: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    release_url: String,
    #[serde(default)]
    assets: Vec<ManifestAsset>,
}

#[derive(Deserialize)]
struct ManifestAsset {
    name: String,
    platform: String,
    arch: String,
    #[serde(default)]
    flavor: String,
    kind: String,
    size: u64,
    sha256: String,
    path: String,
    #[serde(default)]
    github_url: String,
}

#[derive(Clone, Debug)]
struct TargetProfile {
    platform: &'static str,
    arch: &'static str,
    flavor: &'static str,
    preferred_kinds: &'static [(&'static str, InstallMode)],
}

/// Fetch the latest release:
/// 1. CN mirror (Ed25519 verified)
/// 2. JP mirror (Ed25519 verified)
/// 3. GitHub Releases API (with direct asset matching)
/// 4. GitHub `/releases/latest` redirect fallback
pub async fn fetch_latest(
    http: &reqwest::Client,
    current_version: &str,
) -> Result<Release, String> {
    let user_agent = format!("Enji/{current_version}");
    let target = detect_target();

    for base in [CN_MIRROR_BASE, JP_MIRROR_BASE] {
        if let Some(release) = fetch_from_mirror(http, &user_agent, base, target.as_ref()).await {
            return Ok(release);
        }
    }
    if let Some(release) = fetch_via_github_api(http, &user_agent, target.as_ref()).await {
        return Ok(release);
    }
    if let Some(release) = fetch_via_github_redirect(http, &user_agent).await {
        return Ok(release);
    }
    Err("检查更新失败，请稍后重试".to_string())
}

async fn fetch_from_mirror(
    http: &reqwest::Client,
    user_agent: &str,
    base: &str,
    target: Option<&TargetProfile>,
) -> Option<Release> {
    let manifest_url = format!("{base}/v1/manifest.json");
    let resp = http
        .get(&manifest_url)
        .header("User-Agent", user_agent)
        .timeout(MANIFEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let header_sig = resp
        .headers()
        .get("x-manifest-signature")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let body = resp.bytes().await.ok()?;

    let sig_hex = match header_sig {
        Some(sig) => sig,
        None => {
            let sig_url = format!("{base}/v1/manifest.json.sig");
            let sresp = http
                .get(&sig_url)
                .header("User-Agent", user_agent)
                .timeout(MANIFEST_TIMEOUT)
                .send()
                .await
                .ok()?;
            if !sresp.status().is_success() {
                return None;
            }
            sresp.text().await.ok()?.trim().to_string()
        }
    };

    verify_manifest_signature(&body, &sig_hex).ok()?;
    let manifest: SignedManifest = serde_json::from_slice(&body).ok()?;
    if manifest.schema != 1 {
        return None;
    }
    let version = normalize_version(&manifest.version);
    parse_semver(&version)?;

    let url = if manifest.release_url.starts_with("https://") {
        manifest.release_url
    } else {
        GITHUB_RELEASES_LATEST_URL.to_string()
    };

    let matched = target.and_then(|profile| match_manifest_asset(&version, &manifest.assets, profile));
    Some(Release {
        version,
        notes: manifest.notes.trim().to_string(),
        url,
        asset: matched,
    })
}

fn match_manifest_asset(
    version: &str,
    assets: &[ManifestAsset],
    profile: &TargetProfile,
) -> Option<MatchedAsset> {
    for &(kind, mode) in profile.preferred_kinds {
        let found = assets.iter().find(|a| {
            a.platform == profile.platform
                && a.arch == profile.arch
                && a.flavor == profile.flavor
                && a.kind == kind
                && is_valid_sha256_hex(&a.sha256)
                && is_safe_filename(&a.name)
        });
        if let Some(a) = found {
            let rel_path = a.path.trim_start_matches('/');
            let mut sources = vec![
                DownloadSource {
                    url: format!("{CN_MIRROR_BASE}/{rel_path}"),
                    requires_sha256: true,
                },
                DownloadSource {
                    url: format!("{JP_MIRROR_BASE}/{rel_path}"),
                    requires_sha256: true,
                },
            ];
            if a.github_url.starts_with("https://") {
                sources.push(DownloadSource {
                    url: a.github_url.clone(),
                    requires_sha256: true,
                });
            }
            return Some(MatchedAsset {
                name: a.name.clone(),
                version: version.to_string(),
                size: a.size,
                sha256: Some(a.sha256.to_ascii_lowercase()),
                install_mode: mode,
                sources,
            });
        }
    }
    None
}

async fn fetch_via_github_api(
    http: &reqwest::Client,
    user_agent: &str,
    target: Option<&TargetProfile>,
) -> Option<Release> {
    let resp = http
        .get(GITHUB_RELEASES_API)
        .header("User-Agent", user_agent)
        .header("Accept", "application/vnd.github+json")
        .timeout(MANIFEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let version = normalize_version(json["tag_name"].as_str()?);
    parse_semver(&version)?;
    let notes = json["body"].as_str().unwrap_or("").trim().to_string();
    let url = json["html_url"]
        .as_str()
        .map(str::trim)
        .filter(|url| url.starts_with("https://"))
        .unwrap_or(GITHUB_RELEASES_LATEST_URL)
        .to_string();

    let matched = target.and_then(|profile| {
        let arr = json["assets"].as_array()?;
        match_github_assets(&version, arr, profile)
    });

    Some(Release {
        version,
        notes,
        url,
        asset: matched,
    })
}

fn match_github_assets(
    version: &str,
    assets: &[Value],
    profile: &TargetProfile,
) -> Option<MatchedAsset> {
    for &(kind, mode) in profile.preferred_kinds {
        for item in assets {
            let Some(name) = item["name"].as_str() else {
                continue;
            };
            let Some(dl_url) = item["browser_download_url"].as_str() else {
                continue;
            };
            if !dl_url.starts_with("https://") || !is_safe_filename(name) {
                continue;
            }
            let Some((platform, arch, flavor, a_kind)) = classify_filename(name) else {
                continue;
            };
            if platform == profile.platform
                && arch == profile.arch
                && flavor == profile.flavor
                && a_kind == kind
            {
                let size = item["size"].as_u64().unwrap_or(0);
                return Some(MatchedAsset {
                    name: name.to_string(),
                    version: version.to_string(),
                    size,
                    sha256: None,
                    install_mode: mode,
                    sources: vec![DownloadSource {
                        url: dl_url.to_string(),
                        requires_sha256: false,
                    }],
                });
            }
        }
    }
    None
}

async fn fetch_via_github_redirect(http: &reqwest::Client, user_agent: &str) -> Option<Release> {
    let resp = http
        .get(GITHUB_RELEASES_LATEST_URL)
        .header("User-Agent", user_agent)
        .timeout(MANIFEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().as_str().to_string();
    let version = parse_tag_from_url(&final_url)?;
    Some(Release {
        version,
        notes: String::new(),
        url: final_url,
        asset: None,
    })
}

/// Download the matched asset with CN -> JP -> GitHub fallback, Range resume,
/// cancellation support, and mandatory SHA-256 verification for mirrored files.
pub async fn download_asset(
    http: &reqwest::Client,
    current_version: &str,
    asset: &MatchedAsset,
    cancel: Arc<AtomicBool>,
    mut on_event: impl FnMut(DownloadEvent) + Send,
) -> Result<PathBuf, String> {
    if !is_safe_filename(&asset.name) {
        return Err("更新包文件名异常".to_string());
    }
    let dest = destination_path(asset)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建下载目录：{e}"))?;
    }

    // If a verified final file is already on disk, reuse it immediately.
    if dest.is_file() {
        if let Some(expected_sha) = asset.sha256.as_deref() {
            on_event(DownloadEvent::Verifying);
            if verify_file_sha256(&dest, expected_sha).is_ok() {
                return Ok(dest);
            }
            let _ = std::fs::remove_file(&dest);
        } else if asset.size > 0
            && std::fs::metadata(&dest).is_ok_and(|m| m.len() == asset.size)
        {
            return Ok(dest);
        }
    }

    let part_path = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));
    let user_agent = format!("Enji/{current_version}");
    let mut last_err = "没有可用的更新下载地址".to_string();

    for source in &asset.sources {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("已取消下载".to_string());
        }
        if source.requires_sha256 && asset.sha256.is_none() {
            continue;
        }
        if source.url.starts_with("http://") && asset.sha256.is_none() {
            // Never download from plaintext HTTP without an Ed25519-signed hash.
            continue;
        }

        match download_from_source(
            http,
            &user_agent,
            &source.url,
            &part_path,
            asset.size,
            &cancel,
            &mut on_event,
        )
        .await
        {
            Ok(()) => {
                if let Some(expected_sha) = asset.sha256.as_deref() {
                    on_event(DownloadEvent::Verifying);
                    match verify_file_sha256(&part_path, expected_sha) {
                        Ok(()) => {}
                        Err(err) => {
                            let _ = std::fs::remove_file(&part_path);
                            last_err = err;
                            continue;
                        }
                    }
                }
                if dest.exists() {
                    let _ = std::fs::remove_file(&dest);
                }
                std::fs::rename(&part_path, &dest)
                    .map_err(|e| format!("保存更新包失败：{e}"))?;
                cleanup_old_packages(&dest);
                return Ok(dest);
            }
            Err(err) => {
                if cancel.load(AtomicOrdering::Relaxed) {
                    return Err("已取消下载".to_string());
                }
                last_err = err;
            }
        }
    }

    Err(last_err)
}

async fn download_from_source(
    http: &reqwest::Client,
    user_agent: &str,
    url: &str,
    part_path: &Path,
    expected_total: u64,
    cancel: &AtomicBool,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<(), String> {
    let existing = std::fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    let resume_from = if expected_total > 0 && existing > 0 && existing < expected_total {
        existing
    } else {
        if existing > 0 {
            let _ = std::fs::remove_file(part_path);
        }
        0
    };

    let mut req = http
        .get(url)
        .header("User-Agent", user_agent)
        .timeout(DOWNLOAD_TIMEOUT);
    if resume_from > 0 {
        req = req.header("Range", format!("bytes={resume_from}-"));
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| format!("下载连接失败：{e}"))?;
    let status = resp.status();
    if !(status.is_success() || status == reqwest::StatusCode::PARTIAL_CONTENT) {
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let _ = std::fs::remove_file(part_path);
        }
        return Err(format!("服务器返回错误状态 {}", status.as_u16()));
    }

    let appending = resume_from > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut downloaded = if appending { resume_from } else { 0 };
    let total = if expected_total > 0 {
        expected_total
    } else if appending {
        resp.content_length().map(|n| resume_from + n).unwrap_or(0)
    } else {
        resp.content_length().unwrap_or(0)
    };

    let mut file = if appending {
        std::fs::OpenOptions::new()
            .append(true)
            .open(part_path)
            .map_err(|e| format!("无法续传临时文件：{e}"))?
    } else {
        std::fs::File::create(part_path).map_err(|e| format!("无法创建临时文件：{e}"))?
    };

    on_event(DownloadEvent::Progress { downloaded, total });
    let mut last_emit = Instant::now();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("下载中断：{e}"))?
    {
        if cancel.load(AtomicOrdering::Relaxed) {
            let _ = file.flush();
            return Err("已取消下载".to_string());
        }
        file.write_all(&chunk)
            .map_err(|e| format!("写入更新包失败：{e}"))?;
        downloaded += chunk.len() as u64;
        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            on_event(DownloadEvent::Progress { downloaded, total });
            last_emit = Instant::now();
        }
    }

    file.flush()
        .map_err(|e| format!("保存临时文件失败：{e}"))?;
    on_event(DownloadEvent::Progress { downloaded, total });
    Ok(())
}

fn destination_path(asset: &MatchedAsset) -> Result<PathBuf, String> {
    #[cfg(target_os = "ios")]
    {
        if asset.install_mode == InstallMode::IosIpaToFiles {
            let base = crate::store::phone_music_dir().unwrap_or_else(crate::store::dir);
            return Ok(base.join("Updates").join(&asset.name));
        }
    }
    Ok(crate::store::cache_dir().join("updates").join(&asset.name))
}

fn cleanup_old_packages(keep: &Path) {
    let Some(dir) = keep.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && (name.starts_with("Enji-") || name.ends_with(".part"))
            && path.is_file()
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub fn verify_manifest_signature(payload: &[u8], sig_hex: &str) -> Result<(), String> {
    let pk_bytes = hex::decode(MANIFEST_PUBLIC_KEY_HEX)
        .map_err(|e| format!("无效内置公钥：{e}"))?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| "内置公钥长度无效".to_string())?;
    let vk = VerifyingKey::from_bytes(&pk_arr).map_err(|e| format!("公钥无效：{e}"))?;

    let sig_bytes = hex::decode(sig_hex.trim()).map_err(|e| format!("签名格式无效：{e}"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "签名长度无效".to_string())?;
    let sig = Signature::from_bytes(&sig_arr);
    vk.verify(payload, &sig)
        .map_err(|_| "更新清单签名校验失败".to_string())
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("无法读取已下载文件：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("校验文件读取失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_hex) {
        return Err("更新包完整性校验失败（SHA-256 不匹配）".to_string());
    }
    Ok(())
}

fn detect_target() -> Option<TargetProfile> {
    #[cfg(target_os = "windows")]
    {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        let preferred_kinds: &'static [(&'static str, InstallMode)] = if is_windows_msi_install() {
            &[
                ("msi", InstallMode::WindowsMsi),
                ("zip", InstallMode::WindowsPortableZip),
            ]
        } else {
            &[
                ("zip", InstallMode::WindowsPortableZip),
                ("msi", InstallMode::WindowsMsi),
            ]
        };
        return Some(TargetProfile {
            platform: "windows",
            arch,
            flavor: "",
            preferred_kinds,
        });
    }

    #[cfg(target_os = "macos")]
    {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        return Some(TargetProfile {
            platform: "macos",
            arch,
            flavor: "",
            preferred_kinds: &[("dmg", InstallMode::MacosDmg)],
        });
    }

    #[cfg(target_os = "linux")]
    {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        let flavor = detect_linux_flavor();
        let preferred_kinds: &'static [(&'static str, InstallMode)] =
            if std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()) {
                &[
                    ("appimage", InstallMode::LinuxAppImage),
                    ("tar_xz", InstallMode::LinuxTarXz),
                ]
            } else if is_linux_system_install() {
                &[
                    ("deb", InstallMode::LinuxDeb),
                    ("appimage", InstallMode::LinuxAppImage),
                ]
            } else {
                &[
                    ("tar_xz", InstallMode::LinuxTarXz),
                    ("appimage", InstallMode::LinuxAppImage),
                    ("deb", InstallMode::LinuxDeb),
                ]
            };
        return Some(TargetProfile {
            platform: "linux",
            arch,
            flavor,
            preferred_kinds,
        });
    }

    #[cfg(target_os = "android")]
    {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64-v8a"
        } else if cfg!(target_arch = "arm") {
            "armeabi-v7a"
        } else if cfg!(target_arch = "x86_64") {
            "x86_64"
        } else {
            return None;
        };
        return Some(TargetProfile {
            platform: "android",
            arch,
            flavor: "",
            preferred_kinds: &[("apk", InstallMode::AndroidApk)],
        });
    }

    #[cfg(target_os = "ios")]
    {
        return Some(TargetProfile {
            platform: "ios",
            arch: "arm64",
            flavor: "",
            preferred_kinds: &[("ipa", InstallMode::IosIpaToFiles)],
        });
    }

    #[allow(unreachable_code)]
    None
}

#[cfg(target_os = "windows")]
fn is_windows_msi_install() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return true;
    };
    let Some(dir) = exe.parent() else {
        return true;
    };
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    if lower.contains("\\program files\\") || lower.contains("\\program files (x86)\\") {
        return true;
    }
    !is_dir_writable(dir)
}

#[cfg(target_os = "linux")]
fn detect_linux_flavor() -> &'static str {
    if let Some(env_flavor) = option_env!("ENJI_LINUX_FLAVOR") {
        match env_flavor {
            "gtk" => return "gtk",
            "qt" => return "qt",
            "md3e" => return "md3e",
            _ => {}
        }
    }
    if let Ok(maps) = std::fs::read_to_string("/proc/self/maps") {
        if maps.contains("libgtk-4") || maps.contains("libadwaita") {
            return "gtk";
        }
        if maps.contains("libQt6") {
            return "qt";
        }
    }
    "md3e"
}

#[cfg(target_os = "linux")]
fn is_linux_system_install() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let path_str = dir.to_string_lossy();
    if path_str.starts_with("/usr/") || path_str.starts_with("/opt/") {
        return true;
    }
    !is_dir_writable(dir)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".enji-update-probe-{}", std::process::id()));
    if std::fs::File::create(&probe).is_ok() {
        let _ = std::fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn classify_filename(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    let lower = name.to_ascii_lowercase();
    let kind = if lower.ends_with(".appimage") {
        "appimage"
    } else if lower.ends_with(".tar.xz") {
        "tar_xz"
    } else if lower.ends_with(".deb") {
        "deb"
    } else if lower.ends_with(".msi") {
        "msi"
    } else if lower.ends_with(".zip") {
        "zip"
    } else if lower.ends_with(".dmg") {
        "dmg"
    } else if lower.ends_with(".apk") {
        "apk"
    } else if lower.ends_with(".ipa") {
        "ipa"
    } else {
        return None;
    };

    let (platform, arch, flavor) = if lower.contains("-windows-") {
        let arch = if lower.contains("-arm64") { "arm64" } else { "x64" };
        ("windows", arch, "")
    } else if lower.contains("-macos-") {
        let arch = if lower.contains("-x86_64") || lower.contains("-x64") {
            "x86_64"
        } else {
            "arm64"
        };
        ("macos", arch, "")
    } else if lower.contains("-linux-") {
        let flavor = if lower.contains("linux-gtk") {
            "gtk"
        } else if lower.contains("linux-qt") {
            "qt"
        } else if lower.contains("linux-md3e") {
            "md3e"
        } else {
            ""
        };
        let arch = if lower.contains("-arm64") { "arm64" } else { "x64" };
        ("linux", arch, flavor)
    } else if lower.contains("-wearos-") {
        let arch = if lower.contains("arm64-v8a") {
            "arm64-v8a"
        } else if lower.contains("armeabi-v7a") {
            "armeabi-v7a"
        } else if lower.contains("x86_64") {
            "x86_64"
        } else {
            return None;
        };
        ("wearos", arch, "")
    } else if lower.contains("-android-") {
        let arch = if lower.contains("arm64-v8a") {
            "arm64-v8a"
        } else if lower.contains("armeabi-v7a") {
            "armeabi-v7a"
        } else if lower.contains("x86_64") {
            "x86_64"
        } else {
            return None;
        };
        ("android", arch, "")
    } else if lower.contains("-ios16.") {
        ("ios", "arm64", "ios16")
    } else if lower.contains("-ios.") {
        ("ios", "arm64", "")
    } else if lower.contains("-tvos.") {
        ("tvos", "arm64", "")
    } else if lower.contains("-watchos.") {
        ("watchos", "arm64", "")
    } else {
        return None;
    };

    Some((platform, arch, flavor, kind))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.starts_with('.')
}

pub fn format_progress(downloaded: u64, total: u64) -> String {
    if total > 0 {
        format!("{} / {}", format_size(downloaded), format_size(total))
    } else {
        format_size(downloaded)
    }
}

pub fn format_size(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.0} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn normalize_version(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// Extract a normalized semver tag from a GitHub release URL ending in `/tag/vX.Y.Z`.
pub fn parse_tag_from_url(url: &str) -> Option<String> {
    let (_, after_tag) = url.rsplit_once("/tag/")?;
    let segment = after_tag.split(['?', '#', '/']).next()?.trim();
    let version = normalize_version(segment);
    parse_semver(&version)?;
    Some(version)
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    core: Vec<u64>,
    pre: Vec<PreId>,
}

#[derive(Debug, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Text(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
            (PreId::Num(_), PreId::Text(_)) => Ordering::Less,
            (PreId::Text(_), PreId::Num(_)) => Ordering::Greater,
            (PreId::Text(a), PreId::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let normalized = normalize_version(raw);
    let without_build = normalized.split('+').next()?;
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };
    if core_str.is_empty() {
        return None;
    }
    let mut core = Vec::new();
    for part in core_str.split('.') {
        core.push(part.parse::<u64>().ok()?);
    }
    let mut pre = Vec::new();
    if let Some(pre_str) = pre_str {
        if pre_str.is_empty() {
            return None;
        }
        for part in pre_str.split('.') {
            if part.is_empty() {
                return None;
            }
            if part.bytes().all(|b| b.is_ascii_digit()) {
                pre.push(PreId::Num(part.parse::<u64>().ok()?));
            } else {
                pre.push(PreId::Text(part.to_string()));
            }
        }
    }
    Some(SemVer { core, pre })
}

fn cmp_semver(a: &SemVer, b: &SemVer) -> Ordering {
    let len = a.core.len().max(b.core.len());
    for i in 0..len {
        let av = *a.core.get(i).unwrap_or(&0);
        let bv = *b.core.get(i).unwrap_or(&0);
        match av.cmp(&bv) {
            Ordering::Equal => {}
            non_eq => return non_eq,
        }
    }
    match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (ai, bi) in a.pre.iter().zip(b.pre.iter()) {
                match ai.cmp(bi) {
                    Ordering::Equal => {}
                    non_eq => return non_eq,
                }
            }
            a.pre.len().cmp(&b.pre.len())
        }
    }
}

/// Returns `true` when `remote` is strictly newer than `current` under SemVer ordering.
pub fn is_newer(remote: &str, current: &str) -> bool {
    let (Some(r), Some(c)) = (parse_semver(remote), parse_semver(current)) else {
        return false;
    };
    cmp_semver(&r, &c) == Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering() {
        assert!(is_newer("0.8.1", "0.8.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.8.0", "0.8.0"));
        assert!(!is_newer("0.8.0-rc.1", "0.8.0"));
        assert!(is_newer("0.8.0", "0.8.0-rc.1"));
    }

    #[test]
    fn filename_classification() {
        assert_eq!(
            classify_filename("Enji-0.8.0-macos-arm64.dmg"),
            Some(("macos", "arm64", "", "dmg"))
        );
        assert_eq!(
            classify_filename("Enji-0.8.0-windows-x64.zip"),
            Some(("windows", "x64", "", "zip"))
        );
        assert_eq!(
            classify_filename("Enji-0.8.0-linux-gtk-gnome-x64.AppImage"),
            Some(("linux", "x64", "gtk", "appimage"))
        );
        assert_eq!(
            classify_filename("Enji-0.8.0-ios.ipa"),
            Some(("ios", "arm64", "", "ipa"))
        );
    }
}

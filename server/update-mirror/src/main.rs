use axum::{
    Json, Router,
    body::Body,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::Utc;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom},
    sync::{Mutex, RwLock},
};

const SCHEMA_VERSION: u32 = 1;
const USER_AGENT: &str = "EnjiUpdateMirror/0.1";
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct UpdateManifest {
    schema: u32,
    app: String,
    version: String,
    tag: String,
    published_at: String,
    generated_at: String,
    release_url: String,
    notes: String,
    assets: Vec<ManifestAsset>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ManifestAsset {
    name: String,
    platform: String,
    arch: String,
    flavor: String,
    kind: String,
    size: u64,
    sha256: String,
    path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    github_url: String,
}

#[derive(Clone)]
struct ActiveSnapshot {
    manifest: UpdateManifest,
    manifest_bytes: Vec<u8>,
    signature_hex: String,
    assets_by_name: HashMap<String, ManifestAsset>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Upstream,
    Downstream,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Upstream => "upstream",
            Mode::Downstream => "downstream",
        }
    }
}

struct Config {
    mode: Mode,
    listen: SocketAddr,
    data_dir: PathBuf,
    poll_secs: u64,
    github_repo: String,
    github_token: Option<String>,
    signing_key_file: Option<PathBuf>,
    upstream_url: Option<String>,
    public_key_hex: Option<String>,
    prewarm_max_bytes: u64,
}

struct AppState {
    mode: Mode,
    data_dir: PathBuf,
    http: reqwest::Client,
    upstream_url: Option<String>,
    verifying_key: Option<VerifyingKey>,
    snapshot: RwLock<Option<ActiveSnapshot>>,
    last_sync_error: RwLock<Option<String>>,
    last_sync_at: RwLock<Option<String>>,
    /// Per-asset download locks so concurrent on-demand misses only fetch once.
    inflight: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    updated_at: String,
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--keygen") {
        let out = args
            .get(2)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/etc/enji-update-mirror/signing.key"));
        if let Err(err) = run_keygen(&out) {
            eprintln!("keygen failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    let cfg = match load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("invalid configuration: {err}");
            std::process::exit(1);
        }
    };

    if let Err(err) = fs::create_dir_all(cfg.data_dir.join("releases")).await {
        eprintln!("failed to create data dir {}: {err}", cfg.data_dir.display());
        std::process::exit(1);
    }

    let http = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(60))
        .build()
        .expect("build reqwest client");

    let (signing_key, verifying_key) = match cfg.mode {
        Mode::Upstream => {
            let key_path = cfg
                .signing_key_file
                .as_ref()
                .expect("upstream requires ENJI_MIRROR_SIGNING_KEY_FILE");
            let sk = match load_signing_key(key_path) {
                Ok(sk) => sk,
                Err(err) => {
                    eprintln!("failed to load signing key {}: {err}", key_path.display());
                    std::process::exit(1);
                }
            };
            let vk = sk.verifying_key();
            eprintln!(
                "enji-update-mirror starting in upstream mode, pubkey={}",
                hex::encode(vk.to_bytes())
            );
            (Some(Arc::new(sk)), Some(vk))
        }
        Mode::Downstream => {
            let pk_hex = cfg
                .public_key_hex
                .as_deref()
                .expect("downstream requires ENJI_MIRROR_PUBLIC_KEY");
            let vk = match parse_verifying_key(pk_hex) {
                Ok(vk) => vk,
                Err(err) => {
                    eprintln!("invalid ENJI_MIRROR_PUBLIC_KEY: {err}");
                    std::process::exit(1);
                }
            };
            eprintln!(
                "enji-update-mirror starting in downstream mode, upstream={}",
                cfg.upstream_url.as_deref().unwrap_or("")
            );
            (None, Some(vk))
        }
    };

    let state = Arc::new(AppState {
        mode: cfg.mode,
        data_dir: cfg.data_dir.clone(),
        http,
        upstream_url: cfg.upstream_url.clone(),
        verifying_key,
        snapshot: RwLock::new(None),
        last_sync_error: RwLock::new(None),
        last_sync_at: RwLock::new(None),
        inflight: Mutex::new(HashMap::new()),
    });

    // Warm snapshot from disk if a valid manifest already exists.
    if let Some(snap) = load_cached_snapshot(&cfg.data_dir, verifying_key.as_ref()).await {
        eprintln!(
            "loaded cached manifest from disk: version={} ({} assets)",
            snap.manifest.version,
            snap.manifest.assets.len()
        );
        *state.snapshot.write().await = Some(snap);
    }

    // Spawn background sync loop.
    let sync_state = Arc::clone(&state);
    tokio::spawn(async move {
        match cfg.mode {
            Mode::Upstream => {
                upstream_sync_loop(
                    sync_state,
                    cfg.github_repo,
                    cfg.github_token,
                    signing_key.expect("signing key"),
                    Duration::from_secs(cfg.poll_secs),
                )
                .await;
            }
            Mode::Downstream => {
                downstream_sync_loop(
                    sync_state,
                    cfg.upstream_url.expect("upstream url"),
                    cfg.prewarm_max_bytes,
                    Duration::from_secs(cfg.poll_secs),
                )
                .await;
            }
        }
    });

    let app = Router::new()
        .route("/v1/status", get(handle_status))
        .route("/v1/manifest.json", get(handle_manifest))
        .route("/v1/manifest.json.sig", get(handle_manifest_sig))
        .route("/v1/assets/{version}/{filename}", get(handle_asset))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .expect("bind listen address");
    eprintln!("listening on http://{}", cfg.listen);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("serve http");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

fn run_keygen(out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!("refusing to overwrite existing key at {}", out.display()));
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut rng = rand::rngs::OsRng;
    let sk = SigningKey::generate(&mut rng);
    let vk = sk.verifying_key();
    std::fs::write(out, format!("{}\n", hex::encode(sk.to_bytes()))).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o640));
    }
    println!("{}", hex::encode(vk.to_bytes()));
    Ok(())
}

fn load_config() -> Result<Config, String> {
    let mode_raw = std::env::var("ENJI_MIRROR_MODE").unwrap_or_else(|_| "upstream".into());
    let mode = match mode_raw.trim().to_ascii_lowercase().as_str() {
        "upstream" => Mode::Upstream,
        "downstream" => Mode::Downstream,
        other => return Err(format!("unknown ENJI_MIRROR_MODE: {other}")),
    };
    let listen: SocketAddr = std::env::var("ENJI_MIRROR_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:18790".into())
        .parse()
        .map_err(|e| format!("invalid ENJI_MIRROR_LISTEN: {e}"))?;
    let data_dir = PathBuf::from(
        std::env::var("ENJI_MIRROR_DATA_DIR")
            .unwrap_or_else(|_| "/var/lib/enji-update-mirror".into()),
    );
    let default_poll = if mode == Mode::Upstream { 180 } else { 120 };
    let poll_secs = std::env::var("ENJI_MIRROR_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default_poll)
        .max(30);
    let github_repo = std::env::var("ENJI_MIRROR_GITHUB_REPO")
        .unwrap_or_else(|_| "MCDFsteve/Enji".into());
    let github_token = std::env::var("ENJI_MIRROR_GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let signing_key_file = std::env::var("ENJI_MIRROR_SIGNING_KEY_FILE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            (mode == Mode::Upstream).then(|| PathBuf::from("/etc/enji-update-mirror/signing.key"))
        });
    let upstream_url = std::env::var("ENJI_MIRROR_UPSTREAM_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty());
    let public_key_hex = std::env::var("ENJI_MIRROR_PUBLIC_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let prewarm_max_bytes = std::env::var("ENJI_MIRROR_PREWARM_MAX_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(25 * 1024 * 1024);

    if mode == Mode::Downstream {
        if upstream_url.is_none() {
            return Err("downstream mode requires ENJI_MIRROR_UPSTREAM_URL".into());
        }
        if public_key_hex.is_none() {
            return Err("downstream mode requires ENJI_MIRROR_PUBLIC_KEY".into());
        }
    }

    Ok(Config {
        mode,
        listen,
        data_dir,
        poll_secs,
        github_repo,
        github_token,
        signing_key_file,
        upstream_url,
        public_key_hex,
        prewarm_max_bytes,
    })
}

fn load_signing_key(path: &Path) -> Result<SigningKey, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let bytes = hex::decode(raw.trim()).map_err(|e| format!("hex decode: {e}"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "signing key must be 32 bytes (64 hex chars)".to_string())?;
    Ok(SigningKey::from_bytes(&arr))
}

fn parse_verifying_key(hex_str: &str) -> Result<VerifyingKey, String> {
    let bytes = hex::decode(hex_str.trim()).map_err(|e| format!("hex decode: {e}"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "public key must be 32 bytes (64 hex chars)".to_string())?;
    VerifyingKey::from_bytes(&arr).map_err(|e| e.to_string())
}

fn verify_signature(vk: &VerifyingKey, payload: &[u8], sig_hex: &str) -> Result<(), String> {
    let bytes = hex::decode(sig_hex.trim()).map_err(|e| format!("bad signature hex: {e}"))?;
    let arr: [u8; 64] = bytes
        .try_into()
        .map_err(|_| "signature must be 64 bytes".to_string())?;
    let sig = Signature::from_bytes(&arr);
    vk.verify(payload, &sig)
        .map_err(|e| format!("signature verification failed: {e}"))
}

async fn load_cached_snapshot(
    data_dir: &Path,
    verifying_key: Option<&VerifyingKey>,
) -> Option<ActiveSnapshot> {
    let manifest_bytes = fs::read(data_dir.join("manifest.json")).await.ok()?;
    let sig_hex = fs::read_to_string(data_dir.join("manifest.json.sig"))
        .await
        .ok()?
        .trim()
        .to_string();
    if let Some(vk) = verifying_key
        && verify_signature(vk, &manifest_bytes, &sig_hex).is_err()
    {
        return None;
    }
    let manifest: UpdateManifest = serde_json::from_slice(&manifest_bytes).ok()?;
    let assets_by_name = manifest
        .assets
        .iter()
        .cloned()
        .map(|a| (a.name.clone(), a))
        .collect();
    Some(ActiveSnapshot {
        manifest,
        manifest_bytes,
        signature_hex: sig_hex,
        assets_by_name,
    })
}

async fn persist_snapshot(data_dir: &Path, manifest_bytes: &[u8], sig_hex: &str) -> Result<(), String> {
    let tmp_m = data_dir.join("manifest.json.tmp");
    let tmp_s = data_dir.join("manifest.json.sig.tmp");
    fs::write(&tmp_m, manifest_bytes)
        .await
        .map_err(|e| e.to_string())?;
    fs::write(&tmp_s, format!("{sig_hex}\n"))
        .await
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp_m, data_dir.join("manifest.json"))
        .await
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp_s, data_dir.join("manifest.json.sig"))
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn prune_old_releases(data_dir: &Path, keep_version: &str) {
    let releases_dir = data_dir.join("releases");
    let Ok(mut entries) = fs::read_dir(&releases_dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str != keep_version {
            let path = entry.path();
            if let Err(err) = fs::remove_dir_all(&path).await {
                eprintln!("failed to prune old release dir {}: {err}", path.display());
            } else {
                eprintln!("pruned old release cache: {name_str}");
            }
        }
    }
}

async fn upstream_sync_loop(
    state: Arc<AppState>,
    repo: String,
    token: Option<String>,
    signing_key: Arc<SigningKey>,
    interval: Duration,
) {
    let mut last_etag: Option<String> = None;
    let mut last_fingerprint: Option<String> = None;

    loop {
        match sync_upstream_once(
            &state,
            &repo,
            token.as_deref(),
            &signing_key,
            &mut last_etag,
            &mut last_fingerprint,
        )
        .await
        {
            Ok(updated) => {
                *state.last_sync_error.write().await = None;
                *state.last_sync_at.write().await = Some(Utc::now().to_rfc3339());
                if updated {
                    eprintln!("upstream sync committed new manifest");
                }
            }
            Err(err) => {
                eprintln!("upstream sync error: {err}");
                *state.last_sync_error.write().await = Some(err);
            }
        }
        tokio::time::sleep(interval).await;
    }
}

async fn sync_upstream_once(
    state: &AppState,
    repo: &str,
    token: Option<&str>,
    signing_key: &SigningKey,
    last_etag: &mut Option<String>,
    last_fingerprint: &mut Option<String>,
) -> Result<bool, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut req = state
        .http
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30));
    if let Some(tok) = token {
        req = req.bearer_auth(tok);
    }
    if let Some(etag) = last_etag.as_deref() {
        req = req.header("If-None-Match", etag);
    }

    let resp = req.send().await.map_err(|e| format!("github request: {e}"))?;
    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(false);
    }
    if !resp.status().is_success() {
        return Err(format!("github status {}", resp.status()));
    }
    if let Some(etag) = resp
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
    {
        *last_etag = Some(etag.to_string());
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("parse github release: {e}"))?;
    if release.draft || release.prerelease {
        return Ok(false);
    }

    let version = normalize_version(&release.tag_name);
    if version.is_empty() || !is_safe_segment(&version) {
        return Err(format!("invalid release tag: {}", release.tag_name));
    }

    let mut fp_parts: Vec<String> = release
        .assets
        .iter()
        .map(|a| format!("{}|{}|{}", a.name, a.size, a.updated_at))
        .collect();
    fp_parts.sort();
    let notes = release.body.unwrap_or_default().trim().to_string();
    let fingerprint = format!("{}|{}|{}", release.tag_name, notes.len(), fp_parts.join(";"));
    if last_fingerprint.as_deref() == Some(fingerprint.as_str())
        && state.snapshot.read().await.is_some()
    {
        return Ok(false);
    }

    let release_dir = state.data_dir.join("releases").join(&version);
    fs::create_dir_all(&release_dir)
        .await
        .map_err(|e| format!("mkdir {}: {e}", release_dir.display()))?;

    let mut manifest_assets = Vec::new();
    for asset in &release.assets {
        if !is_safe_segment(&asset.name) {
            continue;
        }
        let Some((platform, arch, flavor, kind)) = classify_asset(&asset.name) else {
            continue;
        };
        let dest = release_dir.join(&asset.name);
        let (size, sha256) = if let Ok(meta) = fs::metadata(&dest).await
            && meta.len() == asset.size
        {
            let hash = hash_file(&dest).await?;
            (meta.len(), hash)
        } else {
            eprintln!("upstream downloading {} ({} bytes)...", asset.name, asset.size);
            download_to_file(&state.http, &asset.browser_download_url, &dest, None).await?
        };

        manifest_assets.push(ManifestAsset {
            name: asset.name.clone(),
            platform,
            arch,
            flavor,
            kind,
            size,
            sha256,
            path: format!("v1/assets/{version}/{}", asset.name),
            github_url: asset.browser_download_url.clone(),
        });
    }

    manifest_assets.sort_by(|a, b| a.name.cmp(&b.name));
    if manifest_assets.is_empty() {
        return Err("release has no recognized installable assets".into());
    }

    let manifest = UpdateManifest {
        schema: SCHEMA_VERSION,
        app: "enji".into(),
        version: version.clone(),
        tag: release.tag_name,
        published_at: release.published_at.unwrap_or_default(),
        generated_at: Utc::now().to_rfc3339(),
        release_url: if release.html_url.is_empty() {
            format!("https://github.com/{repo}/releases/latest")
        } else {
            release.html_url
        },
        notes,
        assets: manifest_assets,
    };

    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("serialize manifest: {e}"))?;
    let sig = signing_key.sign(&manifest_bytes);
    let sig_hex = hex::encode(sig.to_bytes());

    persist_snapshot(&state.data_dir, &manifest_bytes, &sig_hex).await?;
    prune_old_releases(&state.data_dir, &version).await;

    let assets_by_name = manifest
        .assets
        .iter()
        .cloned()
        .map(|a| (a.name.clone(), a))
        .collect();
    *state.snapshot.write().await = Some(ActiveSnapshot {
        manifest,
        manifest_bytes,
        signature_hex: sig_hex,
        assets_by_name,
    });
    *last_fingerprint = Some(fingerprint);
    Ok(true)
}

async fn downstream_sync_loop(
    state: Arc<AppState>,
    upstream_url: String,
    prewarm_max_bytes: u64,
    interval: Duration,
) {
    loop {
        match sync_downstream_once(&state, &upstream_url, prewarm_max_bytes).await {
            Ok(updated) => {
                *state.last_sync_error.write().await = None;
                *state.last_sync_at.write().await = Some(Utc::now().to_rfc3339());
                if updated {
                    eprintln!("downstream sync committed verified manifest");
                }
            }
            Err(err) => {
                eprintln!("downstream sync error: {err}");
                *state.last_sync_error.write().await = Some(err);
            }
        }
        tokio::time::sleep(interval).await;
    }
}

async fn sync_downstream_once(
    state: &AppState,
    upstream_url: &str,
    prewarm_max_bytes: u64,
) -> Result<bool, String> {
    let manifest_url = format!("{upstream_url}/v1/manifest.json");
    let sig_url = format!("{upstream_url}/v1/manifest.json.sig");

    let resp = state
        .http
        .get(&manifest_url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("fetch upstream manifest: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("upstream manifest status {}", resp.status()));
    }
    let header_sig = resp
        .headers()
        .get("x-manifest-signature")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());
    let manifest_bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("read manifest body: {e}"))?
        .to_vec();

    let sig_hex = match header_sig {
        Some(sig) if !sig.is_empty() => sig,
        _ => {
            let sresp = state
                .http
                .get(&sig_url)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| format!("fetch upstream sig: {e}"))?;
            if !sresp.status().is_success() {
                return Err(format!("upstream sig status {}", sresp.status()));
            }
            sresp
                .text()
                .await
                .map_err(|e| format!("read sig: {e}"))?
                .trim()
                .to_string()
        }
    };

    let vk = state
        .verifying_key
        .as_ref()
        .ok_or_else(|| "missing verifying key".to_string())?;
    verify_signature(vk, &manifest_bytes, &sig_hex)?;

    let manifest: UpdateManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("parse verified manifest: {e}"))?;
    if !is_safe_segment(&manifest.version) {
        return Err(format!("unsafe manifest version: {}", manifest.version));
    }

    let same_manifest = state
        .snapshot
        .read()
        .await
        .as_ref()
        .is_some_and(|s| s.signature_hex == sig_hex && s.manifest_bytes == manifest_bytes);

    let release_dir = state.data_dir.join("releases").join(&manifest.version);
    fs::create_dir_all(&release_dir)
        .await
        .map_err(|e| format!("mkdir {}: {e}", release_dir.display()))?;

    if !same_manifest {
        persist_snapshot(&state.data_dir, &manifest_bytes, &sig_hex).await?;
        let assets_by_name = manifest
            .assets
            .iter()
            .cloned()
            .map(|a| (a.name.clone(), a))
            .collect();
        *state.snapshot.write().await = Some(ActiveSnapshot {
            manifest: manifest.clone(),
            manifest_bytes,
            signature_hex: sig_hex,
            assets_by_name,
        });
        prune_old_releases(&state.data_dir, &manifest.version).await;
    }

    // Pre-warm all compact packages (Windows/macOS/Android/iOS/Linux tar.xz & deb)
    // in background; large Linux AppImages are cached lazily on first request.
    for asset in &manifest.assets {
        if asset.size > prewarm_max_bytes || !is_safe_segment(&asset.name) {
            continue;
        }
        let dest = release_dir.join(&asset.name);
        if file_matches_size(&dest, asset.size).await {
            continue;
        }
        if let Err(err) = ensure_downstream_asset(state, &manifest.version, asset).await {
            eprintln!("prewarm {} failed: {err}", asset.name);
        }
    }

    Ok(!same_manifest)
}

async fn ensure_downstream_asset(
    state: &AppState,
    version: &str,
    asset: &ManifestAsset,
) -> Result<PathBuf, String> {
    let dest = state.data_dir.join("releases").join(version).join(&asset.name);
    if file_matches_size(&dest, asset.size).await {
        return Ok(dest);
    }

    let lock_key = format!("{version}/{}", asset.name);
    let file_lock = {
        let mut map = state.inflight.lock().await;
        map.entry(lock_key)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    };
    let _guard = file_lock.lock().await;

    if file_matches_size(&dest, asset.size).await {
        return Ok(dest);
    }

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }

    let mut sources = Vec::new();
    if let Some(upstream) = &state.upstream_url {
        sources.push(format!("{upstream}/{}", asset.path));
    }
    if !asset.github_url.is_empty() {
        sources.push(asset.github_url.clone());
    }

    let mut last_err = "no upstream source configured".to_string();
    for url in sources {
        eprintln!("downstream fetching {} from {url}", asset.name);
        match download_to_file(&state.http, &url, &dest, Some(&asset.sha256)).await {
            Ok((size, _)) if size == asset.size => return Ok(dest),
            Ok((size, _)) => {
                let _ = fs::remove_file(&dest).await;
                last_err = format!("size mismatch: got {size}, expected {}", asset.size);
            }
            Err(err) => {
                last_err = err;
            }
        }
    }
    Err(last_err)
}

async fn file_matches_size(path: &Path, expected_size: u64) -> bool {
    fs::metadata(path)
        .await
        .map(|m| m.is_file() && m.len() == expected_size)
        .unwrap_or(false)
}

async fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).await.map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    loop {
        let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn download_to_file(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
) -> Result<(u64, String), String> {
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .map_err(|e| format!("download {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("download {url} returned {}", resp.status()));
    }

    let tmp = dest.with_extension(format!("part.{}", std::process::id()));
    let mut file = File::create(&tmp).await.map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_file(&tmp).await;
                return Err(format!("stream read error: {e}"));
            }
        };
        if let Err(e) = file.write_all(&chunk).await {
            let _ = fs::remove_file(&tmp).await;
            return Err(format!("write error: {e}"));
        }
        hasher.update(&chunk);
        total += chunk.len() as u64;
    }

    if let Err(e) = file.flush().await {
        let _ = fs::remove_file(&tmp).await;
        return Err(format!("flush error: {e}"));
    }
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    if let Some(expected) = expected_sha256
        && !actual_sha.eq_ignore_ascii_case(expected)
    {
        let _ = fs::remove_file(&tmp).await;
        return Err(format!(
            "sha256 mismatch: got {actual_sha}, expected {expected}"
        ));
    }

    fs::rename(&tmp, dest).await.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename error: {e}")
    })?;
    Ok((total, actual_sha))
}

async fn handle_status(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let snap = state.snapshot.read().await.clone();
    let last_err = state.last_sync_error.read().await.clone();
    let last_sync = state.last_sync_at.read().await.clone();

    let (version, total_assets, cached_assets) = if let Some(s) = &snap {
        let mut cached = 0usize;
        let dir = state.data_dir.join("releases").join(&s.manifest.version);
        for a in &s.manifest.assets {
            if file_matches_size(&dir.join(&a.name), a.size).await {
                cached += 1;
            }
        }
        (
            Some(s.manifest.version.clone()),
            s.manifest.assets.len(),
            cached,
        )
    } else {
        (None, 0, 0)
    };

    let mut body = BTreeMap::new();
    body.insert("service", serde_json::json!("enji-update-mirror"));
    body.insert("mode", serde_json::json!(state.mode.as_str()));
    body.insert("ready", serde_json::json!(snap.is_some()));
    body.insert("version", serde_json::json!(version));
    body.insert("total_assets", serde_json::json!(total_assets));
    body.insert("cached_assets", serde_json::json!(cached_assets));
    body.insert("last_sync_at", serde_json::json!(last_sync));
    body.insert("last_sync_error", serde_json::json!(last_err));
    if let Some(vk) = state.verifying_key {
        body.insert("public_key", serde_json::json!(hex::encode(vk.to_bytes())));
    }
    Json(body)
}

async fn handle_manifest(State(state): State<Arc<AppState>>) -> Response {
    let Some(snap) = state.snapshot.read().await.clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "manifest not ready").into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60"),
    );
    if let Ok(sig) = HeaderValue::from_str(&snap.signature_hex) {
        headers.insert("x-manifest-signature", sig);
    }
    (StatusCode::OK, headers, snap.manifest_bytes).into_response()
}

async fn handle_manifest_sig(State(state): State<Arc<AppState>>) -> Response {
    let Some(snap) = state.snapshot.read().await.clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "manifest not ready").into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60"),
    );
    (StatusCode::OK, headers, format!("{}\n", snap.signature_hex)).into_response()
}

async fn handle_asset(
    State(state): State<Arc<AppState>>,
    AxumPath((version, filename)): AxumPath<(String, String)>,
    req_headers: HeaderMap,
) -> Response {
    if !is_safe_segment(&version) || !is_safe_segment(&filename) {
        return (StatusCode::BAD_REQUEST, "invalid path").into_response();
    }

    let Some(snap) = state.snapshot.read().await.clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "manifest not ready").into_response();
    };
    if snap.manifest.version != version {
        return (StatusCode::NOT_FOUND, "version not hosted").into_response();
    }
    let Some(asset) = snap.assets_by_name.get(&filename).cloned() else {
        return (StatusCode::NOT_FOUND, "asset not found").into_response();
    };

    let file_path = match state.mode {
        Mode::Upstream => state.data_dir.join("releases").join(&version).join(&filename),
        Mode::Downstream => match ensure_downstream_asset(&state, &version, &asset).await {
            Ok(p) => p,
            Err(err) => {
                eprintln!("on-demand fetch failed for {version}/{filename}: {err}");
                return (StatusCode::BAD_GATEWAY, "upstream fetch failed").into_response();
            }
        },
    };

    let mut file = match File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::NOT_FOUND, "asset file missing").into_response(),
    };
    let total_len = match file.metadata().await {
        Ok(m) => m.len(),
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "stat failed").into_response(),
    };

    let range_header = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());

    let (status, start, end) = if let Some(rh) = range_header {
        match parse_range(rh, total_len) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                let mut h = HeaderMap::new();
                if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total_len}")) {
                    h.insert(header::CONTENT_RANGE, v);
                }
                return (StatusCode::RANGE_NOT_SATISFIABLE, h, "range not satisfiable")
                    .into_response();
            }
        }
    } else {
        (StatusCode::OK, 0, total_len.saturating_sub(1))
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400, immutable"),
    );
    if let Ok(v) = HeaderValue::from_str(&content_len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", asset.sha256)) {
        headers.insert(header::ETAG, v);
    }
    if let Ok(v) = HeaderValue::from_str(&asset.sha256) {
        headers.insert("x-asset-sha256", v);
    }
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total_len}"))
    {
        headers.insert(header::CONTENT_RANGE, v);
    }

    let limited = file.take(content_len);
    let stream = futures_util::stream::unfold(
        (limited, vec![0u8; STREAM_CHUNK_BYTES]),
        |(mut reader, mut buf)| async move {
            match reader.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    let chunk = axum::body::Bytes::copy_from_slice(&buf[..n]);
                    Some((Ok::<_, std::io::Error>(chunk), (reader, buf)))
                }
                Err(err) => Some((Err(err), (reader, buf))),
            }
        },
    );

    (status, headers, Body::from_stream(stream)).into_response()
}

fn parse_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header_val.strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn normalize_version(tag: &str) -> String {
    let trimmed = tag.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.contains('/')
        && !s.contains('\\')
        && !s.contains("..")
        && !s.starts_with('.')
}

/// Classify Enji release asset filenames into (platform, arch, flavor, kind).
fn classify_asset(name: &str) -> Option<(String, String, String, String)> {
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
            "universal"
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
            "universal"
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

    Some((
        platform.to_string(),
        arch.to_string(),
        flavor.to_string(),
        kind.to_string(),
    ))
}

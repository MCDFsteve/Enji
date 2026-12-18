//! Public plugin market downloads backed by `aimes-plugin-mirror-client`.
//! Official `MCDFsteve/enji-plugins` URLs route through the unified mirror stack
//! (CN HTTP with Ed25519/SHA-256 → JP HTTPS → jsDelivr → GitHub Raw → public proxies),
//! while custom third-party URLs from `ENJI_PLUGIN_INDEX` fetch directly.

use super::Pack;
use aimes_plugin_mirror_client::{
    AppMirrorSpec, IndexFetchResult, ReqwestMirrorClient, StoreOrigin, TrustedFileHashes,
    validate_zip_package_bytes,
};
use reqwest::{Client, StatusCode};
use serde_json::Value;
use std::io::{Cursor, Read};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

const INDEX_LIMIT: usize = 1 << 20;
const PACKAGE_LIMIT: usize = 16 << 20;
const MANIFEST_LIMIT: u64 = 256 << 10;
const INDEX_TIMEOUT: Duration = Duration::from_secs(8);
const PACKAGE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
enum Resource<'a> {
    Index,
    Package(&'a Pack),
}

pub(crate) fn mirror_spec() -> AppMirrorSpec {
    AppMirrorSpec::enji()
}

pub(crate) fn default_origins() -> Vec<StoreOrigin> {
    let spec = mirror_spec();
    if cfg!(target_arch = "wasm32") {
        spec.default_web_origins()
    } else {
        spec.default_desktop_origins()
    }
}

fn trusted_files_store() -> &'static RwLock<TrustedFileHashes> {
    static STORE: OnceLock<RwLock<TrustedFileHashes>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(TrustedFileHashes::new()))
}

/// Snapshot of the latest Ed25519-verified file hash table from `v1/bootstrap.json`.
pub fn cached_trusted_files() -> TrustedFileHashes {
    trusted_files_store()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub(crate) fn update_trusted_files(files: TrustedFileHashes) {
    let mut guard = trusted_files_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    *guard = files;
}

fn has_suspicious_url_syntax(address: &str) -> bool {
    if address.trim() != address
        || address.chars().any(char::is_control)
        || address.contains(['?', '#', '\\'])
    {
        return true;
    }
    let Some(scheme_end) = address.find("://") else {
        return true;
    };
    let scheme = &address[..scheme_end];
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return true;
    }
    let after_scheme = &address[scheme_end + 3..];
    for (idx, _) in after_scheme.match_indices("//") {
        if !after_scheme[..idx].ends_with(':') {
            return true;
        }
    }
    false
}

/// Resolve an official `MCDFsteve/enji-plugins` URL (from any known mirror or raw origin)
/// into its normalized repository-relative path. Returns `None` for third-party URLs.
pub(crate) fn official_relative_path(address: &str) -> Option<String> {
    if has_suspicious_url_syntax(address) {
        return None;
    }
    mirror_spec().resolve_relative_path(address)
}

pub(crate) fn is_official_index(address: &str) -> bool {
    official_relative_path(address)
        .as_deref()
        .is_some_and(|rel| rel == "plugins.json")
}

fn resolve_effective_sha256<'a>(
    rel_path: &str,
    trusted: &'a TrustedFileHashes,
    explicit_sha256: Option<&'a str>,
) -> Result<Option<&'a str>, String> {
    let explicit = explicit_sha256.map(str::trim).filter(|s| !s.is_empty());
    let trusted_hash = trusted.lookup_sha256(rel_path);
    if let (Some(expected_trusted), Some(expected_explicit)) = (trusted_hash, explicit)
        && !expected_trusted.eq_ignore_ascii_case(expected_explicit)
    {
        return Err("插件索引与签名清单的 SHA-256 校验值不一致".into());
    }
    Ok(explicit.or(trusted_hash))
}

fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .user_agent("Enji-plugin-market")
        .connect_timeout(Duration::from_secs(4))
        .timeout(timeout)
        .pool_max_idle_per_host(2)
        .pool_idle_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.without_url().to_string())
}

fn index_client() -> Result<&'static Client, String> {
    static HTTP: OnceLock<Result<Client, String>> = OnceLock::new();
    HTTP.get_or_init(|| build_client(INDEX_TIMEOUT))
        .as_ref()
        .map_err(Clone::clone)
}

fn package_client() -> Result<&'static Client, String> {
    static HTTP: OnceLock<Result<Client, String>> = OnceLock::new();
    HTTP.get_or_init(|| build_client(PACKAGE_TIMEOUT))
        .as_ref()
        .map_err(Clone::clone)
}

async fn fetch_once(http: &Client, address: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut res = http
        .get(address)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if res.status() != StatusCode::OK {
        return Err(format!("HTTP {}", res.status()));
    }
    if res
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(';').next().is_some_and(|mime| {
                matches!(
                    mime.trim().to_ascii_lowercase().as_str(),
                    "text/html" | "application/xhtml+xml"
                )
            })
        })
    {
        return Err("服务器返回了 HTML 页面而不是资源".into());
    }
    if res.content_length().is_some_and(|len| len > limit as u64) {
        return Err("文件超过大小限制".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url().to_string())? {
        if chunk.len() > limit - bytes.len() {
            return Err("文件超过大小限制".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn validate(resource: Resource<'_>, bytes: &[u8]) -> Result<(), String> {
    match resource {
        Resource::Index => {
            let value: Value =
                serde_json::from_slice(bytes).map_err(|_| "插件索引不是有效 JSON".to_string())?;
            if !value.get("plugins").is_some_and(Value::is_array) {
                return Err("插件索引里没有 plugins 数组".into());
            }
            Ok(())
        }
        Resource::Package(expected) => {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
                .map_err(|_| "不是有效的 .enj 插件包".to_string())?;
            let pack = {
                let file = archive
                    .by_name("pack.json")
                    .map_err(|_| "插件包里没有 pack.json".to_string())?;
                let mut data = Vec::new();
                file.take(MANIFEST_LIMIT + 1)
                    .read_to_end(&mut data)
                    .map_err(|e| e.to_string())?;
                if data.len() as u64 > MANIFEST_LIMIT {
                    return Err("pack.json 太大".into());
                }
                let value: Value = serde_json::from_slice(&data)
                    .map_err(|e| format!("pack.json 不是有效的 JSON：{e}"))?;
                Pack::from_json(&value)?
            };
            pack.check_compatibility()?;
            if pack.id != expected.id
                || pack.version != expected.version
                || pack.permissions.len() != expected.permissions.len()
                || pack.permissions.iter().any(|p| !expected.has(p))
            {
                return Err("插件包的 id、version 或 permissions 与商店声明不符".into());
            }
            let main = archive
                .by_name(&pack.main)
                .map_err(|_| format!("插件包里没有脚本 {}", pack.main))?;
            let mut script = String::new();
            main.take(PACKAGE_LIMIT as u64)
                .read_to_string(&mut script)
                .map_err(|e| format!("插件脚本不是可读的 UTF-8 文本：{e}"))?;
            Ok(())
        }
    }
}

pub async fn read_index(address: &str) -> Result<String, String> {
    let http = index_client()?;
    if is_official_index(address) {
        let mirror = ReqwestMirrorClient::new(mirror_spec(), http.clone());
        let origins = default_origins();
        return match mirror.fetch_index(&origins, None).await {
            Ok(IndexFetchResult::Loaded(loaded)) => {
                if loaded.index_json.len() > INDEX_LIMIT {
                    return Err("插件索引读取失败（文件超过大小限制）".into());
                }
                validate(Resource::Index, loaded.index_json.as_bytes())
                    .map_err(|e| format!("插件索引读取失败（{e}）"))?;
                update_trusted_files(loaded.files);
                Ok(loaded.index_json)
            }
            Ok(IndexFetchResult::NotModified { .. }) => {
                Err("插件索引读取失败（意外收到 304 Not Modified）".into())
            }
            Err(err) => Err(format!("插件索引读取失败（{err}）")),
        };
    }

    let bytes = fetch_once(http, address, INDEX_LIMIT)
        .await
        .map_err(|e| format!("插件索引读取失败（原站：{e}）"))?;
    if bytes.len() > INDEX_LIMIT {
        return Err("插件索引读取失败（原站：文件超过大小限制）".into());
    }
    validate(Resource::Index, &bytes).map_err(|e| format!("插件索引读取失败（原站：{e}）"))?;
    String::from_utf8(bytes).map_err(|_| "插件索引不是有效的 UTF-8 文本".into())
}

pub async fn read_package(
    address: &str,
    expected: &Pack,
    explicit_sha256: Option<&str>,
) -> Result<Vec<u8>, String> {
    expected.check_compatibility()?;
    let explicit_sha256 = explicit_sha256.map(str::trim).filter(|s| !s.is_empty());
    let http = package_client()?;

    if let Some(rel_path) = official_relative_path(address) {
        let trusted = cached_trusted_files();
        let effective_sha256 = resolve_effective_sha256(&rel_path, &trusted, explicit_sha256)
            .map_err(|e| format!("插件包读取失败（{e}）"))?;

        let mirror = ReqwestMirrorClient::new(mirror_spec(), http.clone());
        let origins = default_origins();
        let bytes = mirror
            .fetch_asset(
                &origins,
                &rel_path,
                Some(&trusted),
                explicit_sha256,
                PACKAGE_LIMIT,
            )
            .await
            .map_err(|e| format!("插件包读取失败（{e}）"))?;

        validate_zip_package_bytes(&bytes, effective_sha256)
            .map_err(|e| format!("插件包读取失败（{e}）"))?;
        validate(Resource::Package(expected), &bytes)
            .map_err(|e| format!("插件包读取失败（{e}）"))?;
        return Ok(bytes);
    }

    let bytes = fetch_once(http, address, PACKAGE_LIMIT)
        .await
        .map_err(|e| format!("插件包读取失败（原站：{e}）"))?;
    if bytes.len() > PACKAGE_LIMIT {
        return Err("插件包读取失败（原站：文件超过大小限制）".into());
    }
    validate_zip_package_bytes(&bytes, explicit_sha256)
        .map_err(|e| format!("插件包读取失败（原站：{e}）"))?;
    validate(Resource::Package(expected), &bytes)
        .map_err(|e| format!("插件包读取失败（原站：{e}）"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aimes_plugin_mirror_client::{BootstrapFileEntry, sha256_hex};
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn pack_zip(id: &str, version: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("pack.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        write!(
            zip,
            r#"{{"id":"{id}","name":"Test","version":"{version}","main":"main.js"}}"#
        )
        .unwrap();
        zip.start_file("main.js", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"console.log('ok');").unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn spawn_http_server(routes: Vec<(String, String, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let Ok(mut stream_write) = stream.try_clone() else {
                    continue;
                };
                let mut reader = BufReader::new(stream);
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n"
                    {
                        break;
                    }
                }
                if let Some((_, content_type, body)) = routes.iter().find(|(p, _, _)| p == &path) {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream_write.write_all(header.as_bytes());
                    let _ = stream_write.write_all(body);
                } else {
                    let _ = stream_write.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn only_official_repository_urls_resolve_to_mirror_paths() {
        assert_eq!(
            official_relative_path(crate::plugins::INDEX).as_deref(),
            Some("plugins.json")
        );
        assert!(is_official_index(crate::plugins::INDEX));
        assert!(is_official_index(
            "http://43.142.85.190/plugins/enji/plugins.json"
        ));
        assert!(is_official_index(
            "https://plugins.aimes-soft.com/enji/plugins.json"
        ));

        for (url, expected_rel) in [
            (
                "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/dist/a-1.0.0.enj",
                "dist/a-1.0.0.enj",
            ),
            (
                "http://43.142.85.190/plugins/enji/dist/a-1.0.0.enj",
                "dist/a-1.0.0.enj",
            ),
            (
                "https://plugins.aimes-soft.com/enji/dist/a-1.0.0.enj",
                "dist/a-1.0.0.enj",
            ),
            (
                "https://cdn.jsdelivr.net/gh/MCDFsteve/enji-plugins@main/dist/a-1.0.0.enj",
                "dist/a-1.0.0.enj",
            ),
            (
                "https://ghfast.top/https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/dist/a-1.0.0.enj",
                "dist/a-1.0.0.enj",
            ),
        ] {
            assert_eq!(
                official_relative_path(url).as_deref(),
                Some(expected_rel),
                "{url}"
            );
            assert!(!is_official_index(url), "{url}");
        }

        for url in [
            "http://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/plugins.json",
            "https://raw.githubusercontent.com.evil/MCDFsteve/enji-plugins/main/plugins.json",
            "https://user:secret@raw.githubusercontent.com/MCDFsteve/enji-plugins/main/plugins.json",
            "https://raw.githubusercontent.com:443/MCDFsteve/enji-plugins/main/plugins.json",
            "https://raw.githubusercontent.com/Other/enji-plugins/main/plugins.json",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins_extra/main/plugins.json",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/../plugins.json",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/%2e%2e/plugins.json",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main//plugins.json",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/plugins.json?token=1",
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/plugins.json#frag",
            "https://example.com/plugins.json",
            "dist/a-1.0.0.enj",
        ] {
            assert!(official_relative_path(url).is_none(), "{url}");
            assert!(!is_official_index(url), "{url}");
        }

        // Another JSON file in the official repo should not be confused with `plugins.json`.
        assert!(!is_official_index(
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/beta-plugins.json"
        ));
    }

    #[test]
    fn default_origin_order_matches_cn_jp_jsdelivr_raw_proxies() {
        let origins = mirror_spec().default_desktop_origins();
        assert!(origins.len() >= 7);
        assert_eq!(origins[0].base_url, "http://43.142.85.190/plugins/enji/");
        assert!(origins[0].supports_bootstrap);
        assert_eq!(origins[1].base_url, "https://plugins.aimes-soft.com/enji/");
        assert!(origins[1].supports_bootstrap);
        assert_eq!(
            origins[2].base_url,
            "https://cdn.jsdelivr.net/gh/MCDFsteve/enji-plugins@main/"
        );
        assert!(!origins[2].supports_bootstrap);
        assert_eq!(
            origins[3].base_url,
            "https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/"
        );
        assert!(!origins[3].supports_bootstrap);
        assert_eq!(
            origins[4].base_url,
            "https://ghfast.top/https://raw.githubusercontent.com/MCDFsteve/enji-plugins/main/"
        );
        assert!(!origins[4].supports_bootstrap);
    }

    #[test]
    fn plaintext_http_package_requires_trusted_sha256_gate() {
        // Use a dedicated app_id so sticky origin state from other tests cannot interfere.
        let spec = AppMirrorSpec::new("enji-test-gate", "MCDFsteve", "enji-plugins", "main");
        let origins = spec.default_desktop_origins();
        let rel = "dist/enji.cover_pulse-1.1.0.enj";

        let https_only = spec.asset_candidates_for_origins(&origins, rel, false);
        assert!(!https_only.is_empty());
        assert!(
            https_only.iter().all(|u| u.starts_with("https://")),
            "expected no plaintext HTTP URLs without sha256: {https_only:?}"
        );
        assert_eq!(
            https_only[0],
            "https://plugins.aimes-soft.com/enji-test-gate/dist/enji.cover_pulse-1.1.0.enj"
        );

        let with_http = spec.asset_candidates_for_origins(&origins, rel, true);
        assert_eq!(
            with_http[0],
            "http://43.142.85.190/plugins/enji-test-gate/dist/enji.cover_pulse-1.1.0.enj"
        );
        assert_eq!(
            with_http[1],
            "https://plugins.aimes-soft.com/enji-test-gate/dist/enji.cover_pulse-1.1.0.enj"
        );
    }

    #[test]
    fn effective_sha256_prefers_trusted_and_rejects_mismatch() {
        let hash_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let hash_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let mut map = BTreeMap::new();
        map.insert(
            "dist/demo-1.0.0.enj".to_string(),
            BootstrapFileEntry {
                size: 123,
                sha256: hash_a.to_string(),
            },
        );
        let trusted = TrustedFileHashes::from_map(map);

        assert_eq!(
            resolve_effective_sha256("dist/demo-1.0.0.enj", &trusted, None).unwrap(),
            Some(hash_a)
        );
        assert_eq!(
            resolve_effective_sha256("dist/demo-1.0.0.enj", &trusted, Some(&hash_a.to_uppercase()))
                .unwrap()
                .map(|s| s.to_ascii_lowercase()),
            Some(hash_a.to_string())
        );
        assert!(resolve_effective_sha256("dist/demo-1.0.0.enj", &trusted, Some(hash_b)).is_err());
        assert_eq!(
            resolve_effective_sha256("dist/other-1.0.0.enj", &trusted, Some(hash_b)).unwrap(),
            Some(hash_b)
        );
        assert_eq!(
            resolve_effective_sha256("dist/other-1.0.0.enj", &trusted, None).unwrap(),
            None
        );
    }

    #[test]
    fn double_insurance_package_validation_checks_sha256_and_manifest() {
        let expected = Pack::from_json(&serde_json::json!({
            "id": "enji.cover_pulse",
            "name": "Test",
            "version": "1.1.0",
        }))
        .unwrap();
        let valid_zip = pack_zip("enji.cover_pulse", "1.1.0");
        let valid_sha = sha256_hex(&valid_zip);
        let wrong_zip = pack_zip("enji.other", "1.1.0");
        let wrong_sha = sha256_hex(&wrong_zip);

        assert!(validate_zip_package_bytes(&valid_zip, Some(&valid_sha)).is_ok());
        assert!(validate(Resource::Package(&expected), &valid_zip).is_ok());

        // Right manifest, wrong SHA-256 -> rejected.
        assert!(validate_zip_package_bytes(&valid_zip, Some(&wrong_sha)).is_err());
        // Right SHA-256, mismatched pack.json id -> still rejected by double-insurance check.
        assert!(validate_zip_package_bytes(&wrong_zip, Some(&wrong_sha)).is_ok());
        assert!(validate(Resource::Package(&expected), &wrong_zip).is_err());
        // HTML / non-zip -> rejected.
        assert!(validate_zip_package_bytes(b"<html>error</html>", None).is_err());
    }

    #[test]
    fn custom_third_party_index_and_package_direct_fetch_works() {
        let valid_zip = pack_zip("custom.demo", "1.0.0");
        let valid_sha = sha256_hex(&valid_zip);
        let wrong_zip = pack_zip("custom.other", "1.0.0");
        let index_json = serde_json::json!({
            "plugins": [{
                "id": "custom.demo",
                "name": "Demo",
                "version": "1.0.0",
                "package": "dist/custom.demo-1.0.0.enj",
                "sha256": valid_sha,
            }]
        })
        .to_string();

        let base = spawn_http_server(vec![
            (
                "/custom/plugins.json".into(),
                "application/json".into(),
                index_json.into_bytes(),
            ),
            (
                "/custom/dist/custom.demo-1.0.0.enj".into(),
                "application/octet-stream".into(),
                valid_zip.clone(),
            ),
            (
                "/custom/dist/wrong.enj".into(),
                "application/octet-stream".into(),
                wrong_zip,
            ),
        ]);
        let index_url = format!("{base}/custom/plugins.json");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let text = read_index(&index_url).await.unwrap();
            let items = crate::plugins::listings(&index_url, &text);
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].sha256.as_deref(), Some(valid_sha.as_str()));

            let downloaded = read_package(
                &items[0].package,
                &items[0].pack,
                items[0].sha256.as_deref(),
            )
            .await
            .unwrap();
            assert_eq!(downloaded, valid_zip);

            // Tampered SHA-256 on custom package must fail.
            assert!(
                read_package(
                    &items[0].package,
                    &items[0].pack,
                    Some("0000000000000000000000000000000000000000000000000000000000000000"),
                )
                .await
                .is_err()
            );

            // Mismatched pack.json on custom package must fail even without sha256.
            assert!(
                read_package(
                    &format!("{base}/custom/dist/wrong.enj"),
                    &items[0].pack,
                    None,
                )
                .await
                .is_err()
            );
        });
    }

    #[test]
    fn reqwest_mirror_client_enforces_http_signature_and_sha256_gates() {
        let expected = Pack::from_json(&serde_json::json!({
            "id": "enji.cover_pulse",
            "name": "Test",
            "version": "1.1.0",
        }))
        .unwrap();
        let valid_zip = pack_zip("enji.cover_pulse", "1.1.0");
        let valid_sha = sha256_hex(&valid_zip);
        let tampered_zip = pack_zip("enji.cover_pulse", "1.1.0");
        let mut tampered_bytes = tampered_zip.clone();
        tampered_bytes.push(0);

        let base = spawn_http_server(vec![
            (
                "/enji/v1/bootstrap.json".into(),
                "application/json".into(),
                br#"{"version":1,"app":"enji-test-loopback","revision":"r1","synced_at":"2026-01-01T00:00:00Z","index":{"plugins":[]},"icons":{},"files":{}}"#.to_vec(),
            ),
            (
                "/enji/plugins.json".into(),
                "application/json".into(),
                br#"{"plugins":[]}"#.to_vec(),
            ),
            (
                "/enji/dist/enji.cover_pulse-1.1.0.enj".into(),
                "application/octet-stream".into(),
                valid_zip.clone(),
            ),
            (
                "/enji/dist/tampered.enj".into(),
                "application/octet-stream".into(),
                tampered_bytes,
            ),
        ]);

        let spec = AppMirrorSpec::new("enji-test-loopback", "MCDFsteve", "enji-plugins", "main");
        let origins = vec![StoreOrigin::new(format!("{base}/enji/"), true)];

        let mut trusted_map = BTreeMap::new();
        trusted_map.insert(
            "dist/enji.cover_pulse-1.1.0.enj".to_string(),
            BootstrapFileEntry {
                size: valid_zip.len() as u64,
                sha256: valid_sha.clone(),
            },
        );
        trusted_map.insert(
            "dist/tampered.enj".to_string(),
            BootstrapFileEntry {
                size: valid_zip.len() as u64,
                sha256: valid_sha,
            },
        );
        let trusted = TrustedFileHashes::from_map(trusted_map);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mirror = ReqwestMirrorClient::new(spec, package_client().unwrap().clone());

            // Unsigned plaintext HTTP bootstrap/index must be rejected.
            let index_err = mirror.fetch_index(&origins, None).await.unwrap_err();
            assert!(
                index_err.contains("Ed25519"),
                "expected missing Ed25519 rejection, got: {index_err}"
            );

            // Without trusted SHA-256, plaintext HTTP asset origin must be refused.
            let no_hash_err = mirror
                .fetch_asset(
                    &origins,
                    "dist/enji.cover_pulse-1.1.0.enj",
                    None,
                    None,
                    PACKAGE_LIMIT,
                )
                .await
                .unwrap_err();
            assert!(
                no_hash_err.contains("allow_http=false"),
                "expected allow_http=false rejection, got: {no_hash_err}"
            );

            // With trusted SHA-256, plaintext HTTP asset downloads and passes double validation.
            let downloaded = mirror
                .fetch_asset(
                    &origins,
                    "dist/enji.cover_pulse-1.1.0.enj",
                    Some(&trusted),
                    None,
                    PACKAGE_LIMIT,
                )
                .await
                .unwrap();
            assert_eq!(downloaded, valid_zip);
            assert!(validate(Resource::Package(&expected), &downloaded).is_ok());

            // With trusted SHA-256, tampered bytes over plaintext HTTP must fail SHA-256 check.
            let tampered_err = mirror
                .fetch_asset(
                    &origins,
                    "dist/tampered.enj",
                    Some(&trusted),
                    None,
                    PACKAGE_LIMIT,
                )
                .await
                .unwrap_err();
            assert!(
                tampered_err.contains("SHA-256 mismatch"),
                "expected SHA-256 mismatch, got: {tampered_err}"
            );
        });
    }
}

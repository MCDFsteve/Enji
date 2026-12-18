//! Multi-account persistence (`accounts.json`) and direct NOS image upload
//! (skipping `/upload/img/op` so animated WebP / GIF avatars and playlist covers
//! stay animated without server-side static cropping).

use crate::{convert, store};
use enji_protocol::enji::SavedAccount;
use ncm_api_rs::{ApiClient, CryptoType, RequestOption};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

/// Maximum accepted image size for avatar / playlist cover uploads (5 MiB).
pub(super) const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const DEFAULT_NOS_UPLOAD_HOST: &str = "https://nosup-hz1.127.net";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StoredAccount {
    pub uid: i64,
    pub nickname: String,
    /// Raw `avatarUrl` from NetEase (without `?param=...`).
    pub avatar: String,
    pub cookie: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct AccountVault {
    pub active_uid: i64,
    pub accounts: Vec<StoredAccount>,
}

impl AccountVault {
    fn path() -> PathBuf {
        store::dir().join("accounts.json")
    }

    pub(super) fn load() -> Self {
        let Ok(text) = fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        Self::from_json(&value)
    }

    pub(super) fn from_json(value: &Value) -> Self {
        let active_uid = value["active_uid"].as_i64().unwrap_or(0);
        let mut accounts = Vec::new();
        if let Some(items) = value["accounts"].as_array() {
            for item in items {
                let uid = item["uid"].as_i64().unwrap_or(0);
                let cookie = item["cookie"].as_str().unwrap_or("").trim().to_string();
                if uid <= 0 || cookie.is_empty() {
                    continue;
                }
                if accounts.iter().any(|existing: &StoredAccount| existing.uid == uid) {
                    continue;
                }
                accounts.push(StoredAccount {
                    uid,
                    nickname: item["nickname"].as_str().unwrap_or("").to_string(),
                    avatar: item["avatar"].as_str().unwrap_or("").to_string(),
                    cookie,
                });
            }
        }
        let resolved_active = if active_uid > 0 && accounts.iter().any(|a| a.uid == active_uid) {
            active_uid
        } else {
            accounts.first().map_or(0, |a| a.uid)
        };
        Self {
            active_uid: resolved_active,
            accounts,
        }
    }

    pub(super) fn to_json(&self) -> Value {
        let items: Vec<Value> = self
            .accounts
            .iter()
            .map(|acc| {
                json!({
                    "uid": acc.uid,
                    "nickname": acc.nickname,
                    "avatar": acc.avatar,
                    "cookie": acc.cookie,
                })
            })
            .collect();
        json!({
            "active_uid": self.active_uid,
            "accounts": items,
        })
    }

    /// Persist atomically to `accounts.json` with `0o600` permissions on Unix.
    pub(super) fn save(&self) -> std::io::Result<()> {
        let dir = store::dir();
        fs::create_dir_all(&dir)?;
        let path = Self::path();
        let tmp = dir.join("accounts.json.tmp");
        let payload = self.to_json().to_string();
        fs::write(&tmp, payload)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&tmp, &path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub(super) fn upsert(
        &mut self,
        uid: i64,
        nickname: String,
        avatar: String,
        cookie: String,
        activate: bool,
    ) -> bool {
        if uid <= 0 {
            return false;
        }
        let mut changed = false;
        if let Some(existing) = self.accounts.iter_mut().find(|a| a.uid == uid) {
            if !nickname.is_empty() && existing.nickname != nickname {
                existing.nickname = nickname;
                changed = true;
            }
            if !avatar.is_empty() && existing.avatar != avatar {
                existing.avatar = avatar;
                changed = true;
            }
            if !cookie.is_empty() && existing.cookie != cookie {
                existing.cookie = cookie;
                changed = true;
            }
        } else if !cookie.is_empty() {
            self.accounts.push(StoredAccount {
                uid,
                nickname,
                avatar,
                cookie,
            });
            changed = true;
        } else {
            return false;
        }
        if (activate || self.active_uid == 0) && self.active_uid != uid {
            self.active_uid = uid;
            changed = true;
        }
        changed
    }

    pub(super) fn update_profile_meta(
        &mut self,
        uid: i64,
        nickname: Option<&str>,
        avatar: Option<&str>,
    ) -> bool {
        let Some(existing) = self.accounts.iter_mut().find(|a| a.uid == uid) else {
            return false;
        };
        let mut changed = false;
        if let Some(name) = nickname {
            if !name.is_empty() && existing.nickname != name {
                existing.nickname = name.to_string();
                changed = true;
            }
        }
        if let Some(url) = avatar {
            if !url.is_empty() && existing.avatar != url {
                existing.avatar = url.to_string();
                changed = true;
            }
        }
        changed
    }

    pub(super) fn set_active(&mut self, uid: i64) -> Option<&StoredAccount> {
        let idx = self.accounts.iter().position(|a| a.uid == uid)?;
        self.active_uid = uid;
        self.accounts.get(idx)
    }

    pub(super) fn active(&self) -> Option<&StoredAccount> {
        self.accounts
            .iter()
            .find(|a| a.uid == self.active_uid)
            .or_else(|| self.accounts.first())
    }

    /// Remove `uid`. If it was the active account, automatically promotes the
    /// first remaining account and returns it (or `None` if no accounts remain).
    pub(super) fn remove(&mut self, uid: i64) -> Option<StoredAccount> {
        let was_active = self.active_uid == uid;
        self.accounts.retain(|a| a.uid != uid);
        if was_active {
            let next = self.accounts.first().cloned();
            self.active_uid = next.as_ref().map_or(0, |a| a.uid);
            next
        } else {
            None
        }
    }

    pub(super) fn to_protocol(&self, current_uid: i64) -> Vec<SavedAccount> {
        let active = if current_uid > 0 {
            current_uid
        } else {
            self.active_uid
        };
        self.accounts
            .iter()
            .map(|acc| SavedAccount {
                uid: acc.uid,
                nickname: acc.nickname.clone(),
                avatar: convert::cover(&acc.avatar, 160),
                active: acc.uid == active,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ImageMeta {
    pub mime: &'static str,
    #[allow(dead_code)]
    pub ext: &'static str,
    pub animated: bool,
}

pub(super) struct UploadedImage {
    pub doc_id: String,
    pub animated: bool,
}

/// Read a picked image from a `file://`, Android `content://` SAF URI, or plain path.
pub(super) fn read_image_bytes(url: &str) -> Result<Vec<u8>, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("未选择图片文件".into());
    }
    let bytes = match bern::files::read(trimmed) {
        Ok(bytes) => bytes,
        Err(err) if err.code == "invalid_url" => {
            fs::read(trimmed).map_err(|io| format!("读取图片文件失败：{io}"))?
        }
        Err(err) => return Err(format!("读取图片文件失败：{}", err.message)),
    };
    if bytes.is_empty() {
        return Err("图片文件为空".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("图片大小不能超过 5 MB".into());
    }
    Ok(bytes)
}

/// Validate image size and magic bytes, and detect whether WebP/GIF is animated.
pub(super) fn inspect_image(bytes: &[u8]) -> Result<ImageMeta, String> {
    if bytes.is_empty() {
        return Err("图片文件为空".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("图片大小不能超过 5 MB".into());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let animated = count_webp_anmf(bytes) > 1;
        return Ok(ImageMeta {
            mime: "image/webp",
            ext: "webp",
            animated,
        });
    }
    if bytes.len() >= 14 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let animated = count_gif_frames(bytes) >= 2;
        return Ok(ImageMeta {
            mime: "image/gif",
            ext: "gif",
            animated,
        });
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1A\n" {
        return Ok(ImageMeta {
            mime: "image/png",
            ext: "png",
            animated: false,
        });
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Ok(ImageMeta {
            mime: "image/jpeg",
            ext: "jpg",
            animated: false,
        });
    }
    Err("仅支持 WebP、GIF、PNG 或 JPEG 图片".into())
}

fn count_webp_anmf(bytes: &[u8]) -> usize {
    let mut pos = 12usize;
    let mut anmf_count = 0usize;
    while pos + 8 <= bytes.len() {
        let fourcc = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        if fourcc == b"ANMF" {
            anmf_count += 1;
            if anmf_count > 1 {
                return anmf_count;
            }
        }
        let padded = chunk_size.saturating_add(chunk_size & 1);
        let Some(next) = pos.checked_add(8).and_then(|p| p.checked_add(padded)) else {
            break;
        };
        pos = next;
    }
    anmf_count
}

fn skip_gif_sub_blocks(bytes: &[u8], mut pos: usize) -> Option<usize> {
    while pos < bytes.len() {
        let size = bytes[pos] as usize;
        pos += 1;
        if size == 0 {
            return Some(pos);
        }
        pos = pos.checked_add(size)?;
    }
    None
}

fn count_gif_frames(bytes: &[u8]) -> usize {
    if bytes.len() < 13 {
        return 0;
    }
    let packed = bytes[10];
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        let table_bytes = 3usize << ((packed & 0x07) + 1);
        pos = pos.saturating_add(table_bytes);
    }
    let mut frames = 0usize;
    while pos < bytes.len() {
        match bytes[pos] {
            0x2C => {
                // Image Descriptor (10 bytes total including separator 0x2C).
                frames += 1;
                if frames >= 2 {
                    return frames;
                }
                if pos + 10 > bytes.len() {
                    break;
                }
                let local_packed = bytes[pos + 9];
                pos += 10;
                if local_packed & 0x80 != 0 {
                    let local_table = 3usize << ((local_packed & 0x07) + 1);
                    pos = pos.saturating_add(local_table);
                }
                // LZW minimum code size byte + sub-blocks.
                if pos >= bytes.len() {
                    break;
                }
                pos += 1;
                let Some(next) = skip_gif_sub_blocks(bytes, pos) else {
                    break;
                };
                pos = next;
            }
            0x21 => {
                // Extension introducer + label byte + sub-blocks.
                if pos + 2 > bytes.len() {
                    break;
                }
                pos += 2;
                let Some(next) = skip_gif_sub_blocks(bytes, pos) else {
                    break;
                };
                pos = next;
            }
            0x3B => break,
            _ => break,
        }
    }
    frames
}

pub(super) fn api_error(body: &Value, fallback: &str) -> String {
    body["message"]
        .as_str()
        .or_else(|| body["msg"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn json_id_to_string(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(n) = value.as_i64() {
        return Some(n.to_string());
    }
    if let Some(n) = value.as_u64() {
        return Some(n.to_string());
    }
    None
}

/// Upload an image directly to NetEase NOS (`yyimgs`), intentionally skipping
/// `/upload/img/op` so animated WebP / GIF frames are preserved intact.
pub(super) async fn upload_image_direct(
    client: &ApiClient,
    http: &reqwest::Client,
    bytes: Vec<u8>,
) -> Result<UploadedImage, String> {
    let meta = inspect_image(&bytes)?;

    // Step 1: Allocate NOS upload token.
    let alloc = client
        .request(
            "/api/nos/token/alloc",
            json!({
                "bucket": "yyimgs",
                "ext": "jpg",
                "filename": "cover.jpg",
                "local": false,
                "nos_product": 0,
                "return_body": "{\"code\":200,\"size\":\"$(ObjectSize)\"}",
                "type": "image",
            }),
            RequestOption {
                crypto: CryptoType::Weapi,
                ..RequestOption::default()
            },
        )
        .await
        .map_err(|e| format!("申请图片上传凭证失败：{e}"))?;

    let result = &alloc.body["result"];
    let bucket = result["bucket"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("yyimgs");
    let object_key = result["objectKey"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| api_error(&alloc.body, "未获取到图片上传路径"))?;
    let token = result["token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| api_error(&alloc.body, "未获取到图片上传凭证"))?;
    let doc_id = json_id_to_string(&result["docId"])
        .ok_or_else(|| api_error(&alloc.body, "未获取到图片编号"))?;

    // Step 2: Query NOS LBS for the nearest upload host (prefer HTTPS).
    let lbs_url = format!("https://wanproxy.127.net/lbs?version=1.0&bucketname={bucket}");
    let upload_host = match http.get(&lbs_url).send().await {
        Ok(resp) if resp.status().is_success() => resp
            .text()
            .await
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|val| {
                val["upload"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
                    .map(|s| {
                        let upgraded = s.strip_prefix("http://").map_or_else(
                            || s.to_string(),
                            |rest| format!("https://{rest}"),
                        );
                        upgraded.trim_end_matches('/').to_string()
                    })
            })
            .unwrap_or_else(|| DEFAULT_NOS_UPLOAD_HOST.to_string()),
        _ => DEFAULT_NOS_UPLOAD_HOST.to_string(),
    };

    // Step 3: Upload raw image bytes directly to NOS without calling `/upload/img/op`.
    let clean_key = object_key.trim_start_matches('/');
    let upload_url = format!("{upload_host}/{bucket}/{clean_key}?offset=0&complete=true&version=1.0");
    let resp = http
        .post(&upload_url)
        .header("x-nos-token", token)
        .header("Content-Type", meta.mime)
        .body(bytes)
        .send()
        .await
        .map_err(|e| format!("上传图片失败：{e}"))?;

    if !resp.status().is_success() {
        return Err(format!("上传图片失败（HTTP {}）", resp.status().as_u16()));
    }

    Ok(UploadedImage {
        doc_id,
        animated: meta.animated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_webp(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(b"WEBP");
        for (fourcc, payload) in chunks {
            body.extend_from_slice(*fourcc);
            body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            body.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    fn make_gif(frames: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        // Logical Screen Descriptor: 2x2, no global color table.
        out.extend_from_slice(&[2, 0, 2, 0, 0x00, 0x00, 0x00]);
        for _ in 0..frames {
            // Image Descriptor (10 bytes): 0x2C + x/y/w/h + packed=0
            out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00]);
            // LZW minimum code size + 1-byte sub-block + terminator
            out.extend_from_slice(&[0x02, 0x01, 0x44, 0x00]);
        }
        out.push(0x3B);
        out
    }

    #[test]
    fn vault_roundtrip_switch_and_remove_fallback() {
        let mut vault = AccountVault::default();
        vault.upsert(
            101,
            "Alice".into(),
            "https://p1.music.126.net/a.jpg".into(),
            "MUSIC_U=aaa".into(),
            true,
        );
        vault.upsert(
            202,
            "Bob".into(),
            "https://p1.music.126.net/b.jpg".into(),
            "MUSIC_U=bbb".into(),
            false,
        );
        assert_eq!(vault.active_uid, 101);
        assert_eq!(vault.accounts.len(), 2);

        // Roundtrip JSON.
        let encoded = vault.to_json();
        let mut decoded = AccountVault::from_json(&encoded);
        assert_eq!(decoded, vault);

        // Switch active account.
        let active = decoded.set_active(202).expect("account 202 exists");
        assert_eq!(active.nickname, "Bob");
        assert_eq!(decoded.active_uid, 202);

        // Upsert existing updates metadata without duplicating.
        decoded.upsert(
            202,
            "Bob New".into(),
            String::new(),
            "MUSIC_U=bbb2".into(),
            true,
        );
        assert_eq!(decoded.accounts.len(), 2);
        assert_eq!(decoded.active().unwrap().nickname, "Bob New");
        assert_eq!(decoded.active().unwrap().avatar, "https://p1.music.126.net/b.jpg");
        assert_eq!(decoded.active().unwrap().cookie, "MUSIC_U=bbb2");

        // Removing active account falls back to first remaining account.
        let fallback = decoded.remove(202).expect("should fall back to 101");
        assert_eq!(fallback.uid, 101);
        assert_eq!(decoded.active_uid, 101);
        assert_eq!(decoded.accounts.len(), 1);

        // Removing last account leaves vault empty.
        let none = decoded.remove(101);
        assert!(none.is_none());
        assert_eq!(decoded.active_uid, 0);
        assert!(decoded.accounts.is_empty());
    }

    #[test]
    fn inspect_image_detects_animated_webp() {
        let bytes = make_webp(&[
            (b"VP8X", &[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            (b"ANMF", &[1, 2, 3]),
            (b"ANMF", &[4, 5, 6, 7]),
        ]);
        let meta = inspect_image(&bytes).unwrap();
        assert_eq!(
            meta,
            ImageMeta {
                mime: "image/webp",
                ext: "webp",
                animated: true,
            }
        );
    }

    #[test]
    fn inspect_image_detects_static_webp() {
        let bytes = make_webp(&[(b"VP8 ", &[0u8; 16])]);
        let meta = inspect_image(&bytes).unwrap();
        assert_eq!(
            meta,
            ImageMeta {
                mime: "image/webp",
                ext: "webp",
                animated: false,
            }
        );
    }

    #[test]
    fn inspect_image_detects_animated_and_static_gif() {
        let anim = inspect_image(&make_gif(2)).unwrap();
        assert_eq!(
            anim,
            ImageMeta {
                mime: "image/gif",
                ext: "gif",
                animated: true,
            }
        );
        let single = inspect_image(&make_gif(1)).unwrap();
        assert_eq!(
            single,
            ImageMeta {
                mime: "image/gif",
                ext: "gif",
                animated: false,
            }
        );
    }

    #[test]
    fn inspect_image_detects_png_jpeg_and_rejects_invalid() {
        let png = inspect_image(b"\x89PNG\r\n\x1A\n\x00\x00\x00\x0D").unwrap();
        assert_eq!(png.mime, "image/png");
        assert!(!png.animated);

        let jpg = inspect_image(b"\xFF\xD8\xFF\xE0\x00\x10JFIF").unwrap();
        assert_eq!(jpg.mime, "image/jpeg");
        assert!(!jpg.animated);

        assert!(inspect_image(&[]).is_err());
        assert!(inspect_image(b"not an image").is_err());
        let oversized = vec![0xFFu8; MAX_IMAGE_BYTES + 1];
        assert!(inspect_image(&oversized).is_err());
    }
}

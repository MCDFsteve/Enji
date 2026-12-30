//! What the engines of Enji's modules share with its core engine, apart
//! from the protocol: the NetEase client of the account signed in now, the
//! runtime its requests run on, NetEase's answers read as the protocol's
//! values, the files Enji keeps, and each song's local copy and play count.

pub mod convert;
pub mod copies;
pub mod jp_dict;
pub mod live;
pub mod plays;
pub mod search;
pub mod store;

use enji_protocol::enji::Song;
use ncm_api_rs::{ApiClient, CryptoType, Query, RequestOption, create_client};
use std::{
    net::IpAddr,
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::Duration,
};

/// The runtime NetEase's requests and other background work run on, shared
/// by the core and the modules.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(4)
            .thread_keep_alive(Duration::from_secs(5))
            .thread_stack_size(512 * 1024)
            .thread_name("enji-net")
            .enable_all()
            .build()
            .expect("an async runtime")
    })
}

/// Lightweight core feature/auth flags shared across module engines via a single
/// atomic byte so modules never need to deep-clone `enji::State` on startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreFlags {
    pub netease: bool,
    pub hot_search: bool,
    pub signed_in: bool,
}

const CORE_FLAGS_INIT: u8 = 1 << 0;
const CORE_FLAGS_NETEASE: u8 = 1 << 1;
const CORE_FLAGS_HOT_SEARCH: u8 = 1 << 2;
const CORE_FLAGS_SIGNED_IN: u8 = 1 << 3;

static CORE_FLAGS: AtomicU8 = AtomicU8::new(0);

/// Publish the core engine's lightweight flags for sibling modules.
pub fn set_core_flags(flags: CoreFlags) {
    let mut bits = CORE_FLAGS_INIT;
    if flags.netease {
        bits |= CORE_FLAGS_NETEASE;
    }
    if flags.hot_search {
        bits |= CORE_FLAGS_HOT_SEARCH;
    }
    if flags.signed_in {
        bits |= CORE_FLAGS_SIGNED_IN;
    }
    CORE_FLAGS.store(bits, Ordering::Release);
}

/// Read the latest core flags without cloning `enji::State`.
pub fn core_flags() -> Option<CoreFlags> {
    let bits = CORE_FLAGS.load(Ordering::Acquire);
    (bits & CORE_FLAGS_INIT != 0).then_some(CoreFlags {
        netease: bits & CORE_FLAGS_NETEASE != 0,
        hot_search: bits & CORE_FLAGS_HOT_SEARCH != 0,
        signed_in: bits & CORE_FLAGS_SIGNED_IN != 0,
    })
}

#[derive(Default)]
struct ClientSlot {
    client: Option<ApiClient>,
    cookie: Option<String>,
    cookie_set: bool,
}

fn current() -> &'static RwLock<ClientSlot> {
    static CLIENT: OnceLock<RwLock<ClientSlot>> = OnceLock::new();
    CLIENT.get_or_init(|| RwLock::new(ClientSlot::default()))
}

/// The NetEase client: the account's while one is signed in, anonymous
/// otherwise. Created lazily on first use and reused across cookie updates
/// so TLS roots and connection pools are not duplicated.
pub fn client() -> ApiClient {
    if let Some(existing) = current().read().unwrap_or_else(|e| e.into_inner()).client.clone() {
        return existing;
    }
    let mut slot = current().write().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = slot.client.clone() {
        return existing;
    }
    let cookie = if slot.cookie_set {
        slot.cookie.clone()
    } else {
        let saved = store::cookie();
        slot.cookie = saved.clone();
        slot.cookie_set = true;
        saved
    };
    let created = create_client(cookie);
    slot.client = Some(created.clone());
    created
}

/// The cookie of the account signed in now, as kept in memory: `None` when
/// signed out. Unlike reading the cookie file again, this follows `set_cookie`
/// at once and does no disk I/O on the caller's thread.
pub fn cookie() -> Option<String> {
    let mut slot = current().write().unwrap_or_else(|e| e.into_inner());
    if slot.cookie_set {
        return slot.cookie.clone();
    }
    let saved = store::cookie();
    slot.cookie = saved.clone();
    slot.cookie_set = true;
    saved
}

/// Sign the client in with an account's cookie, or out with `None`.
/// Reuses the existing HTTP client when updating to a new cookie instead of
/// allocating a second `reqwest::Client` and TLS root store.
pub fn set_cookie(cookie: Option<String>) {
    let mut slot = current().write().unwrap_or_else(|e| e.into_inner());
    slot.cookie = cookie.clone();
    slot.cookie_set = true;
    match (slot.client.as_mut(), cookie) {
        (Some(existing), Some(cookie)) => existing.set_cookie(cookie),
        (Some(_), None) => slot.client = None,
        (None, _) => {}
    }
}

/// Whether NetEase is on, as the settings were saved: what a module starts
/// with, before it hears from the core.
pub fn netease_on() -> bool {
    store::read("settings.json")["netease"].as_bool().unwrap_or(true)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RealIpConfig {
    enabled: bool,
    custom_ip: String,
}

fn real_ip_slot() -> &'static RwLock<Option<RealIpConfig>> {
    static REAL_IP: OnceLock<RwLock<Option<RealIpConfig>>> = OnceLock::new();
    REAL_IP.get_or_init(|| RwLock::new(None))
}

/// Validates and normalizes an optional custom `realIP` address.
/// An empty or whitespace-only string clears the custom address (using a random
/// Chinese IP whenever overseas playback is enabled).
pub fn parse_real_ip(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    trimmed
        .parse::<IpAddr>()
        .map(|addr| addr.to_string())
        .map_err(|_| "请输入有效的 IP 地址（留空将自动随机）".to_string())
}

/// Updates the process-wide `realIP` preference shared across core and module
/// NetEase requests.
pub fn set_real_ip(enabled: bool, custom_ip: &str) {
    let normalized = parse_real_ip(custom_ip).unwrap_or_default();
    *real_ip_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(RealIpConfig {
        enabled,
        custom_ip: normalized,
    });
}

fn current_real_ip() -> RealIpConfig {
    if let Some(config) = real_ip_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return config;
    }
    let mut slot = real_ip_slot().write().unwrap_or_else(|e| e.into_inner());
    if let Some(config) = slot.clone() {
        return config;
    }
    let saved = store::read("settings.json");
    let config = RealIpConfig {
        enabled: saved["real_ip_enabled"].as_bool().unwrap_or(false),
        custom_ip: saved["real_ip"]
            .as_str()
            .and_then(|s| parse_real_ip(s).ok())
            .unwrap_or_default(),
    };
    *slot = Some(config.clone());
    config
}

fn apply_real_ip_fields(
    config: &RealIpConfig,
    real_ip: &mut Option<String>,
    random_cn_ip: &mut bool,
) {
    if !config.enabled {
        *real_ip = None;
        *random_cn_ip = false;
    } else if config.custom_ip.is_empty() {
        *real_ip = None;
        *random_cn_ip = true;
    } else {
        *real_ip = Some(config.custom_ip.clone());
        *random_cn_ip = false;
    }
}

/// Builds a `ncm_api_rs::Query` pre-configured with the active `realIP`
/// preference so all NetEase endpoints respect overseas playback automatically.
pub fn query() -> Query {
    let config = current_real_ip();
    let mut q = Query::new();
    apply_real_ip_fields(&config, &mut q.real_ip, &mut q.random_cn_ip);
    q
}

/// Builds a `ncm_api_rs::RequestOption` with default crypto and the active
/// `realIP` preference.
pub fn default_request_option() -> RequestOption {
    let config = current_real_ip();
    let mut opt = RequestOption::default();
    apply_real_ip_fields(&config, &mut opt.real_ip, &mut opt.random_cn_ip);
    opt
}

/// Builds a `ncm_api_rs::RequestOption` pre-configured with the active `realIP`
/// preference.
pub fn request_option(crypto: CryptoType) -> RequestOption {
    let config = current_real_ip();
    let mut opt = RequestOption {
        crypto,
        ..RequestOption::default()
    };
    apply_real_ip_fields(&config, &mut opt.real_ip, &mut opt.random_cn_ip);
    opt
}

/// Returns the IP address to inject into `X-Real-IP` / `X-Forwarded-For` for
/// direct `reqwest` NetEase calls when overseas playback is enabled.
pub fn real_ip_header() -> Option<String> {
    let config = current_real_ip();
    if !config.enabled {
        return None;
    }
    if config.custom_ip.is_empty() {
        Some(ncm_api_rs::util::ip::generate_random_chinese_ip())
    } else {
        Some(config.custom_ip)
    }
}

static DRESSING: AtomicU64 = AtomicU64::new(0);

/// A count that goes up each time the local copies or the play counts
/// change, so a list of songs knows to dress itself again.
pub fn dressing() -> u64 {
    DRESSING.load(Ordering::Acquire)
}

fn redressed() {
    DRESSING.fetch_add(1, Ordering::AcqRel);
}

/// Every song of `songs` played from its copy here, where there is one,
/// and with its play count.
pub fn dress_all(songs: &mut [Song]) {
    for song in songs.iter_mut() {
        copies::dress(song);
    }
    plays::dress(songs);
}

/// `songs` numbered from the top: `index` from 0, `rank` from 1.
pub fn renumbered(songs: impl IntoIterator<Item = Song>) -> Vec<Song> {
    songs
        .into_iter()
        .enumerate()
        .map(|(i, song)| Song { index: i as i64, rank: i as i64 + 1, ..song })
        .collect()
}

/// The items of a NetEase list, read with `convert`.
pub fn list<T>(value: &serde_json::Value, convert: fn(&serde_json::Value) -> T) -> Vec<T> {
    value.as_array().map(|all| all.iter().map(convert).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_real_ip_accepts_blank_and_valid_ips_and_rejects_invalid() {
        assert_eq!(parse_real_ip(""), Ok(String::new()));
        assert_eq!(parse_real_ip("   "), Ok(String::new()));
        assert_eq!(parse_real_ip(" 116.25.146.177 "), Ok("116.25.146.177".into()));
        assert_eq!(parse_real_ip("::1"), Ok("::1".into()));
        assert!(parse_real_ip("not-an-ip").is_err());
        assert!(parse_real_ip("116.25.146.177\r\nX-Inject: 1").is_err());
        assert!(parse_real_ip("999.1.1.1").is_err());
    }

    #[test]
    fn real_ip_helpers_apply_disabled_random_and_custom_modes() {
        set_real_ip(false, "116.25.146.177");
        let q = query();
        let opt = request_option(CryptoType::Eapi);
        assert!(q.real_ip.is_none() && !q.random_cn_ip);
        assert!(opt.real_ip.is_none() && !opt.random_cn_ip);
        assert!(real_ip_header().is_none());

        set_real_ip(true, "");
        let q = query();
        let opt = request_option(CryptoType::Weapi);
        assert!(q.real_ip.is_none() && q.random_cn_ip);
        assert!(opt.real_ip.is_none() && opt.random_cn_ip);
        let generated = real_ip_header().expect("random CN IP header");
        assert!(generated.parse::<IpAddr>().is_ok(), "unexpected generated IP: {generated}");

        set_real_ip(true, " 116.25.146.177 ");
        let q = query();
        let opt = request_option(CryptoType::Eapi);
        assert_eq!(q.real_ip.as_deref(), Some("116.25.146.177"));
        assert!(!q.random_cn_ip);
        assert_eq!(opt.real_ip.as_deref(), Some("116.25.146.177"));
        assert!(!opt.random_cn_ip);
        assert_eq!(real_ip_header().as_deref(), Some("116.25.146.177"));

        // Restore clean default for any subsequent tests in the same process.
        set_real_ip(false, "");
    }
}

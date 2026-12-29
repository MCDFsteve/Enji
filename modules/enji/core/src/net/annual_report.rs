//! Dynamic discovery of NetEase Cloud Music's annual listening reports.
//!
//! NetEase changes the host and path of its annual report H5 page across years
//! (for example `/ur/year2018-new`..`/ur/year2022-new`, `/st/year2023`..`/st/year2025`,
//! and `sg.music.163.com/ur/year2026`). Rather than hardcoding a single URL
//! template, we discover each year's live URL from NetEase's own APIs:
//!
//! 1. Mobile complex search (`/api/search/complex/page/v3`) for the current /
//!    newest annual report banner card, which works even if future years move
//!    to an arbitrary new path or host.
//! 2. NetEase's historical annual report index (`history-reports`) for past
//!    years.
//! 3. Locally cached verified URLs (`annual_reports.json`) plus parallel live
//!    fallback probes only for years still missing from the API responses (for
//!    example during off-season months after the search banner expires).

use ncm_api_rs::{ApiClient, CryptoType};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};
use tokio::task::JoinSet;

/// Mobile WebView user agent shared by annual report API queries and rendering.
pub(super) const REPORT_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 NeteaseMusic/9.6.40";

/// Minimal NetEase MNB JSBridge shim injected at document start in the embedded
/// `WebPage`. Annual report pages detect `NeteaseMusic/9.6.40` in `REPORT_AGENT`
/// and route audio playback through MNB (`nm.playView.getCurrentUIMode`,
/// `html.audio.play`, `html.video.play`). Without a bridge, MNB never marks
/// itself ready and every audio request hangs forever without calling HTML5
/// `<audio>.play()`. Returning a blocked UIModeID (`521001`) steers the page
/// away from the native MiniBar straight to HTML5 `<audio>`, and handling
/// `html.audio.play`/`html.video.play` invokes `el.play()` directly.
pub(super) const REPORT_INIT_SCRIPT: &str = r#"(function(){
if(window.__enjiReportBridgeInstalled)return;
window.__enjiReportBridgeInstalled=true;
try{if(navigator.audioSession)navigator.audioSession.type='playback';}catch(e){}
var pendingMedia=new Set();
var unlockBound=false;
function flushPendingMedia(){
if(!pendingMedia.size)return;
var list=Array.from(pendingMedia);
pendingMedia.clear();
for(var i=0;i<list.length;i++){
var el=list[i];
if(!el||!el.isConnected||!el.src)continue;
try{var p=el.play();if(p&&typeof p.catch==='function')p.catch(function(){});}catch(e){}
}
}
function scheduleMediaUnlock(el){
pendingMedia.add(el);
if(unlockBound)return;
unlockBound=true;
var once=function(){
unlockBound=false;
document.removeEventListener('touchstart',once,true);
document.removeEventListener('pointerdown',once,true);
document.removeEventListener('click',once,true);
flushPendingMedia();
};
document.addEventListener('touchstart',once,true);
document.addEventListener('pointerdown',once,true);
document.addEventListener('click',once,true);
}
function playElementById(id){
if(!id)return;
var el=document.getElementById(id);
if(!el||typeof el.play!=='function')return;
try{
var p=el.play();
if(p&&typeof p.catch==='function'){p.catch(function(){scheduleMediaUnlock(el);});}
}catch(e){scheduleMediaUnlock(el);}
}
function reply(seq,err,res){
if(seq===undefined||seq===null)return;
setTimeout(function(){
try{if(typeof window.MNBCallback==='function')window.MNBCallback(seq,err,res);}catch(e){}
},0);
}
window.WebViewBridge={
postMessage:function(msg){
if(!msg||typeof msg!=='object')return;
var seq=msg.seq;
var rawMethod=msg.method||'';
var method=msg.class&&rawMethod&&rawMethod.charAt(0)!=='_'?(msg.class+'.'+rawMethod):rawMethod;
var params=msg.params||{};
if(method==='_bridgeBuild'){reply(seq,null,{});return;}
if(method==='_addEventListener'||method==='_removeEventListener'){return;}
if(method==='html.audio.play'||method==='html.video.play'){
playElementById(params.id);
reply(seq,null,{});
return;
}
if(method==='nm.playView.getCurrentUIMode'){
reply(seq,null,{UIModeID:'521001'});
return;
}
reply(seq,{code:501,message:'unsupported'},null);
}
};
var readyFn=window.MNBDidBuild;
try{
Object.defineProperty(window,'MNBDidBuild',{
configurable:true,
enumerable:true,
get:function(){return readyFn;},
set:function(fn){
readyFn=fn;
if(typeof fn==='function'){setTimeout(function(){try{fn({});}catch(e){}},0);}
}
});
}catch(e){}
if(typeof readyFn==='function'){setTimeout(function(){try{readyFn({});}catch(e){}},0);}
})();"#;

const REPORT_APPVER: &str = "9.6.40";
const REPORT_CACHE_FILE: &str = "annual_reports.json";
const FIRST_FALLBACK_REPORT: i64 = 2023;
const FIRST_HISTORY_YEAR: i64 = 2017;
const MAX_REPORT_YEAR: i64 = 2100;
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

fn mobile_eapi_option() -> ncm_api_rs::RequestOption {
    let mut opt = enji_kit::request_option(CryptoType::Eapi);
    let base = enji_kit::store::cookie().unwrap_or_default();
    let trimmed = base.trim().trim_end_matches(';');
    let cookie = if trimmed.is_empty() {
        format!("os=iphone; appver={REPORT_APPVER}")
    } else {
        format!("{trimmed}; os=iphone; appver={REPORT_APPVER}")
    };
    opt.cookie = Some(cookie);
    opt.ua = Some(REPORT_AGENT.to_string());
    opt
}

async fn search_keyword(client: &ApiClient, keyword: &str) -> HashMap<i64, String> {
    let data = json!({
        "keyword": keyword,
        "scene": "normal",
        "channel": "typing",
        "needCorrect": true,
        "cursor": "0",
    });
    match client
        .request("/api/search/complex/page/v3", data, mobile_eapi_option())
        .await
    {
        Ok(resp) => parse_search_reports(&resp.body),
        Err(_) => HashMap::new(),
    }
}

/// Ask NetEase's live search cards for the currently promoted annual report.
pub(super) async fn fetch_search_reports(client: &ApiClient) -> HashMap<i64, String> {
    search_keyword(client, "年度报告").await
}

async fn fetch_history_endpoint(client: &ApiClient, uri: &str) -> HashMap<i64, String> {
    match client
        .request(uri, json!({}), enji_kit::request_option(CryptoType::Eapi))
        .await
    {
        Ok(resp) => parse_history_reports(&resp.body),
        Err(_) => HashMap::new(),
    }
}

/// Ask NetEase's historical annual report index for past years' exact URLs.
pub(super) async fn fetch_history_reports(
    client: &ApiClient,
    this_year: i64,
) -> HashMap<i64, String> {
    const BASE_URI: &str = "/api/activity/aiplay/y2026annualgather/history-reports";
    if this_year > 2026 {
        let newer_uri = format!("/api/activity/aiplay/y{this_year}annualgather/history-reports");
        let (mut base, newer) = tokio::join!(
            fetch_history_endpoint(client, BASE_URI),
            fetch_history_endpoint(client, &newer_uri),
        );
        base.extend(newer);
        base
    } else {
        fetch_history_endpoint(client, BASE_URI).await
    }
}

/// Combine dynamically discovered annual report URLs with cached/probed fallbacks
/// for any remaining years in the user's listening history.
pub(super) async fn resolve_reports(
    client: &ApiClient,
    http: &reqwest::Client,
    year_report: &Value,
    search_reports: HashMap<i64, String>,
    history_reports: HashMap<i64, String>,
    this_year: i64,
) -> HashMap<i64, String> {
    let mut resolved = history_reports;
    resolved.extend(search_reports);

    let year_items = listening_years(year_report);
    let display_year = year_report["data"]["displayYear"]
        .as_i64()
        .filter(|year| (FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(year));
    let latest_year = year_items
        .iter()
        .copied()
        .chain(display_year)
        .chain(std::iter::once(this_year))
        .max()
        .unwrap_or(this_year);

    if !resolved.contains_key(&latest_year) {
        let targeted = search_keyword(client, &format!("{latest_year}年度报告")).await;
        for (year, url) in targeted {
            resolved.entry(year).or_insert(url);
        }
    }

    let mut target_years = BTreeSet::new();
    if year_items.is_empty() {
        for year in FIRST_FALLBACK_REPORT..=latest_year {
            target_years.insert(year);
        }
    } else {
        for year in &year_items {
            target_years.insert(*year);
        }
        if let Some(year) = display_year {
            target_years.insert(year);
        }
        if (FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(&this_year) {
            target_years.insert(this_year);
        }
    }

    let cached = read_cached_reports();
    let missing_years: Vec<i64> = target_years
        .into_iter()
        .filter(|year| !resolved.contains_key(year))
        .collect();

    if !missing_years.is_empty() {
        let mut probes = JoinSet::new();
        for year in missing_years {
            let http = http.clone();
            let candidates = fallback_candidates(year, cached.get(&year).map(String::as_str));
            probes.spawn(async move {
                for url in candidates {
                    if is_live_report_page(&http, &url).await {
                        return Some((year, url));
                    }
                }
                None
            });
        }
        while let Some(joined) = probes.join_next().await {
            if let Ok(Some((year, url))) = joined {
                resolved.entry(year).or_insert(url);
            }
        }
    }

    persist_cached_reports(&cached, &resolved);
    resolved
}

fn listening_years(year_report: &Value) -> Vec<i64> {
    year_report["data"]["yearItems"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["year"].as_i64())
                .filter(|year| (FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(year))
                .collect()
        })
        .unwrap_or_default()
}

fn fallback_candidates(year: i64, cached_url: Option<&str>) -> Vec<String> {
    let mut urls = Vec::new();
    let mut push_unique = |candidate: String| {
        if !urls.iter().any(|existing| existing == &candidate) {
            urls.push(candidate);
        }
    };
    if let Some(url) = cached_url.and_then(resolve_report_url) {
        push_unique(url);
    }
    if year >= 2026 {
        push_unique(format!(
            "https://sg.music.163.com/ur/year{year}?full_screen=true&nm_style=sbt"
        ));
        push_unique(format!(
            "https://y.music.163.com/ur/year{year}?full_screen=true&nm_style=sbt"
        ));
        push_unique(format!(
            "https://y.music.163.com/st/year{year}/?full_screen=true"
        ));
    } else if year >= FIRST_FALLBACK_REPORT {
        push_unique(format!(
            "https://y.music.163.com/st/year{year}/?full_screen=true"
        ));
        push_unique(format!(
            "https://sg.music.163.com/ur/year{year}?full_screen=true&nm_style=sbt"
        ));
    } else if year >= FIRST_HISTORY_YEAR {
        push_unique(format!(
            "https://y.music.163.com/ur/year{year}-new?full_screen=true&nm_style=sbt"
        ));
    }
    urls
}

async fn is_live_report_page(http: &reqwest::Client, url: &str) -> bool {
    let mut req = http
        .get(url)
        .header("User-Agent", REPORT_AGENT)
        .timeout(PROBE_TIMEOUT);
    if let Some(ip) = enji_kit::real_ip_header() {
        req = req.header("X-Real-IP", &ip).header("X-Forwarded-For", &ip);
    }
    let Ok(resp) = req.send().await else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(text) = resp.text().await else {
        return false;
    };
    is_live_report_html(&text)
}

fn is_live_report_html(body: &str) -> bool {
    body.contains("<title>") && !body.contains("页面不存在") && !body.contains("接口未找到")
}

fn read_cached_reports() -> HashMap<i64, String> {
    let Value::Object(map) = enji_kit::store::read(REPORT_CACHE_FILE) else {
        return HashMap::new();
    };
    map.into_iter()
        .filter_map(|(year_str, value)| {
            let year = year_str.parse::<i64>().ok()?;
            if !(FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(&year) {
                return None;
            }
            let url = value.as_str().and_then(resolve_report_url)?;
            Some((year, url))
        })
        .collect()
}

fn persist_cached_reports(existing: &HashMap<i64, String>, fresh: &HashMap<i64, String>) {
    if fresh.is_empty() {
        return;
    }
    let mut merged = existing.clone();
    let mut changed = false;
    for (year, url) in fresh {
        if merged.get(year) != Some(url) {
            merged.insert(*year, url.clone());
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let mut map = Map::with_capacity(merged.len());
    for (year, url) in merged {
        map.insert(year.to_string(), Value::String(url));
    }
    enji_kit::store::write(REPORT_CACHE_FILE, &Value::Object(map));
}

/// Parse `/api/search/complex/page/v3` blocks for official annual report links.
pub(super) fn parse_search_reports(body: &Value) -> HashMap<i64, String> {
    let mut found = HashMap::new();
    let Some(blocks) = body["data"]["blocks"].as_array() else {
        return found;
    };

    // Pass 1: primary hot-spot explanation card (`search_block_hot_result_hot_explain`).
    for block in blocks {
        let Some(resources) = block["resources"].as_array() else {
            continue;
        };
        for resource in resources {
            let data = &resource["baseInfo"]["hotExplainModuleData"];
            if !data.is_object() {
                continue;
            }
            let title = data["title"].as_str().unwrap_or("");
            let text = data["text"].as_str().unwrap_or("");
            let raw_url = data["textAction"]
                .as_str()
                .or_else(|| data["action"].as_str())
                .or_else(|| data["url"].as_str());
            if let Some((year, url)) = raw_url.and_then(|u| parse_report_card(title, text, u)) {
                found.entry(year).or_insert(url);
            }
        }
    }

    // Pass 2: official activity cards (`activityDTO` / `orpheus`), excluding companion pages.
    for block in blocks {
        let Some(resources) = block["resources"].as_array() else {
            continue;
        };
        for resource in resources {
            let dto = &resource["baseInfo"]["activityDTO"];
            if !dto.is_object() {
                continue;
            }
            let title = dto["content"]
                .as_str()
                .or_else(|| resource["extInfo"]["overrideTitle"].as_str())
                .unwrap_or("");
            let text = dto["subTitle"]
                .as_str()
                .or_else(|| resource["extInfo"]["overrideSubTitle"].as_str())
                .unwrap_or("");
            let raw_url = dto["resourceUrl"]
                .as_str()
                .or_else(|| resource["action"].as_str())
                .or_else(|| resource["resourceId"].as_str());
            if let Some((year, url)) = raw_url.and_then(|u| parse_report_card(title, text, u)) {
                found.entry(year).or_insert(url);
            }
        }
    }

    found
}

/// Parse `/api/activity/aiplay/y*annualgather/history-reports` entries.
pub(super) fn parse_history_reports(body: &Value) -> HashMap<i64, String> {
    let mut found = HashMap::new();
    let Some(entries) = body["data"]["entries"].as_array() else {
        return found;
    };
    for entry in entries {
        let Some(year) = entry["year"]
            .as_i64()
            .filter(|year| (FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(year))
        else {
            continue;
        };
        if let Some(url) = entry["url"].as_str().and_then(resolve_report_url) {
            found.entry(year).or_insert(url);
        }
    }
    found
}

fn parse_report_card(title: &str, text: &str, raw_url: &str) -> Option<(i64, String)> {
    let url = resolve_report_url(raw_url)?;
    if !is_main_annual_report(title, text, &url) {
        return None;
    }
    let year = extract_year(title)
        .or_else(|| extract_year_from_url(&url))
        .or_else(|| extract_year(text))?;
    Some((year, url))
}

fn is_main_annual_report(title: &str, text: &str, url: &str) -> bool {
    let path = url_path_lowercase(url);
    const EXCLUDED_PATHS: [&str; 7] = [
        "/double",
        "collection",
        "/invite",
        "/reserve",
        "/predict",
        "/listen-home",
        "/cloud-card",
    ];
    if EXCLUDED_PATHS.iter().any(|needle| path.contains(needle)) {
        return false;
    }

    const EXCLUDED_COPY: [&str; 7] = ["好友", "双人", "匹配", "预约", "年度记忆", "预热", "合拍"];
    if EXCLUDED_COPY
        .iter()
        .any(|needle| title.contains(needle) || text.contains(needle))
    {
        return false;
    }

    let mentions_annual =
        title.contains("年度") || title.contains("年报") || text.contains("年度") || text.contains("年报");
    let mentions_report =
        title.contains("报告") || title.contains("年报") || text.contains("报告") || text.contains("年报");
    (mentions_annual && mentions_report) || path.contains("year20") || path.contains("annual")
}

/// Normalize a NetEase report link (unwrapping `orpheus://openurl?url=...`,
/// upgrading to HTTPS, validating `*.music.163.com`, and ensuring `full_screen=true`).
pub(super) fn resolve_report_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unwrapped = unwrap_orpheus_url(trimmed).unwrap_or_else(|| trimmed.to_string());
    let https = if let Some(rest) = unwrapped.strip_prefix("http://") {
        format!("https://{rest}")
    } else if unwrapped.starts_with("https://") {
        unwrapped
    } else {
        return None;
    };
    if !is_netease_music_host(&https) {
        return None;
    }
    Some(ensure_full_screen(&https))
}

fn unwrap_orpheus_url(raw: &str) -> Option<String> {
    let rest = raw.strip_prefix("orpheus://openurl?")?;
    for pair in rest.split('&') {
        if let Some(encoded) = pair.strip_prefix("url=") {
            return Some(percent_decode(encoded));
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn is_netease_music_host(https_url: &str) -> bool {
    let Some(rest) = https_url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "music.163.com" || host.ends_with(".music.163.com")
}

fn url_path_lowercase(url: &str) -> String {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let without_query = without_scheme.split(['?', '#']).next().unwrap_or("");
    match without_query.find('/') {
        Some(index) => without_query[index..].to_ascii_lowercase(),
        None => String::new(),
    }
}

fn ensure_full_screen(url: &str) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (url, None),
    };
    let with_param = match base.split_once('?') {
        Some((_, query)) => {
            if query.split('&').any(|part| part.starts_with("full_screen=")) {
                base.to_string()
            } else if query.is_empty() || base.ends_with('&') {
                format!("{base}full_screen=true")
            } else {
                format!("{base}&full_screen=true")
            }
        }
        None => format!("{base}?full_screen=true"),
    };
    match fragment {
        Some(frag) => format!("{with_param}#{frag}"),
        None => with_param,
    }
}

fn extract_year_from_url(url: &str) -> Option<i64> {
    extract_year(&url_path_lowercase(url))
}

fn extract_year(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    for i in 0..=bytes.len() - 4 {
        if bytes[i] == b'2'
            && bytes[i + 1] == b'0'
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
        {
            let before_digit = i > 0 && bytes[i - 1].is_ascii_digit();
            let after_digit = i + 4 < bytes.len() && bytes[i + 4].is_ascii_digit();
            if before_digit || after_digit {
                continue;
            }
            if let Ok(year) = text[i..i + 4].parse::<i64>()
                && (FIRST_HISTORY_YEAR..=MAX_REPORT_YEAR).contains(&year)
            {
                return Some(year);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_search_report_and_ignores_companion_cards() {
        let body = json!({
            "code": 200,
            "data": {
                "blocks": [
                    {
                        "blockCode": "search_block_hot_result_hot_explain",
                        "resources": [{
                            "resourceType": "hot_explain",
                            "baseInfo": {
                                "hotExplainModuleData": {
                                    "title": "2026年度听歌报告正式发布",
                                    "text": "因为你，还喜欢>>",
                                    "actionType": "https",
                                    "textAction": "https://sg.music.163.com/ur/year2026?full_screen=true&nm_style=sbt&market=search"
                                }
                            }
                        }]
                    },
                    {
                        "blockCode": "search_block_hot_result_core_resources",
                        "resources": [
                            {
                                "resourceType": "orpheus",
                                "baseInfo": {
                                    "activityDTO": {
                                        "content": "2026好友年报匹配",
                                        "resourceUrl": "https://sg.music.163.com/ur/year2026/double?full_screen=true&nm_style=sbt&market=search",
                                        "subTitle": "查看和好友的音乐默契值"
                                    }
                                }
                            },
                            {
                                "resourceType": "orpheus",
                                "baseInfo": {
                                    "activityDTO": {
                                        "content": "2026年度记忆",
                                        "resourceUrl": "https://y.music.163.com/ur/st-collection-year2026?full_screen=true&nm_style=sbt&market=sousuo",
                                        "subTitle": "解锁你的十年音乐榜单"
                                    }
                                }
                            }
                        ]
                    }
                ]
            }
        });
        let found = parse_search_reports(&body);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found.get(&2026).map(String::as_str),
            Some("https://sg.music.163.com/ur/year2026?full_screen=true&nm_style=sbt&market=search")
        );
    }

    #[test]
    fn parses_future_report_even_with_brand_new_url_pattern() {
        let body = json!({
            "code": 200,
            "data": {
                "blocks": [{
                    "blockCode": "search_block_hot_result_hot_explain",
                    "resources": [{
                        "baseInfo": {
                            "hotExplainModuleData": {
                                "title": "2027年度听歌报告正式发布",
                                "text": "开启你的年度音乐回顾",
                                "textAction": "orpheus://openurl?url=https%3A%2F%2Fy.music.163.com%2Fg%2Fyida%2Fnew2027hash"
                            }
                        }
                    }]
                }]
            }
        });
        let found = parse_search_reports(&body);
        assert_eq!(
            found.get(&2027).map(String::as_str),
            Some("https://y.music.163.com/g/yida/new2027hash?full_screen=true")
        );
    }

    #[test]
    fn parses_history_reports_and_adds_full_screen_when_missing() {
        let body = json!({
            "code": 200,
            "data": {
                "entries": [
                    { "year": 2025, "url": "https://y.music.163.com/st/year2025?full_screen=true&nm_style=sbt" },
                    { "year": 2018, "url": "http://y.music.163.com/ur/year2018-new" },
                    { "year": 2019, "url": "https://evil.example.com/ur/year2019-new" }
                ]
            }
        });
        let found = parse_history_reports(&body);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found.get(&2025).map(String::as_str),
            Some("https://y.music.163.com/st/year2025?full_screen=true&nm_style=sbt")
        );
        assert_eq!(
            found.get(&2018).map(String::as_str),
            Some("https://y.music.163.com/ur/year2018-new?full_screen=true")
        );
    }

    #[test]
    fn rejects_untrusted_hosts_and_userinfo_spoofing() {
        assert!(resolve_report_url("https://music.163.com@evil.com/st/year2026").is_none());
        assert!(resolve_report_url("https://notmusic.163.com/st/year2026").is_none());
        assert!(resolve_report_url("javascript:alert(1)").is_none());
        assert_eq!(
            resolve_report_url("http://sg.music.163.com/ur/year2026#top").as_deref(),
            Some("https://sg.music.163.com/ur/year2026?full_screen=true#top")
        );
    }

    #[test]
    fn extracts_year_without_matching_inside_longer_numbers() {
        assert_eq!(extract_year("2026年度听歌报告"), Some(2026));
        assert_eq!(extract_year("id=20261226999"), None);
        assert_eq!(extract_year_from_url("https://sg.music.163.com/ur/year2026?foo=1"), Some(2026));
    }
}

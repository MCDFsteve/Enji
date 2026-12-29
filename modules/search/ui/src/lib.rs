//! Search: a page of the sidebar on a wide window; on a phone a round
//! button over the tabs, opening it over everything.

use bern::prelude::*;
use enji_protocol::enji::{self, Detail, Source};
use enji_ui::{
    MainDraft, album_card, album_card_props, artist_card, artist_card_props, detail_view,
    detail_view_props, overlay_detail_view, overlay_detail_view_props, playlist_card,
    playlist_card_props, song_header, song_header_props, song_row, song_row_props, user_card,
    user_card_props, watch_album_row, watch_album_row_props, watch_artist_row,
    watch_artist_row_props, watch_playlist_row, watch_playlist_row_props, watch_user_row,
    watch_user_row_props,
};
use search_protocol::search::{self, SearchKind};

#[bern::session]
pub struct SearchDraft {
    /// The words in the field.
    pub query: String,
    /// On a phone, search shows over the tabs.
    pub finding: bool,
}

/// Search on a wide window: the field under the page's title, and under it
/// what to search for, or what was found; or what was opened from it.
#[component]
pub fn search_page(
    app: enji::Client,
    search: search::Client,
    #[session] draft: SearchDraft,
    #[session] main_draft: MainDraft,
) -> impl View {
    ui! {
        if app.detail != Detail::Page && !app.detail_default_library && !app.library_page_active {
            detail_view(app: app)
        } else if window.watch {
            watch_search_page(app: app, search: search)
        } else if window.tv {
            Column(gap: 0) {
                Column(gap: if window.short { 12 } else { 20 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 20 } else { 28 }) {
                    Row(gap: if window.short { 12 } else { 20 }, align: center) {
                        Column {
                            if window.short {
                                Search(id: tv_search_box_small, value: draft.query, prompt: tr! { "zh-Hans" => "歌曲、歌手、专辑", "en" => "Songs, singers, albums" }, height: 46, font_size: 16) => search.search(draft.query)
                            } else {
                                Search(id: tv_search_box, value: draft.query, prompt: tr! { "zh-Hans" => "歌曲、歌手、专辑", "en" => "Songs, singers, albums" }, height: 64, font_size: 26) => search.search(draft.query)
                            }
                        }
                        if app.web_ui_available {
                            Button(id: tv_phone_search, label: tr! { "zh-Hans" => "手机扫码点歌", "en" => "Phone Control" }, icon: "qrcode", shape: capsule, height: if window.short { 46 } else { 64 }) => main_draft.tv_web_ui_qr_open.set(true)
                        }
                    }
                }
                if draft.query != "" && (search.searched != "" || search.searching) {
                    search_kinds(search: search)
                }
                search_body(app: app, search: search)
                Watch(value: true) => search.ensure_hot()
                Watch(value: true) => app.ensure_local(false)
                Watch(value: true) => app.ensure_online()
                Watch(value: search.search_tick) => draft.query.set(search.searched)
            }
        } else {
            Column(gap: 0) {
                Column(gap: 16, padding_x: 32, padding_y: 24) {
                    Text(content: tr! { "zh-Hans" => "搜索", "en" => "Search" }, style: large_title)
                    Search(id: search_box, value: draft.query, prompt: tr! { "zh-Hans" => "歌曲、歌手、专辑", "en" => "Songs, singers, albums" }, height: 40, font_size: 15) => search.search(draft.query)
                }
                if draft.query != "" && (search.searched != "" || search.searching) {
                    search_kinds(search: search)
                }
                search_body(app: app, search: search)
                Watch(value: true) => search.ensure_hot()
                Watch(value: true) => app.ensure_local(false)
                Watch(value: true) => app.ensure_online()
                Watch(value: search.search_tick) => draft.query.set(search.searched)
            }
        }
    }
}

#[component]
pub fn watch_search_page(
    app: enji::Client,
    search: search::Client,
    #[session] draft: SearchDraft,
) -> impl View {
    ui! {
        ScrollView(restore_key: if draft.query == "" || (search.searched == "" && !search.searching) { "watch_search:home" } else { search.results_scroll_key }) {
            Column(gap: 6, variant: watch_page) {
                Row(align: center) {
                    Spacer
                    Text(content: tr! { "zh-Hans" => "搜索", "en" => "Search" }, style: headline, bold: true)
                    Spacer
                }
                Column(variant: watch_inset) {
                    Search(id: search_box, value: draft.query, prompt: tr! { "zh-Hans" => "歌曲、歌手、专辑", "en" => "Songs, singers, albums" }) => search.search(draft.query)
                }
                if draft.query == "" {
                    watch_search_home_content(search: search)
                } else if search.searched == "" && !search.searching {
                    watch_search_home_content(search: search)
                } else {
                    if search.netease {
                        watch_search_kinds(search: search)
                    }
                    if search.search_failed && search.kind != SearchKind::Songs {
                        retry_search(search: search)
                    } else if !search.searching && search.no_results {
                        Column(gap: 8, padding_y: 20, align: center) {
                            Text(content: tr! { "zh-Hans" => "没有找到“{text}”相关的结果", "en" => "Nothing found for “{text}”"; text: search.searched }, style: callout, emphasis: secondary)
                        }
                    } else {
                        watch_search_results_content(app: app, search: search)
                    }
                }
                Watch(value: true) => search.ensure_hot()
                Watch(value: true) => app.ensure_local(false)
                Watch(value: true) => app.ensure_online()
                Watch(value: search.search_tick) => draft.query.set(search.searched)
            }
        }
    }
}

/// The round button over a phone's tabs that opens search.
#[component]
pub fn search_button(#[session] draft: SearchDraft) -> impl View {
    ui! {
        IconButton(id: open_search, icon: "magnifyingglass", height: 44, font_size: 19, variant: round, label: tr! { "zh-Hans" => "搜索", "en" => "Search" }) => draft.finding.set(true)
    }
}

/// Search filling a phone: the field and a way back at the top, what to
/// search for or what was found under them.
#[component]
pub fn phone_search(
    app: enji::Client,
    search: search::Client,
    #[session] draft: SearchDraft,
) -> impl View {
    ui! {
        if draft.finding {
            Stack(appear: rise, disappear: fade) {
                // Opaque to the screen's edges, over the tabs and the player.
                Stack(under_bars: true) {
                    Canvas(label: tr! { "zh-Hans" => "搜索", "en" => "Search" }) {
                        Shape(kind: rect, fill: surface.canvas)
                    }
                }
                if app.overlay_detail != Detail::Page {
                    overlay_detail_view(app: app)
                } else {
                    Column(gap: 0) {
                        Row(gap: 12, padding_x: 16, padding_y: 8, align: center) {
                            Search(id: phone_search_box, value: draft.query, prompt: tr! { "zh-Hans" => "歌曲、歌手、专辑", "en" => "Songs, singers, albums" }) => search.search(draft.query)
                            Button(id: close_search, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, prominence: plain) => draft.finding.set(false)
                        }
                        if draft.query != "" && (search.searched != "" || search.searching) {
                            search_kinds(search: search)
                        }
                        search_body(app: app, search: search)
                    }
                }
                Watch(value: true) => search.ensure_hot()
                Watch(value: true) => app.ensure_local(false)
                Watch(value: true) => app.ensure_online()
                Watch(value: search.search_tick) => draft.query.set(search.searched)
                Shortcut(key: "escape", enabled: app.overlay_detail == Detail::Page) => draft.finding.set(false)
            }
        }
    }
}

/// Keeps the core's overlay detail stack synchronized with phone search.
#[component]
pub fn phone_search_scope(
    app: enji::Client,
    #[session] draft: SearchDraft,
) -> impl View {
    ui! {
        Watch(value: draft.finding) => app.set_detail_overlay(draft.finding)
    }
}

/// Under the search field: what to search for until something is; then
/// whether to look for songs, albums, singers or playlists, and rows
/// standing in for what is being found, or what was found.
#[component]
pub fn search_body(
    app: enji::Client,
    search: search::Client,
    #[session] draft: SearchDraft,
) -> impl View {
    ui! {
        if draft.query == "" || (search.searched == "" && !search.searching) {
            search_home(search: search)
        } else if search.search_failed && search.kind != SearchKind::Songs {
            retry_search(search: search)
        } else if !search.searching && search.no_results {
            Row {
                Spacer
                Column(gap: 12, padding_y: 96, align: center) {
                    Stack(variant: quiet) {
                        Label(title: tr! { "zh-Hans" => "没有结果", "en" => "No Results" }, icon: "magnifyingglass", display: icon, font_size: 40)
                    }
                    Text(content: tr! { "zh-Hans" => "没有找到“{text}”相关的结果", "en" => "Nothing found for “{text}”"; text: search.searched }, style: headline)
                }
                Spacer
            }
        } else {
            search_results(app: app, search: search)
        }
    }
}

#[component]
pub fn retry_search(search: search::Client) -> impl View {
    ui! {
        if window.watch {
            Column(padding_y: 12, variant: watch_inset) {
                Button(id: watch_retry_search, label: tr! { "zh-Hans" => "重试在线搜索", "en" => "Retry Online Search" }, width: fill) => search.retry()
            }
        } else if search.kind == SearchKind::Songs && search.has_local_results {
            Row(padding_x: 12, padding_y: 8) {
                Button(id: retry_search_inline, label: tr! { "zh-Hans" => "重试在线搜索", "en" => "Retry Online Search" }) => search.retry()
                Spacer
            }
        } else {
            Row {
                Spacer
                Column(padding_y: 96, align: center) {
                    Button(id: retry_search, label: tr! { "zh-Hans" => "重试在线搜索", "en" => "Retry Online Search" }) => search.retry()
                }
                Spacer
            }
        }
    }
}

/// Songs, albums, singers or playlists: what the search looks for.
#[component]
pub fn search_kinds(search: search::Client) -> impl View {
    ui! {
        if search.netease {
            if window.watch {
                watch_search_kinds(search: search)
            } else if window.compact {
                Column(padding_x: 16, padding_y: 6) {
                    Picker(id: search_kind, label: tr! { "zh-Hans" => "搜索", "en" => "Search For" }, label_hidden: true, selected: search.kind, style: segmented) => search.set_kind(search.kind)
                }
            } else if window.tv {
                Row(padding_x: if window.short { 40 } else { 80 }, padding_y: 8) {
                    Column(width: if window.short { 460 } else { 720 }) {
                        Picker(id: tv_search_kind, label: tr! { "zh-Hans" => "搜索", "en" => "Search For" }, label_hidden: true, selected: search.kind, style: segmented) => search.set_kind(search.kind)
                    }
                    Spacer
                }
            } else {
                Row(padding_x: 32, padding_y: 6) {
                    Column(width: 440) {
                        Picker(id: search_kind_wide, label: tr! { "zh-Hans" => "搜索", "en" => "Search For" }, label_hidden: true, selected: search.kind, style: segmented) => search.set_kind(search.kind)
                    }
                    Spacer
                }
            }
        }
    }
}

#[component]
pub fn watch_search_kinds(search: search::Client) -> impl View {
    ui! {
        Column(variant: watch_inset, padding_y: 2) {
            Picker(id: search_kind, label: tr! { "zh-Hans" => "搜索", "en" => "Search For" }, label_hidden: true, selected: search.kind, style: menu) => search.set_kind(search.kind)
        }
    }
}

/// What to search for: the words searched here before, and, while NetEase
/// is on, what is searched most there now.
#[component]
pub fn search_home(search: search::Client) -> impl View {
    ui! {
        if window.watch {
            watch_search_home(search: search)
        } else {
            ScrollView(restore_key: "search:home") {
                Column(gap: if window.tv { 24 } else { 28 }, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 18 } else { 32 }, padding_y: 8) {
                    if search.has_recent {
                        Column(gap: 12) {
                            Row(gap: 8, align: center) {
                                Text(content: tr! { "zh-Hans" => "最近搜索", "en" => "Recent" }, style: title3, bold: true)
                                Spacer
                                IconButton(id: clear_recent, icon: "trash", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "清除最近搜索", "en" => "Clear Recent Searches" }) => search.clear_recent()
                            }
                            Flow(gap: 8) {
                                ForEach(items: search.recent, key: key) |word| {
                                    Button(id: recent_word, label: word.word, shape: chip) => search.search(word.word)
                                }
                            }
                        }
                    }
                    // What NetEase searches most, while it is on.
                    if search.netease && (search.has_hot || search.loading) {
                        Column(gap: 8) {
                            Text(content: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, style: title3, bold: true)
                            Grid(min_width: if window.tv { if window.short { 280 } else { 480 } } else { 300 }, gap: if window.tv { 12 } else { 4 }, row_gap: if window.tv { 6 } else { 2 }, skeleton: search.loading && !search.has_hot, skeleton_count: 10) {
                                ForEach(items: search.hot, key: key, stagger: 0.02) |word| {
                                    Button(id: hot_word, label: word.word, variant: row) {
                                        Row(gap: 12, padding_x: 10, padding_y: 9, align: center) {
                                            Column(width: 24, align: center) {
                                                if word.top {
                                                    Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: headline, bold: true, color: accent)
                                                } else {
                                                    Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: headline, emphasis: tertiary)
                                                }
                                            }
                                            Column(gap: 2, align: leading) {
                                                if word.top {
                                                        Text(content: word.word, bold: true, lines: 1)
                                                    } else {
                                                        Text(content: word.word, lines: 1)
                                                    }
                                                if word.note != "" {
                                                    Text(content: word.note, style: caption, emphasis: secondary, lines: 1)
                                                }
                                            }
                                            Spacer
                                        }
                                    } => search.search(word.word)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_search_home_content(search: search::Client) -> impl View {
    ui! {
        Column(gap: 10, padding_y: 4) {
            if search.has_recent {
                Column(gap: 6) {
                    Row(gap: 8, align: center) {
                        Text(content: tr! { "zh-Hans" => "最近搜索", "en" => "Recent" }, style: callout, bold: true)
                        Spacer
                        IconButton(id: clear_recent, icon: "trash", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "清除最近搜索", "en" => "Clear Recent Searches" }) => search.clear_recent()
                    }
                    Flow(gap: 6) {
                        ForEach(items: search.recent, key: key) |word| {
                            Button(id: recent_word, label: word.word, shape: chip) => search.search(word.word)
                        }
                    }
                }
            }
            if search.netease && (search.has_hot || search.loading) {
                Column(gap: 4) {
                    Text(content: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, style: callout, bold: true)
                    Column(gap: 2, skeleton: search.loading && !search.has_hot) {
                        ForEach(items: search.hot, key: key) |word| {
                            Button(id: hot_word, label: word.word, variant: row) {
                                Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                    Column(width: 22, align: center) {
                                        if word.top {
                                            Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: callout, bold: true, color: accent)
                                        } else {
                                            Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: callout, emphasis: tertiary)
                                        }
                                    }
                                    Text(content: word.word, lines: 1)
                                    Spacer
                                }
                            } => search.search(word.word)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_search_results_content(app: enji::Client, search: search::Client) -> impl View {
    ui! {
        match search.kind {
            SearchKind::Songs => {
                Column(gap: 2) {
                    if search.has_local_results {
                        Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: caption, bold: true)
                        ForEach(items: search.local_results, key: index) |song| {
                            song_row(app: app, song: song, source: Source::LocalResults, full: true, removable: false)
                        }
                        if search.netease {
                            Text(content: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, style: caption, bold: true)
                        }
                    }
                    if search.netease {
                        if search.search_failed {
                            retry_search(search: search)
                        } else {
                            Column(gap: 2, skeleton: search.searching) {
                                ForEach(items: search.results, key: index) |song| {
                                    song_row(app: app, song: song, source: Source::Search, full: true, removable: false)
                                }
                            }
                        }
                    }
                }
            }
            SearchKind::Albums => {
                Column(gap: 4, skeleton: search.searching) {
                    ForEach(items: search.album_results, key: id) |album| {
                        watch_album_row(app: app, album: album)
                    }
                }
            }
            SearchKind::Artists => {
                Column(gap: 4, skeleton: search.searching) {
                    ForEach(items: search.artist_results, key: id) |artist| {
                        watch_artist_row(app: app, artist: artist)
                    }
                }
            }
            SearchKind::Playlists => {
                Column(gap: 4, skeleton: search.searching) {
                    ForEach(items: search.playlist_results, key: id) |list| {
                        watch_playlist_row(app: app, list: list)
                    }
                }
            }
            SearchKind::Users => {
                Column(gap: 4, skeleton: search.searching) {
                    ForEach(items: search.user_results, key: id) |user| {
                        watch_user_row(app: app, user: user)
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_search_home(search: search::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "watch_search:home") {
            Column(gap: 12, padding_x: 14, padding_y: 8) {
                if search.has_recent {
                    Column(gap: 8) {
                        Row(gap: 8, align: center) {
                            Text(content: tr! { "zh-Hans" => "最近搜索", "en" => "Recent" }, style: callout, bold: true)
                            Spacer
                            IconButton(id: clear_recent, icon: "trash", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "清除最近搜索", "en" => "Clear Recent Searches" }) => search.clear_recent()
                        }
                        Flow(gap: 6) {
                            ForEach(items: search.recent, key: key) |word| {
                                Button(id: recent_word, label: word.word, shape: chip) => search.search(word.word)
                            }
                        }
                    }
                }
                if search.netease && (search.has_hot || search.loading) {
                    Column(gap: 6) {
                        Text(content: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, style: callout, bold: true)
                        Column(gap: 2, skeleton: search.loading && !search.has_hot) {
                            ForEach(items: search.hot, key: key) |word| {
                                Button(id: hot_word, label: word.word, variant: row) {
                                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                        Column(width: 22, align: center) {
                                            if word.top {
                                                Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: callout, bold: true, color: accent)
                                            } else {
                                                Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: word.rank }, style: callout, emphasis: tertiary)
                                            }
                                        }
                                        Text(content: word.word, lines: 1)
                                        Spacer
                                    }
                                } => search.search(word.word)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What a search found: songs, local ones first; or albums, singers or
/// playlists as cards.
#[component]
pub fn search_results(app: enji::Client, search: search::Client) -> impl View {
    ui! {
        match search.kind {
            SearchKind::Songs => {
                ScrollView(restore_key: search.results_scroll_key) {
                    Column(gap: 0, padding_x: if window.watch { 12 } else if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 8 } else { 24 }, padding_y: 4) {
                        if search.has_local_results {
                            Column(padding_x: 12, padding_y: 8) {
                                Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: title3, bold: true)
                            }
                            song_header(app: app)
                            Column(gap: 2) {
                                ForEach(items: search.local_results, key: index) |song| {
                                    song_row(app: app, song: song, source: Source::LocalResults, full: true, removable: false)
                                }
                            }
                            if search.netease {
                                Column(padding_x: 12, padding_y: 8) {
                                    Text(content: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, style: title3, bold: true)
                                }
                            }
                        }
                        if search.netease {
                            if search.search_failed {
                                retry_search(search: search)
                            } else {
                                song_header(app: app)
                                Column(gap: 2, skeleton: search.searching) {
                                    ForEach(items: search.results, key: index) |song| {
                                        song_row(app: app, song: song, source: Source::Search, full: true, removable: false)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            SearchKind::Albums => {
                ScrollView(restore_key: search.results_scroll_key) {
                    if window.watch {
                        Column(gap: 4, padding_x: 14, padding_y: 6, skeleton: search.searching) {
                            ForEach(items: search.album_results, key: id) |album| {
                                watch_album_row(app: app, album: album)
                            }
                        }
                    } else if window.tv {
                        Column(padding_x: if window.short { 40 } else { 80 }, padding_y: 20) {
                            Grid(min_width: if window.short { 144 } else { 280 }, gap: if window.short { 18 } else { 36 }, cell_ratio: 1, cell_extra: if window.short { 58 } else { 96 }, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.album_results, key: id, stagger: 0.02) |album| {
                                    album_card(app: app, album: album)
                                }
                            }
                        }
                    } else {
                        Column(padding: if window.compact { 18 } else { 32 }) {
                            Grid(min_width: 150, gap: 22, cell_ratio: 1, cell_extra: 58, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.album_results, key: id, stagger: 0.02) |album| {
                                    album_card(app: app, album: album)
                                }
                            }
                        }
                    }
                }
            }
            SearchKind::Artists => {
                ScrollView(restore_key: search.results_scroll_key) {
                    if window.watch {
                        Column(gap: 4, padding_x: 14, padding_y: 6, skeleton: search.searching) {
                            ForEach(items: search.artist_results, key: id) |artist| {
                                watch_artist_row(app: app, artist: artist)
                            }
                        }
                    } else if window.tv {
                        Column(padding_x: if window.short { 40 } else { 80 }, padding_y: 20) {
                            Grid(min_width: if window.short { 132 } else { 220 }, gap: if window.short { 18 } else { 36 }, cell_ratio: 1, cell_extra: if window.short { 52 } else { 84 }, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.artist_results, key: id, stagger: 0.02) |artist| {
                                    artist_card(app: app, artist: artist)
                                }
                            }
                        }
                    } else {
                        Column(padding: if window.compact { 18 } else { 32 }) {
                            Grid(min_width: if window.compact { 96 } else { 130 }, gap: if window.compact { 14 } else { 22 }, cell_ratio: 1, cell_extra: 50, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.artist_results, key: id, stagger: 0.02) |artist| {
                                    artist_card(app: app, artist: artist)
                                }
                            }
                        }
                    }
                }
            }
            SearchKind::Playlists => {
                ScrollView(restore_key: search.results_scroll_key) {
                    if window.watch {
                        Column(gap: 4, padding_x: 14, padding_y: 6, skeleton: search.searching) {
                            ForEach(items: search.playlist_results, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                    } else if window.tv {
                        Column(padding_x: if window.short { 40 } else { 80 }, padding_y: 20) {
                            Grid(min_width: if window.short { 144 } else { 280 }, gap: if window.short { 18 } else { 36 }, cell_ratio: 1, cell_extra: if window.short { 58 } else { 96 }, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.playlist_results, key: id, stagger: 0.02) |list| {
                                    playlist_card(app: app, list: list)
                                }
                            }
                        }
                    } else {
                        Column(padding: if window.compact { 18 } else { 32 }) {
                            Grid(min_width: 150, gap: 22, cell_ratio: 1, cell_extra: 58, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.playlist_results, key: id, stagger: 0.02) |list| {
                                    playlist_card(app: app, list: list)
                                }
                            }
                        }
                    }
                }
            }
            SearchKind::Users => {
                ScrollView(restore_key: search.results_scroll_key) {
                    if window.watch {
                        Column(gap: 4, padding_x: 14, padding_y: 6, skeleton: search.searching) {
                            ForEach(items: search.user_results, key: id) |user| {
                                watch_user_row(app: app, user: user)
                            }
                        }
                    } else if window.tv {
                        Column(padding_x: if window.short { 40 } else { 80 }, padding_y: 20) {
                            Grid(min_width: if window.short { 132 } else { 220 }, gap: if window.short { 18 } else { 36 }, cell_ratio: 1, cell_extra: if window.short { 52 } else { 84 }, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.user_results, key: id, stagger: 0.02) |user| {
                                    user_card(app: app, user: user)
                                }
                            }
                        }
                    } else {
                        Column(padding: if window.compact { 18 } else { 32 }) {
                            Grid(min_width: if window.compact { 96 } else { 130 }, gap: if window.compact { 14 } else { 22 }, cell_ratio: 1, cell_extra: 50, skeleton: search.searching, skeleton_count: 10) {
                                ForEach(items: search.user_results, key: id, stagger: 0.02) |user| {
                                    user_card(app: app, user: user)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

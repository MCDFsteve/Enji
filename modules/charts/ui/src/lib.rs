//! The Charts page: NetEase's charts as cards.

use bern::prelude::*;
use charts_protocol::charts;
use enji_protocol::enji::{self, Detail};
use enji_ui::{
    detail_view, detail_view_props, playlist_card, playlist_card_props, watch_playlist_row,
    watch_playlist_row_props,
};

/// The charts, or the one opened over them.
#[component]
pub fn charts_page(app: enji::Client, charts: charts::Client) -> impl View {
    ui! {
        Stack {
            if app.detail != Detail::Page && !app.detail_default_library && !app.library_page_active {
                detail_view(app: app)
            } else if window.watch {
                ScrollView(restore_key: "watch_charts") {
                    Column(gap: 8, variant: watch_page) {
                        Row(align: center) {
                            Spacer
                            Text(content: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, style: headline, bold: true)
                            Spacer
                        }
                        Column(gap: 4, skeleton: charts.loading) {
                            ForEach(items: charts.charts, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                    }
                }
            } else if window.tv {
                ScrollView(restore_key: "charts") {
                    Column(gap: if window.short { 16 } else { 28 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 24 } else { 32 }) {
                        if window.short {
                            Text(content: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, style: title2, bold: true)
                        }
                        Grid(
                            min_width: if window.short { 144 } else { 280 },
                            gap: if window.short { 18 } else { 36 },
                            cell_ratio: 1,
                            cell_extra: if window.short { 58 } else { 96 },
                            skeleton: charts.loading,
                            skeleton_count: 10
                        ) {
                            ForEach(items: charts.charts, key: id, stagger: 0.03) |list| {
                                playlist_card(app: app, list: list)
                            }
                        }
                    }
                }
            } else {
                ScrollView(restore_key: "charts") {
                    Column(gap: 20, padding: if window.compact { 18 } else { 32 }) {
                        Text(content: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, style: large_title)
                        Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58, skeleton: charts.loading, skeleton_count: 10) {
                            ForEach(items: charts.charts, key: id, stagger: 0.03) |list| {
                                playlist_card(app: app, list: list)
                            }
                        }
                    }
                }
            }
            Watch(value: true) => charts.ensure_loaded()
            Watch(value: true) => app.ensure_online()
        }
    }
}

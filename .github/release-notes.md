## 本次更新

- **音频播放流畅度大幅优化**：将音频解码与节拍分析移出实时音频回调线程，彻底消除播放卡顿；同步完善声道帧对齐、曲末回跳拖拽及音频句柄关闭逻辑，并修复 Rust 1.100.1 编译兼容问题。
- **Mini 浮窗贴边磁吸、置顶保持与 Win10 渲染修复**：新增「设置 → Mini 窗口 → 贴边磁吸」开关（拖动至屏幕工作区边缘自动吸附，按住 `Alt` / `Option` 可临时跳过），覆盖 Windows、macOS 与 Linux X11（GTK / Qt / GPUI）；修复 Windows 无边框置顶浮窗点击任务栏后被压到背后的问题，以及 Windows 10 附属浮窗渲染、拖动黏滞与弹窗/右键菜单明暗适配问题。
- **全应用页内搜索与歌单搜索直显**：支持在歌单、歌手、专辑、本地音乐、播放记录与队列等页面直接筛选歌曲，并支持中英日拼音、罗马音与汉字读音匹配；桌面端歌单页搜索框改为常驻直显（支持 `Cmd/Ctrl+F` 快速聚焦与 `Esc` 一次清空），窄屏操作栏改为自适应换行避免溢出。
- **爱心右键「标为不喜欢」**：主播放栏、Mini 浮窗与手表端爱心按钮新增右键「标为不喜欢」菜单，统一私人漫游不喜欢逻辑，并在普通播放队列中自动移除当前不喜欢曲目并切至下一首。
- **登录凭据加密保存**：接入系统安全凭据存储加密保存网易云音乐登录 Cookie 与多账号凭据。
- **VIP 标识与全屏播放页布局优化**：曲目列表支持显示 VIP 标识并按账号会员状态自适应样式；Windows 与 Linux 全屏播放页顶部控件移至左上角，避免与窗口控制按钮冲突。

## What's new

- **Smoother Audio Playback**: Moved audio decoding and beat analysis off the real-time audio callback thread to eliminate playback stutters, improved channel frame alignment, EOF seek-back handling, and handle teardown, and fixed a Rust 1.100.1 borrow compatibility error.
- **Mini Window Edge Snapping, Taskbar Z-Order & Win10 Fixes**: Added a "Snap to Edges" toggle under Settings → Mini Window (snaps borderless floating windows to monitor work-area edges; hold `Alt` / `Option` to bypass) across Windows, macOS, and Linux X11 (GTK / Qt / GPUI); fixed Windows borderless pinned floating windows falling behind the taskbar on click, and fixed Windows 10 attached-strip rendering, drag stickiness, and dark/light popover & menu theming.
- **In-App Track Filtering & Direct Playlist Search**: Added in-page track filtering across lists with Chinese Pinyin, Japanese romaji/kanji reading, and English matching; desktop playlist pages now show the search field inline with `Cmd/Ctrl+F` focusing and single-`Esc` clearing, and compact action bars wrap cleanly with adaptive flow layout.
- **Right-Click Heart to Dislike**: Added a right-click "Dislike" action to Like buttons on the main bar, Mini window, and Apple Watch, unified Private Roaming dislike handling, and automatically removed disliked tracks from normal playback queues.
- **Encrypted Credential Storage**: Stored login cookies and multi-account credentials encrypted via the platform's system secret store.
- **VIP Badges & Fullscreen Player Layout**: Displayed track VIP badges adapted to account membership state, and moved top controls on Windows and Linux fullscreen player pages to the top-left to stay clear of window caption buttons.

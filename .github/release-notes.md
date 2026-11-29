## 本次更新

- 新增「低性能模式」总开关（位于「设置 → 外观与语言」及手表设置），在检测到低内存设备时首次默认开启并支持手动切换；开启后关闭全局与播放页封面模糊背景、卡片阴影与过渡动效（电视焦点保留纯白边框），将歌词与假名注音降级为逐行高亮，并收紧封面解码色深、采样倍率与内存缓存。
- 升级底层框架至 Bern 0.3.4，带来持久化图片磁盘缓存、下载与解码并发限流、低内存自适应缓存，并优化电视端网格滚动重测、侧栏切换与带注音歌词的渲染性能。
- 修复 Android TV（1080p @ 320dpi）下播放页布局溢出，导致右侧歌词栏与底部播控按钮被裁出屏幕的问题。
- 修复 iOS 暂停播放并退到后台后，系统播放控件仍显示为播放中的问题。

## What's new

- Added a "Low performance mode" toggle (under Settings → Appearance & Language and watch settings), enabled by default on low-RAM devices and manually overridable; when enabled, it disables blurred cover backdrops, card shadows, and transition animations (keeping a clean white focus border on TV), simplifies karaoke and furigana lyrics to line-by-line highlighting, and reduces cover image decode memory and concurrency.
- Upgraded the underlying framework to Bern 0.3.4, adding persistent image disk caching, download/decode concurrency limits, adaptive low-RAM image cache sizing, and rendering optimizations for TV grid scrolling, rail transitions, and ruby-annotated lyrics.
- Fixed a layout overflow on Android TV (1080p @ 320dpi) where the Now Playing screen pushed lyrics and playback controls off screen.
- Fixed iOS system playback controls continuing to show as playing after pausing and moving the app to the background.

## 本次更新

- 新增**自定义快捷键管理**与桌面端**系统级全局快捷键管理**，可在设置页自由录制、修改与重置应用内快捷键及全局播放控制快捷键（#63）。
- 设置页新增**发布版运行日志**面板，支持日志分级高亮、一键复制、自动滚动与日志文件导出，便于排查线上问题。
- 修复迷你窗口长歌词溢出覆盖右侧界面控件的问题，现支持在容器内智能滚动显示。
- 升级底层 Bern 框架（`ffa79cc9`），修复 Android 桌面歌词浮窗设置崩溃（#65）以及 Windows 桌面歌词半透明时阴影与描边透穿发黑的问题。

## What's new

- Added **customizable in-app keyboard shortcuts** and desktop **system-wide global shortcuts**, with full recording, editing, and reset controls in Settings (#63).
- Added a **Release Runtime Logs** panel in Settings supporting level highlighting, copy, auto-scroll, and log file export.
- Fixed long lyrics overflowing onto right-side controls in the mini player window, replacing overflow with smart container-scoped scrolling.
- Upgraded the underlying Bern framework (`ffa79cc9`), fixing the Android floating desktop lyrics settings crash (#65) and dark shadow/stroke bleed-through on translucent Windows desktop lyrics.

## 本次更新

- 新增歌词外观调节与播放页宽屏布局优化：播放页新增「Aa」浮层，支持 5 档歌词字号与左 / 中 / 右 3 档水平对齐切换，并优化宽屏下的居中舞台展示（#52）。
- 歌单页支持一键定位当前正在播放的歌曲位置（#51）。
- 修复 Windows 非 ASCII 用户名下扫码登录二维码无法显示的问题（#48）。
- 修复 Android 登录弹窗内容被横向挤压的问题。
- 底层框架升级至 Bern 0.5.2：内置脚本引擎切换至 QuickJS-NG 并开启发布包体积优化（SwiftUI `-Osize` / WinUI 3 `/GR-`），补齐 tvOS 滚动锚点能力支持，同步修复 macOS 弹层深浅色背景错位、iOS 整窗滑入转场安全区边界、Web 弹层滚动塌缩与全局快捷键重复触发及竖向分隔线撑高等问题。

## What's new

- Added lyrics appearance controls and widescreen player stage layout: new "Aa" popover on the player page with 5 lyrics font size presets, left / center / right horizontal alignment, and a centered widescreen stage (#52).
- Added one-tap locating of the currently playing track inside playlist pages (#51).
- Fixed QR code sign-in failing to render on Windows accounts with non-ASCII usernames (#48).
- Fixed Android sign-in dialog content being compressed horizontally.
- Upgraded the underlying framework to Bern 0.5.2: switched the embedded script engine to QuickJS-NG with release binary size optimizations (SwiftUI `-Osize` and WinUI 3 `/GR-`), enabled `scroll_anchor` support on tvOS, and included fixes for macOS popover light/dark appearance, iOS whole-window transition safe area bounds, Web popover scroll collapse, duplicate global shortcut triggers, and vertical divider stretching.

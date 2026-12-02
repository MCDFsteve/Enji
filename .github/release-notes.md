## 本次更新

- 新增 macOS、Windows（Win11 WinUI 3 与 Win10 XAML Islands 毛玻璃）与 Linux 三大桌面端原生 Mini 播放窗口：支持紧凑无边框置顶主条、鼠标悬停平滑拉出上方实时歌词与下方歌曲信息穿透条、内联音量条与滚轮调音、10 行播放列表抽屉、左右水平拉伸及位置宽度记忆，以及设置页的外观、毛玻璃与文字效果独立配置（感谢 `@hsbbcjaknwi` 在 #46 中的视觉与交互设计）。
- 修复 Windows 10 与 Windows 11 设置页开关未贴右的问题，消除多余右侧留白，使开关与同卡片内的按钮、分段选择器及下拉框右边缘严格对齐。
- 底层框架升级至 Bern 0.3.7（包含跨三端无边框置顶浮窗、附着穿透悬停条、独立窗口深浅色与毛玻璃支持等多项底层增强与修复）。

## What's new

- Added native desktop Mini Player windows for macOS, Windows (Win11 WinUI 3 and Win10 XAML Islands frosted glass), and Linux: features a compact borderless always-on-top bar, smooth hover expansion for an upper live lyrics bar and a lower click-through track info bar, inline volume slider and scroll-wheel volume control, a 10-row queue drawer, horizontal edge resizing with remembered position and width, and independent appearance, frosted glass, and text effect settings (thanks to `@hsbbcjaknwi` for the visual and interaction design in #46).
- Fixed toggles on the Settings page not aligning to the right edge on Windows 10 and Windows 11, removing extra trailing padding so switches line up cleanly with buttons, segmented controls, and dropdowns in the same card.
- Upgraded the underlying framework to Bern 0.3.7 (including cross-platform borderless always-on-top floating windows, attached click-through hover bars, independent window light/dark appearance and frosted glass support, and other enhancements and fixes).

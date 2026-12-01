## 本次更新

- 为 Windows 10（XAML Islands）提供与界面一体的融合标题栏，并修复菜单栏「播放控制」与左上侧栏按钮重合，以及设置二级页返回按钮被遮挡无法点击的问题。
- 修复 Windows 10 关闭窗口留在后台时，任务栏残留 `DesktopWindowXamlSource` 幽灵窗与点击任务栏图标无法重新唤起的问题。
- 修复 Windows、Android 与 WebUI 下搜索相关音乐后结果列表无法滚动的问题，并按每次搜索独立管理滚动位置（重新搜索新词不再复用旧滚动偏移）。
- 加固 Android 音频输出稳定性：阻塞写入异常时自动重建 `AudioTrack`，重建时刷新设备原生采样率并无缝重采样适配，同时修复 USB 独占流恢复失败时的自动重建与回落逻辑。
- 底层框架升级至 Bern 0.3.6（包含全端图片切换防闪烁、macOS 沉浸窗口红绿灯对齐与两段式 Tooltip 等多项优化）。

## What's new

- Added a unified custom title bar integrated with the interface on Windows 10 (XAML Islands), and fixed the Playback menu overlapping the top-left sidebar toggle as well as the Settings subpage back button being covered and unclickable.
- Fixed an issue on Windows 10 where closing the window to stay in the background left a ghost `DesktopWindowXamlSource` taskbar entry and prevented reopening the window by clicking the taskbar icon.
- Fixed search result lists failing to scroll on Windows, Android, and WebUI, and isolated scroll positions per search query so starting a new search no longer reuses the previous scroll offset.
- Hardened Android audio output stability: automatically recreates `AudioTrack` on blocking write failures, refreshes the device's native sample rate with seamless resampling on rebuild, and fixes automatic rebuild and fallback when USB exclusive stream recovery fails.
- Upgraded the underlying framework to Bern 0.3.6 (including flicker-free image transitions across platforms, macOS immersive window traffic light alignment, and two-stage tooltips).

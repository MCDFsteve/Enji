## 本次更新

- **主窗口位置与尺寸记忆**：关闭、最小化或退到后台托盘后重新打开应用，主窗口自动恢复上次的位置、宽高与最大化状态（覆盖 Windows、macOS 与 Linux 三套桌面界面），并在屏幕工作区变化时自动夹紧至可见范围内，不再固定重置回左上角。
- **歌词页滚轮滑动去模糊修复**：修复 `0.8.0`–`0.8.2` 在歌词页滚动浏览时非当前行歌词无法去除景深模糊的回归问题，并优化 Windows 10/11 传统离散鼠标滚轮（含关闭系统平滑滚动动画场景）下的手动浏览态识别与停滚自动回位体验。

## What's new

- **Main Window Position & Size Memory**: Reopening the app after quitting, minimizing, or closing to the background tray now restores the main window's previous position, dimensions, and maximized state across Windows, macOS, and all three Linux desktop UIs, automatically clamping to the monitor work area instead of resetting to the top-left corner.
- **Lyrics Scroll Unblurring Fix**: Fixed a regression in `0.8.0`–`0.8.2` where scrolling on the lyrics page failed to clear depth blur on non-current lyric lines, and improved manual-browsing detection and auto-return behavior for discrete mouse wheels on Windows 10/11 (including when smooth scrolling animations are turned off).

## 本次更新

- 设置页新增「WebUI」开关与管理入口，桌面端与移动端打包内置 WebUI，开启后可通过局域网浏览器访问并远程控制播放。
- 优化长歌单加载体验：支持首屏秒开、后台流式增量补齐、磁盘缓存复用以及曲目增删时的增量更新。
- 切换页面及进出歌单、专辑、歌手详情页后保留原页面的滚动位置（同步升级底层框架至 Bern 0.3.5）。
- 桌面端底部播放栏的音量滑条改用 0–100% 百分比刻度，并在旁侧实时显示具体百分比数值。
- 优化日语歌词假名标注，按词素边界拆分不相关的相邻汉字，同时完整保留熟字训与特殊读音。
- Android 共享音频输出改用原生 AudioTrack 并向系统广播音频会话，兼容系统级与第三方音效均衡器。
- 修复重启应用后心动模式重置为顺序播放的问题。

## What's new

- Added a WebUI toggle and management options in Settings, with WebUI bundled across desktop and mobile builds so you can open and control Enji from any browser on your local network.
- Improved loading speed for large playlists with instant first-screen display, background streaming incremental loading, disk caching, and incremental diff updates when tracks are added or removed.
- Preserved scroll positions when switching views or navigating into and back from playlist, album, and artist detail pages (along with upgrading the underlying framework to Bern 0.3.5).
- Updated the desktop player bar volume slider to use a 0–100% scale and display the exact percentage beside it.
- Improved Japanese furigana annotations by splitting unrelated adjacent kanji along morpheme boundaries while preserving jukujikun and irregular readings.
- Switched Android shared audio output to native `AudioTrack` and broadcast the audio session to the system for compatibility with system and third-party audio effects and equalizers.
- Fixed Heart Mode resetting to sequential playback after restarting the app.

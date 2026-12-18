## 本次更新

- 升级底层框架至 **Bern 0.7.1**，全面带入 macOS、Windows、Linux（GTK 4 / Qt 6 / GPUI）、iOS、Android 与 Web 六端的低延迟与低内存优化，进一步压低冷启动内存并延迟初始化音频与网络资源。
- 修复在 48 kHz 输出设备（如 USB DAC、macOS/Windows/移动端常见音频设备）播放 44.1 kHz 歌曲时出现周期性毛刺感与轻微爆音的问题：全端音频链路新增 `TrackQueue` 保持重采样连续，并调整队列初始化顺序，补充完整 `Sink -> TrackQueue -> DynamicMixer` 回归测试（#62）。
- 新增「海外 IP 播放（`realIP`）」开关及可选自定义国内 IP 设置，支持自动随机国内 IP 或指定 IP，覆盖所有网易云音乐接口请求（#61）。
- 接入插件镜像加速客户端，并补齐插件包下载与安装的 SHA-256 完整性校验。
- 修复设置默认歌单后切换到「我的」标签页会短暂闪现原界面的问题，并在关于页新增外部 AI 提示词一键复制按钮。

## What's new

- Upgraded the underlying framework to **Bern 0.7.1**, bringing six-backend low-latency and low-memory optimizations across macOS, Windows, Linux (GTK 4 / Qt 6 / GPUI), iOS, Android, and Web, along with lazy cold-start audio and resource initialization.
- Fixed periodic resampling crackles and subtle clicks when playing 44.1 kHz tracks on 48 kHz output devices across all platforms by introducing `TrackQueue` for continuous resampling, populating the sink before attaching it to the mixer, and adding a full `Sink -> TrackQueue -> DynamicMixer` regression test (#62).
- Added an **Overseas IP Playback (`realIP`)** toggle with optional custom China IP support (automatically using a random Chinese IP when left blank) across all NetEase Cloud Music requests (#61).
- Integrated the plugin marketplace mirror acceleration client with SHA-256 integrity verification for downloaded plugin packages.
- Fixed a brief flash of the default Library view when switching to "My" with a default playlist configured, and added a one-click external AI prompt copy button on the About page.

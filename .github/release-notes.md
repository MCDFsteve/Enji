## 本次更新

- 新增歌曲与歌词复制菜单：所有歌曲右键菜单（列表、播放记录、听歌排行、播放队列等）新增「复制歌曲名」与「复制歌手名」；歌词页面支持右键或长按任意一句歌词，快速「复制歌词原文」或「复制歌词翻译」（当该句包含翻译时显示）。
- 支持多账号切换、个人资料与歌单编辑，以及动态头像与动态歌单封面（全六端原生动态 WebP 播放与直传）（#53）。
- 新增全平台与移动端定时关闭功能（#56）。
- 外观设置新增封面光效开关并覆盖全部封面视图（#57）。
- 修复 iPad 播放页顶栏按钮落入安全区与点击热区偏小的问题（#55）。
- 修复切歌时歌词滚动索引与浏览态未同步复位的问题，并修复安卓端歌词列表初始定位死锁（#49）。
- 修复响度归一化缓存复用、时长校验、192kHz 采样率处理与峰值软限幅问题（#54）。
- 底层框架升级至 Bern 0.6.1：Windows 默认安装包切换为标准免 UAC 用户级 `.msi`（动态 CRT + App-Local 微软官方运行库 + 完整 PE 元数据），显著降低 Windows 安全中心误报；同步包含 Apple ImageIO 动态 WebP 帧游标修复、WinUI 3 浮层顶栏/工具栏对齐与多端稳定性优化。

## What's new

- Added copy context menus for songs and lyrics: song context menus across lists, history, top tracks, and queue now include "Copy Song Name" and "Copy Artist Name"; right-clicking or long-pressing any lyric line opens a menu with "Copy Lyric" and (when available) "Copy Translation".
- Added multi-account switching, profile and playlist editing, and animated avatar/cover upload & native multi-frame WebP playback across all platforms (#53).
- Added sleep timer support across desktop and mobile platforms (#56).
- Added a cover glow toggle in Appearance settings covering all cover views (#57).
- Fixed iPad player header buttons overlapping the safe area and expanded touch hit targets (#55).
- Fixed lyrics scroll position and browsing state not resetting on track changes, and fixed Android lyrics scroll initialization deadlock (#49).
- Fixed loudness normalization cache reuse, duration validation, 192 kHz handling, and peak soft-limiting (#54).
- Upgraded the underlying framework to Bern 0.6.1: Windows default packaging now uses a standard UAC-free per-user `.msi` installer with dynamic CRT, App-Local Microsoft VC++ runtime DLLs, and full PE metadata to reduce Windows Security false positives, alongside Apple ImageIO animated WebP cursor fixes and WinUI 3 overlay header alignment fixes.

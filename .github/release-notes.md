## 本次更新

- 修复桌面端（macOS / Windows / Linux）切换系统音频输出设备时声音停留在旧设备的问题：实时跟随系统默认输出设备无缝切换，并支持设备拔出断连与全部拔空后的自动挂起恢复（#44）。
- 修复桌面端侧边栏调整宽度重启后不记忆的问题，并同步支持 Linux（GTK 4）原生侧边栏边缘拖拽调宽与重启恢复（#37）。
- 新增自定义字体设置：支持分别自定义「界面字体」「歌词字体（含播放页、Mini 窗口与桌面歌词浮层）」「歌曲与作者字体」，支持搜索选择系统已安装字体、导入外部 `.ttf` / `.otf` / `.ttc` 字体文件及删除回退默认（#38）。
- 新增「搜索用户」分类与独立用户主页：展示用户基本信息、创建的歌单、收藏的歌单与公开听歌排行，并支持点击歌单创建者直接跳转用户主页（#39）。
- 设置页底部版本卡片新增「检查更新」与「GitHub」入口，手动检查新版本并弹出更新日志与下载跳转（#40）。
- 全平台统一支持在本地音乐的长按 / 右键菜单中直接删除 Enji 下载到本地的歌曲（同步清理音频、同名 `.lrc` 歌词与下载索引，含二次确认与播放中句柄释放）（#43）。
- 新增本地音乐自动扫描：Android 支持全盘授权扫描本机共享存储，桌面端首次自动纳入系统音乐目录并提供一键扫描用户目录（内置系统/缓存噪点目录排除与短音频过滤，保留手动添加文件夹）（#47）。
- 底层框架升级至 Bern 0.4.0。

## What's new

- Fixed desktop (macOS / Windows / Linux) audio output staying on the previous device after switching the system default output: now switches seamlessly on default-device changes and automatically recovers after unplug/replug or stream errors (#44).
- Fixed desktop sidebar width not being remembered across restarts, and added native edge-drag sidebar resizing with persistence on Linux (GTK 4) (#37).
- Added custom typography settings: independently customize UI font, lyrics font (including in-app lyrics, Mini Player lyrics, and desktop floating lyrics), and track/artist font using searchable system fonts or imported `.ttf` / `.otf` / `.ttc` font files with removal and fallback to default (#38).
- Added User search and a dedicated user profile page displaying profile info, created/subscribed playlists, and public listening rankings, plus clickable playlist creators (#39).
- Added "Check for Updates" (with a changelog modal and GitHub release link when a newer version is available) and a "GitHub" shortcut to the version card in Settings (#40).
- Added deletion of Enji-downloaded local tracks from the song context menu across all platforms (removing the audio file, companion `.lrc`, and download index with confirmation and safe handle release during playback) (#43).
- Added automatic local music scanning: full-storage scanning on Android (with system/cache exclusions and short-clip filtering) and automatic default Music folder seeding plus one-click user-directory scanning on desktop while keeping manual folder management (#47).
- Upgraded the underlying framework to Bern 0.4.0.

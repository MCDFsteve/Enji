## 本次更新

- 在「我的歌单」页面新增**收藏的专辑**展示，支持直接浏览与进入已收藏的专辑（#67）。
- 修复 macOS 启动时注册全局快捷键与主线程互相等待导致的启动卡死、窗口不出现问题：首次同步与退出注销改为非阻塞排队执行，设置页改键仍保留同步冲突检测（#68）。
- 升级底层框架至最新 **Bern 主干**（`3f9f9d88`，基于 `0.7.4`），同步带入全局快捷键非阻塞注册与唤醒器保护、窄容器布局约束对齐、虚拟列表首屏估算修复以及运行时动态配色与 KDE 色板优先级改进。

## What's new

- Added **Collected Albums** to the "My Playlists" page so saved albums can be browsed and opened directly (#67).
- Fixed a macOS startup deadlock where registering global shortcuts waited on the main queue while the main thread waited for engine initialization, switching initial sync and shutdown cleanup to non-blocking registration while keeping synchronous conflict checks in Settings (#68).
- Upgraded the underlying framework to the latest **Bern** (`3f9f9d88`, built on `0.7.4`), bringing non-blocking global shortcut registration with waker preservation, narrow-container layout fixes, virtual list prefix sizing fixes, runtime dynamic color toggling, and KDE palette priority improvements.

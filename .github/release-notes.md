## 本次更新

- **全端在线更新与双节点镜像加速**：新增应用内检查与下载更新（支持启动静默检查开关、侧栏更新角标及带进度/取消/后台下载的更新弹窗）；接入国内（CN）→ 日本（JP）→ GitHub 多源自动回退、Ed25519 清单验签、SHA-256 完整性校验与断点续传；Windows（zip / msi）、macOS（dmg）、Linux（AppImage / tar.xz / deb）支持端内下载后一键重启更新，Android 支持端内下载并唤起安装器，iOS 支持下载 IPA 至「文件」或调用系统分享。
- **本地歌单与本地喜欢**：新增「本地喜欢」与自建本地歌单，未登录或离线状态下也可在「我的」页面创建和管理本地歌单、收藏歌曲，并修复未登录态新建歌单按钮控件 ID 重复的问题。
- **本地音乐扫描与曲库稳定性增强**：优化 Android 全盘与桌面主目录扫描过滤规则，避免误跳过用户音乐子目录并覆盖常见聊天软件下载目录；升级文件指纹为头/中/尾分段哈希并支持内容格式嗅探，消除同专辑大图封面导致的曲目碰撞与扩展名不符问题；串行化封面解码并限制单张内嵌封面大小，降低移动端扫描内存峰值。
- **界面提示修复**：修复复制 AI 提示词等操作后，关闭或最小化主窗口再从托盘重新打开时短暂 Toast 提示持续残留的问题。

## What's new

- **In-App Online Updates & Dual-Node Mirrors**: Added in-app update checking and downloading (with a silent startup check toggle, sidebar update badge, and a progress/cancel/background-download modal); supports automatic CN → JP → GitHub fallback, Ed25519 signed manifest verification, SHA-256 integrity checks, and resumable downloads; supports in-app download and restart-to-update on Windows (zip/msi), macOS (dmg), and Linux (AppImage/tar.xz/deb), direct installer handoff on Android, and downloading the IPA to Files or sharing on iOS.
- **Local Playlists & Local Likes**: Added Local Likes and custom local playlists so users can create, manage, and favorite tracks in the Mine page even when signed out or offline, and fixed a duplicate control ID on the signed-out new-playlist button.
- **Local Library Scanning & Stability**: Refined Android storage and desktop home directory scan exclusions so user music subfolders and common chat download folders are discovered properly; upgraded file fingerprinting to head/mid/tail chunk hashing with container content sniffing to prevent same-album cover collisions and mismatched-extension failures; serialized cover thumbnail decoding with a size cap to prevent mobile RAM spikes.
- **Toast Cleanup Fix**: Fixed transient toast notifications (such as after copying an AI prompt) persisting when closing/minimizing the main window and reopening it from the tray.

## 本次更新

- **高解析音质与全景声支持**：新增高清臻音、超清母带、沉浸环绕声及臻音全景声（AV3A，按需加载解码规范数据）支持，并按实际返回档位准确显示采样率。
- **在线歌曲持久缓存**：支持将已完整播放的在线歌曲按实际音质档位持久缓存至本地，后台自动按 LRU 策略清理空间，重播更流畅省流。
- **Apple TV 与 Android TV 电视端全面重构**：重构 10-foot 客厅卡片密度、过扫描安全边距与横向货架浏览；新增底部悬浮 MiniPlayer、遥控器全局播放/暂停、Android TV 模态悬浮侧边栏与 D-pad 进度条拖拽、可滚动点击跳转歌词/队列切换、曲目行显式操作菜单以及「手机扫码点歌」局域网二维码弹窗；接入 tvOS 系统媒体中心与全宽设置导航行。
- **Linux 多桌面发行包与体验增强**：Linux 发行版细分为 `linux-gtk(gnome)`、`linux-qt(kde)` 与 `linux-md3e(niri)` 并新增 x64 / arm64 AppImage；补齐 Qt / GPUI 桌面歌词悬浮窗与内置网页能力，修复 GTK 菜单栏融合显示。
- **播放与日常交互优化**：全屏播放与歌词页面播放时自动阻止系统熄屏；支持长按喜欢直接加入歌单、评论复制、私人漫游单曲循环，并统一设置页标题边距。
- **听歌记录与年度报告修复**：修复听歌记录上报至网易云音乐的问题；彻底修复 iOS 年度听歌报告无声及 iPad 端版本拦截问题。

## What's new

- **Hi-Res Audio & Vivid Spatial Audio**: Added support for Hi-Res / JYEFFECT, Super Master (JYMaster), Immersive Surround (Sky), and Vivid Spatial Audio (AV3A, with on-demand specification loading), displaying accurate sample rates for the actual delivered tier.
- **Persistent Online Song Cache**: Caches fully downloaded online tracks by their actual audio tier with background LRU eviction for smoother repeat playback.
- **Apple TV & Android TV Overhaul**: Redesigned 10-foot card density, overscan safe margins, and horizontal shelves; added floating MiniPlayer (`TabAccessory`), global remote Play/Pause, Android TV modal overlay navigation rail and D-pad progress scrubbing, scrollable seekable lyrics & queue switcher, explicit per-track action menus, scannable LAN "Phone Control" QR modal, tvOS Now Playing Center integration, and full-width tvOS Settings rows.
- **Linux Desktop Variants & AppImage**: Split Linux packages into `linux-gtk(gnome)`, `linux-qt(kde)`, and `linux-md3e(niri)` with new x64 and arm64 AppImages; enabled Qt/GPUI floating desktop lyrics and embedded WebView support, and refined GTK SplitView header integration.
- **Playback & Everyday Polish**: Keep screen awake while playing in full-screen player and lyrics views; added long-press Like to add to playlists, comment copying, Private Roaming single-track repeat, and aligned Settings page title margins.
- **Scrobbling & Annual Report Fixes**: Fixed listening history scrobbling (`eapi/feedback/weblog`); fully resolved silent playback on the iOS annual listening report and iPad version blocking.

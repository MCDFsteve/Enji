## 本次更新

- 升级底层框架至 Bern 0.7.0，同步升级 Rust 工具链至 1.100。
- 优化高刷新率屏幕下的交互流畅度、页面切换响应与内存占用：减少冗余状态同步与列表重建，排行榜与热搜改为按需加载，显著降低 Windows 端运行与空闲时的内存占用。
- 修复暂停状态下拖动播放进度条时，播放时间与歌词高亮不立即同步更新的问题。
- Windows `.msi` 安装包新增原生安装目录向导，并自动记住自定义安装路径供后续覆盖升级直接复用。
- 修复 Windows 端 Mini 窗口拖动卡死与松手粘滞跟随、切页转场动画丢失、窗口首次启动时标题栏图标误入失活半透明态以及覆盖页顶栏与顶部控制键错位等问题。

## What's new

- Upgraded the underlying framework to Bern 0.7.0 and aligned the Rust toolchain to 1.100.
- Improved high-refresh-rate smoothness, page-switch latency, and memory footprint: reduced redundant state sync and list rebuilds, switched Charts and hot search to on-demand loading, and significantly lowered active and idle memory usage on Windows.
- Fixed dragging the seek bar while paused not immediately updating the displayed playback position and highlighted lyrics.
- Added a native Windows `.msi` install directory wizard that automatically remembers custom install paths across subsequent in-place upgrades.
- Fixed Windows Mini window drag freezes and sticky follow-through, missing page-switch transitions, inactive titlebar icon opacity on initial launch, and overlay page header misalignment with window caption controls.

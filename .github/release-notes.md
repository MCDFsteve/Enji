## 本次更新

- 升级底层框架至 Bern 0.6.2，修复 Windows `.msi` 安装包在双击覆盖安装时偶发 Windows Installer Error 2349 安装失败的问题，并移除安装过程约 40 秒的系统还原点卡顿。
- 全面支持使用新版 `.msi` 直接原地覆盖升级旧版单文件 `-setup.exe` 与历史 `.msi` 安装：自动校验文件版本与哈希替换新版主程序及运行库，并自动清理旧版遗留的 `uninstall.exe` 与系统“设置 > 应用”重复卸载项。
- 修复 Windows 端嵌套通顶覆盖层被外层标题栏下推及窗口失活时标题栏图标异常半透明的问题。

## What's new

- Upgraded the underlying framework to Bern 0.6.2, fixing Windows Installer Error 2349 failures during interactive `.msi` installations and removing the 40-second System Restore Point stall.
- Enabled seamless in-place `.msi` upgrades over both legacy single-file `-setup.exe` installers and earlier `.msi` packages: PE file versions and hashes now replace older executables cleanly while removing legacy `uninstall.exe` and duplicate Settings > Apps entries.
- Fixed Windows nested edge-to-edge overlay pages being pushed down by the outer title bar and preserved titlebar icon opacity when the window is inactive.

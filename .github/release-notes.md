## 本次更新

- 修复个人页面在新年份上线年度听歌报告后只更新听歌时长、不显示年度报告入口的问题：改为通过网易云接口动态发现最新及历年年度听歌报告真实地址（配合本地缓存与兜底探测），打开报告时直接使用动态解析到的地址，不再依赖单一硬编码 URL。

## What's new

- Fixed the Account page updating listening hours for a new year without showing its annual report entry: annual listening report URLs for the latest and past years are now discovered dynamically from NetEase APIs (with local caching and fallback probing), and opening a report uses the resolved URL instead of a single hardcoded template.

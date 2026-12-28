# 在线歌曲持久缓存

日期：2026-12-28。基于 `bccef10`（PR #73/#74 合入后的 main）。

## 为什么这样做

需求（issue #72）：未下载的在线歌曲重复播放时，不再每次重新下载。

核心设计约束与踩坑经验：

- **缓存键是「歌曲 id + 服务端实际返回的 level + 实际 type」**，不是请求的档位。请求 Hi-Res 被风控/降档成 320k MP3 时，不能把它当无损缓存；反过来选了标准也不能偷用缓存里更高档的文件。Enji 里只有 `level`/`type` 匹配已知档位表（mp3 只配 standard/higher/exhigh，flac 配 lossless/hires/jyeffect/jymaster/sky，av3a 只配 vivid）且响应 `id` 匹配才会缓存或复用。
- **不缓存签名 URL**：地址会过期/轮换。只存字节 + 一份 `<id>-<level>.json` 旁注（`level/type/br/sr/size/file`），回放时格式行仍用本次接口返回的实际档位。
- **半截文件不能变成缓存，也不提前删除仍在读的流文件**：下载写进本次独有的数据文件，底层由 `Stream::new_at` 的托管 `TempStreamFile` 管理生命周期；完整收到后**最后写旁注**（原子 rename）并置 `keep = true`，旁注是唯一提交标记。未完成、取消、失败、试听片段、非整包或长度不符都不提交，待所有 `Stream`/`Reader`/`CompleteReader` 释放句柄后自动删除数据文件，避免打断正在播放或响度分析的读取，也避免 Windows 上句柄未关导致删除失败。
- **文件名来自接口也不能当路径用**：数据文件名只由本模块生成，读取旁注里的 `file` 之前逐字符校验（无 `/`、`\`、`..`，不以点开头，且必须以 `<id>-<level>-` 开头并以 `.<kind>` 结尾）。
- **LRU 只看实际播放**：命中播放时用写方式打开数据文件更新 mtime（只读句柄在 macOS 上改不了 mtime），检查/预取不 touch；`pending.commit` 新建的文件自然最新。
- **目录扫描/淘汰不在播放路径且无 TOCTOU 竞态**：每个 `Cache` 实例持有独立的预算与 `in_flight` 弱引用登记表；全局缓存在提交超限时起 `enji-song-cache` 线程扫描并清到 3/4。后台清理删除候选孤儿前，在 `in_flight` 锁内先确认无活跃句柄再重查磁盘旁注，避免误删并发 `begin` 或刚 `commit` 的文件，也不删 1 小时内的 `.tmp` 与非缓存命名文件。
- **大文件**：单曲超过总量 1/4 不缓存（`begin` 与 `commit` 双重校验，超出按普通临时磁盘流播）；Enji 常规在线流本身已采用 `stream-cache/` 临时磁盘文件 + 64 KiB 读窗，持久化缓存直接写入缓存数据文件无额外拷贝，AV3A 下载完的 `.av3a` 也能直接按本地文件打开。
- **缓存 ≠ 下载**：缓存放在各平台系统缓存目录的 `song-cache/`（`store::cache_dir()`：Apple `Library/Caches`、Android `cacheDir`、Windows `AppData/Local`、Linux `~/.cache`），与 `Music/Enji` 的下载库、下载索引无关；文件存在不代表当前账号能播放，缓存命中前仍先校验 `song_url` 返回有效播放地址，再比对服务端当下实际给的 `level/type/size`（大小变了就视为过期，走网络刷新并在新提交后清理旧数据文件）。
- 旁注覆盖写是「写临时 JSON → 原子 rename」；Windows 上目标文件被占用导致 rename 失败时先删旧文件再 rename 一次。

## 实现

- `modules/enji/kit/src/store.rs` / `modules/enji/core/src/store.rs`：新增 `store::cache_dir()`，各平台落入系统缓存目录。
- `modules/enji/core/src/song_cache.rs`：`Cache::{lookup, begin, prune}`、`Pending::commit`、`served(id, data)`、`keepable`/`safe_data_name`、总量常量 `LIMIT_BYTES = 2 GiB`（单曲上限 `limit/4`，淘汰到 `limit/4*3`），实例隔离的 `in_flight` / 预算与 `cleanup_at_startup()`。
- `audio.rs`：`Stream::new_at(path, total, keep)`——写入指定缓存文件并由 `TempStreamFile` 在全部句柄关闭后按 `keep` 标志决定保留或删除；`Stream::is_complete` 放宽到 `pub(crate)`。
- `net.rs::start_online`：先校验 `song_url` 返回有效播放地址，再查缓存（`!preview && served` 命中则直接 `Job::Ready` + `Job::SourceComplete`，不再 GET 音频地址）；未命中才 GET 音频并按 `whole` 创建缓存流，完整 EOF 后 `commit`，未提交则随流句柄关闭自动清理。音频下载仍可边下边播。
- 文档：README 中英文新增「在线歌曲缓存」一条。

## 验证

单元测试（`cargo test -p enji-core --lib`，233 passed，4 ignored）：

- `only_known_levels_with_matching_extensions_are_kept`、`served_takes_the_answer_and_rejects_unknown_answers`：未知/错配档位与类型不缓存（如 `hires+mp3`、`vivid+flac`、空 level）。
- `file_names_from_an_answer_are_never_paths`：`../`、绝对路径、点文件、空格等全部拒绝。
- `a_committed_song_is_looked_up_and_read_back`：commit → lookup → 读回字节；档位/类型/期望大小/歌曲 id 任一不符都 miss。
- `an_incomplete_or_mismatched_download_is_never_kept`：长度不符的流 commit 失败、Drop 删数据文件、磁盘大小与旁注不符不命中。
- `prune_drops_orphans_and_the_least_recently_played`：清理无旁注孤儿与坏旁注；5×10 字节在 40 字节上限下按 mtime 淘汰最旧两条，剩 30。
- `a_lookup_touches_mtime_only_when_played`：查命中才更新 mtime。
- `a_song_bigger_than_a_quarter_of_the_cache_is_not_kept`（单曲上限边界）。
- `av3a` 之前的测试仍通过；`cargo check --workspace` 通过。

线上实测（忽略测试，使用本机已登录 cookie，临时目录不碰正式缓存）：

```
ENJI_LIVE_CACHE=1 ENJI_SONG=16431842 ENJI_LIVE_CACHE_LEVEL=jyeffect \
  cargo test -p enji-core --lib live_cache -- --ignored --nocapture
```

```
cached jyeffect flac (91446157 bytes, downloaded in 9.01s) and read 16 bytes back
```

即：请求 `jyeffect` 拿到 91,446,157 字节的 96 kHz FLAC → 写入缓存数据文件并提交旁注 → 再以相同的 served level/type/size 查找命中并从缓存读到字节；换档（`standard`）不会误中这条。

### 资源开销实测（本机 macOS，歌曲 16431842，jyeffect 91,446,157 字节，96 kHz FLAC）

```
ENJI_LIVE_CACHE_METRICS=1 ENJI_SONG=16431842 ENJI_LIVE_CACHE_LEVEL=jyeffect \
  cargo test -p enji-core --lib measures_disk_and_network_savings -- --ignored --nocapture
```

```
no-cache play 1: api=1 (226.22ms), audio GET=1, audio bytes=91446157, disk=4381 writes/91446157B temp file, read=91446157B, temp deleted=true, download+read=10.50s
no-cache play 2: api=1 (108.99ms), audio GET=1, audio bytes=91446157, disk=4619 writes/91446157B temp file, read=91446157B, temp deleted=true, download+read=10.38s
cache play 1: api=1 (74.47ms), audio GET=1, audio bytes=91446157, disk=4506 writes/91446157B data file + sidecar [("16431842-jyeffect-18f54c19c5de9bd8-0.flac", 91446157), ("16431842-jyeffect.json", 125)], read=91446157B, download+commit+read=10.62s
cache play 2: api=1 (68.25ms), audio GET=0, audio bytes=0, disk writes=0, lookup=1.20ms, read=91446157B, lookup+read=24.37ms
```

- 无缓存每次重播：1 次 CDN HTTPS GET、91,446,157 B 下行、约 4.4–4.6 千次 write 把 91.4 MB 写进临时文件、再读 91.4 MB、结束后删除；下载+读完 10.4–10.5 s。
- 有缓存首播：同样一次下载并写入缓存数据文件（直接写，无额外临时文件拷贝），旁注 JSON 125 B 原子提交；10.62 s。
- 有缓存重播：仅一次 `song_url`（约 68 ms 的 KB 级 JSON），audio GET=0、音频字节=0、内容写盘=0，lookup 1.20 ms，读完全部 91.4 MB 24.37 ms（对比 10.4 s）。
- 即每次重复播放省掉：一条到 CDN 的 HTTPS 请求与 ~91.4 MB 下行、约 4400–4600 次文件内容写系统调用 / 91.4 MB 闪存写、临时文件 create+unlink；保留一次 `song_url` 小请求。
- chunk 数与系统 write 次数接近 1:1（`Stream::push` 每次一块一次 `write_all`）；命中时无 push，因此这里报 0。

## 限制与未覆盖

- 缓存总量暂时固定 2 GiB，没有 UI 设置项（后续可加设置）；`song-cache/` 目录可在系统中手动删。
- 命中时仍调用一次 `song_url`（接口小请求）来确定这次服务端实际给的档位/类型与 size，不探测离线；音频流量为 0。
- 缓存内容是明文音频文件，未加密；目录在平台系统缓存目录的 `song-cache/` 内。
- 未在 Windows 实机验证「打开中的文件改名/删除」分支（代码按平台做了重试与跳过，Linux/macOS 的单测覆盖了主路径）；未覆盖真实 App UI 内的两次播放（核心里由 `start_online` 串起，已用线上缓存测试覆盖同逻辑的数据路径）。

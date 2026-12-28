# 音质档位：请求、服务端实际返回与解码

日期：2026-12-28。基于 Enji 0.7.7 的本地分支。

## 验证方式

- 单元测试：`cargo test -p enji-core --lib`。覆盖八档到服务端 `level` 的映射、请求体（无损档 `encodeType=flac`、其余 `mp3`；`sky` 加 `immerseType=ste`）、增强档的 Android 客户端字段与 UA、以及格式行。
- 线上实测走生产代码路径 `net::song_url`（不是另写的探测脚本）：

  ```
  ENJI_LIVE_QUALITY=1 ENJI_SONG=16431842 \
    cargo test -p enji-core --lib live_quality -- --ignored --nocapture
  ```

  使用本机 Enji 已登录的黑胶 VIP（非 SVIP）账号读取 cookie；输出只含档位、编码、码率、采样率、字节数，不含 cookie、签名 URL 或账号信息。
- 真实文件：用服务返回的地址取第一段 3 MiB，`ffprobe` 核对 FLAC 的采样率、位深与声道；再用 Enji 自己的 `TrackDecoder`（symphonia 0.5.5 + flac）解码该段。
- 192 kHz 解码：本机账号无 SVIP 权益，取不到 `jymaster` 的 192 kHz 文件；用 FFmpeg 生成 192 kHz / 24 bit / 双声道 FLAC，交给同一个 `TrackDecoder` 解码，确认该档的采样率与位深可正常解出。

## 实测结果

### 歌曲 16431842（有 `je` / `jm` / `sk` / `vi` 文件）

| 请求 level | 服务返回 level | 编码 | 码率 | 采样率 | 格式行显示的字符串 |
| --- | --- | --- | --- | --- | --- |
| standard | standard | mp3 | 128002 | 44100 | `MP3 · 128 kbps · 44.1 kHz` |
| higher | higher | mp3 | 192002 | 44100 | `MP3 · 192 kbps · 44.1 kHz` |
| exhigh | exhigh | mp3 | 320002 | 44100 | `MP3 · 320 kbps · 44.1 kHz` |
| lossless | lossless | flac | 1027934 | 44100 | `FLAC · 1027 kbps · 44.1 kHz` |
| hires | lossless | flac | 1027934 | 44100 | `FLAC · 1027 kbps · 44.1 kHz` |
| jyeffect | jyeffect | flac | 3139782 | 96000 | `FLAC · 3139 kbps · 96 kHz` |
| jymaster | jyeffect | flac | 3139782 | 96000 | `FLAC · 3139 kbps · 96 kHz` |
| sky | jyeffect | flac | 3139782 | 96000 | `FLAC · 3139 kbps · 96 kHz` |

歌曲 28059417 的结果结构相同（无损/48 kHz，`jyeffect` 96 kHz）。歌曲 2652820720 在本次账号上各档都无地址（不可播放），不参与音质判断。

### 结论

- 新增三档中，`jyeffect`（高清臻音）在本账号即可取到 96 kHz FLAC；`jymaster`（超清母带）与 `sky`（沉浸环绕声）在没有对应会员权益时由服务降为 `jyeffect`。响应里的 `level` 字段如实写的是 `jyeffect`，播放页格式行显示实际 96 kHz，不把请求档位当结果。
- `hires` 因该曲没有普通 HR 文件而返回 44.1 kHz 无损；格式行现在写出采样率，因此能看出实际不是 HR。
- `sky` 请求固定加 `immerseType=ste`：服务默认给 5.1，Enji 输出为立体声，必须取立体声渲染。
- 增强档用 Android 客户端字段（`os=android; appver=9.5.61`，其余沿用桌面配置），仅在该次请求的 header 里生效；共享客户端与登录 cookie 不变。

## 解码核对

- 服务返回的 `jymaster`→`jyeffect` 流前 3 MiB：`ffprobe` 报告 `flac / 96000 Hz / 2ch / 24 bit`；Enji `TrackDecoder` 解出 96 kHz、24 bit、双声道、109 个 packet / 892928 帧（到截断处止）。
- 生成的 192 kHz / 24 bit / 双声道 FLAC：`TrackDecoder` 解出 192 kHz、24 bit、双声道，连续 400 个 packet 无错误。
- 本机账号为 VIP 而非 SVIP，`jymaster` 192 kHz 与 `sky` 立体声文件的线上返回未能在本次复验；相关请求配置与解码能力已分别验证。

## 未加入

- 臻音全景声（`vivid`，AV3A）：Enji 的解码栈（symphonia）没有 AV3A 解码器，请求了也无法播放，因此不加入选择列表。

# 音质档位：请求、服务端实际返回与解码

日期：2026-12-28。基于 Enji 0.7.7 的本地分支。

## 请求配置

- 无损档（lossless / hires / jyeffect / jymaster / sky）`encodeType=flac`，其余档 `encodeType=mp3`。
- `sky` 固定加 `immerseType=ste`，取立体声渲染；服务默认给 5.1。
- 增强档（jyeffect / jymaster / sky）使用一致的 Android 客户端指纹：header 带 `os=android; appver=9.5.61; osver=14; channel=xiaomi`，User-Agent 同步用 Android 客户端；其余档保持桌面配置。只作用于这一次播放地址请求，共享 ApiClient 和登录 cookie 不变。
- 账号 cookie 取自 `enji_kit::cookie()` 的内存态，不再在请求路径同步读盘。

## 验证方式

- 单元测试：`cargo test -p enji-core --lib`，220 passed；1 ignored 是下面的线上实测。
- 线上实测走生产代码路径 `net::song_url`（不是另写的探测脚本）：

  ```
  ENJI_LIVE_QUALITY=1 ENJI_LIVE_STREAK=30 ENJI_SONG=16431842 \
    cargo test -p enji-core --lib live_quality -- --ignored --nocapture
  ```

  使用本机 Enji 已登录的账号（黑胶 VIP；本次复验时 `jymaster` 与 `sky` 可正常取流）；输出只含档位、编码、码率、采样率、字节数，不含 cookie、签名 URL 或账号信息。
- 真实文件：用服务返回的地址取前 3 MiB，`ffprobe` 核对 FLAC 的采样率、位深与声道；再用 Enji 自己的 `TrackDecoder`（symphonia 0.5.5 + flac）解码该段。

## 实测结果（歌曲 16431842，服务端有 `je` / `jm` / `sk` / `vi` 文件）

| 请求 level | 服务返回 level | 编码 | 码率 | 采样率 | 字节数 | 格式行 |
| --- | --- | --- | --- | --- | --- | --- |
| standard | standard | mp3 | 128002 | 44100 | 3729075 | `MP3 · 128 kbps · 44.1 kHz` |
| higher | higher | mp3 | 192002 | 44100 | 5593591 | `MP3 · 192 kbps · 44.1 kHz` |
| exhigh | exhigh | mp3 | 320002 | 44100 | 9322623 | `MP3 · 320 kbps · 44.1 kHz` |
| lossless | lossless | flac | 1027934 | 44100 | 29938580 | `FLAC · 1027 kbps · 44.1 kHz` |
| hires | lossless | flac | 1027934 | 44100 | 29938580 | `FLAC · 1027 kbps · 44.1 kHz` |
| jyeffect | jyeffect | flac | 3139782 | 96000 | 91446157 | `FLAC · 3139 kbps · 96 kHz` |
| jymaster | jymaster | flac | 5478839 | 192000 | 159571207 | `FLAC · 5478 kbps · 192 kHz` |
| sky | sky | flac | 1014550 | 44100 | 29548770 | `FLAC · 1014 kbps · 44.1 kHz` |

- `jyeffect`、`jymaster`、`sky` 三档在本次账号上均按请求原样返回：96 kHz、192 kHz / 24 bit、以及 44.1 kHz 评分更高的 `sky` FLAC。
- `hires` 因该曲没有普通 HR 文件而返回 44.1 kHz 无损；格式行写出采样率，所以能看出实际不是 HR。
- 账号没有相应权益或歌曲没有该档时，服务会在 `level` 字段返回实际给到的较低档位（例如 `jymaster` → `jyeffect`），格式行显示实际采样率，不把请求档当结果。
- 连续 30 次增强档请求（`jyeffect` / `jymaster` / `sky` 轮询）：30/30 返回了播放地址，未出现风控拒流。

### `sky` 的立体声渲染（`ste`）

同一个 `sky` 请求：

| `immerseType` | 码率 | 字节数 | `ffprobe` |
| --- | --- | --- | --- |
| 不传（服务默认，5.1） | 2482435 | 72300942 | — |
| `ste` | 1014550 | 29548770 | `flac / 44100 Hz / 2ch stereo / 16 bit` |

`ste` 返回的是立体声 FLAC，进入 Enji 的立体声输出路径不会被截断声道。

## 解码核对

- `jymaster` 流前 3 MiB：`ffprobe` 报告 `flac / 192000 Hz / 2ch stereo / 24 bit`；Enji `TrackDecoder` 解出 `rate=192000 bits=24 channels=2 packets=62 frames=1015808`。
- `sky`（`ste`）流前 3 MiB：`ffprobe` 报告 `flac / 44100 Hz / 2ch stereo / 16 bit`；`TrackDecoder` 解出 `rate=44100 bits=16 channels=2 packets=400 frames=409600`。
- `jyeffect` 流前 3 MiB：`ffprobe` 报告 `flac / 96000 Hz / 2ch / 24 bit`；`TrackDecoder` 解出 `rate=96000 bits=24 channels=2`。

## 臻音全景声（vivid，AV3A）

后续改动已加入：请求 `level=vivid` 返回 `type=av3a`，由纯 Rust 的 avs3a 解码并立体声下混。解码与实测见 [av3a-vivid.md](av3a-vivid.md)。

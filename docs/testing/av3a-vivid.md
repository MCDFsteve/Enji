# 臻音全景声（AV3A）播放

日期：2026-12-28。基于 PR #73 合入后的 `2ef73b3`。

## 改动

- 音质新增 **臻音全景声（vivid）**；请求与 `jyeffect` / `jymaster` / `sky` 同样带一致的 Android 指纹（`os=android; appver=9.5.61; osver=14; channel=xiaomi`，Android UA），`encodeType` 同为 `mp3`，服务返回 `type=av3a`。
- 播放源按内容识别 AV3A：MP4 中能索引到 AV3A 轨道时交给 `avs3a`（固定提交 `c3dee09e746ce35fef288ce185007f69f9aec14d`）解码，其余（含普通 MP4/M4A）仍走 symphonia。下载的 `.av3a` 本地文件因此也能直接播放。
- 解码在独立的工作线程（`enji-av3a`）完成：用 `Mp4FrameReader` 直接从 `Stream` 按需读取样本（边下边播），`BuiltinDecoder` 输出 f32，12 声道等声床按 Lo/Ro 下混为立体声（中置、低频、环绕、高度声道都参与），最多领先输出 8 个压缩帧的有界队列；`vivid` 无声音时不阻塞输出回调。
- 跳转按 avs3a 的容器指南：`seek_to_sample` 回到 `target - warmup_frames`，`decoder.reset()` 后回放预热帧，丢掉目标帧之前（及帧内前 `skip` 帧）的 PCM；等待输出确认新的 generation 再继续输出。
- 不加入对象 / HOA 与不支持的声道布局：遇到时返回明确错误，不输出静音或伪造 PCM。

## 线上取流与容器

```
asked vivid -> served vivid type av3a br 832042 sr 44100 size 24232925 trial false — AV3A · 832 kbps · 44.1 kHz
```

歌曲 16431842 的响应文件 `ffprobe`：

```
format_name=mov,mp4,m4a,3gp,3g2,mj2
codec_tag_string=av3a
sample_rate=44100
channels=12
duration=232.989025
size=24232925
```

`moov` 位于文件头（`ftyp` 28B、`moov` 771B、`free` 8B、`mdat` 24232118B），因此可以边下边播，无需等整首下完。

## 解码、跳转与渐进流

`ENJI_AV3A_FILE=<真实 vivid 文件> cargo test -p enji-core --lib decodes_a_local_av3a_file -- --ignored --nocapture`
走的是生产入口 `open_track` → `av3a::Av3a`：

```
AV3A: 44100 Hz 2ch total 232.989024943s, first 2 s rms 0.0362, at 100 s rms 0.1245 peak 0.3957
AV3A progressive stream: opened before the file was pushed, first second and a seek to 200 s decoded
```

- 输出为 44.1 kHz 立体声，总时长 232.99 s 与容器一致；前 2 秒与跳转到 100 s 后都是非静音 PCM（RMS 0.036 / 0.125，peak 0.396）。
- 跳转到超出结尾的位置返回 EOF（`next()` 为 `None`）。
- 渐进流测试：用 `Stream::new` 模拟网络按 64 KiB 分块、延迟 50 ms 才开始灌入，源在文件尚未推入时打开，仍能正常解出第一秒并跳到 200 s，证明不依赖完整文件先落盘。

单元测试（`cargo test -p enji-core --lib`，223 passed，2 ignored）：

- `av3a::tests::every_bed_channel_reaches_stereo`：Mono / Stereo / 4.0 / 5.1 / 5.1.2 / 5.1.4 / 7.1.2 / 7.1.4 每个源声道都在下混后有输出，且不越界。
- `stereo_keeps_its_channels_and_level`：立体声原样直通（0.5 / -0.25）。
- `a_full_scale_fold_down_cannot_clip`：12 声道满幅输入下混后仍在 [-1, 1]。
- 取流、设置与格式行的测试同步覆盖了 `Vivid`。

## 已知限制

- 仅支持 `CodecProfile::ChannelBased` 的 Mono / Stereo / 4.0 / 5.1 / 7.1 / 5.1.2 / 5.1.4 / 7.1.2 / 7.1.4，不支持对象、HOA 或其它布局。
- 讯源是 12 声道 7.1.4 声床；当前只做保守立体声下混，不含官方 VIVID 渲染、双耳/HRTF 或 7.1.4 输出。
- 自动响度测量使用 symphonia，对 `type=av3a` 的歌曲会跳过（不影响播放）。
- 下载的 `.av3a` 没有 lofty 标签读写（文件名作标题，时长来自容器索引）。
- 未在真实 Windows / Linux / Android / iOS 设备上运行验证，只做了本机 macOS 的引擎测试与 `cargo check --workspace`。

## 第三方与许可

Enji 仅以 `default-features = false` 引入纯 MIT 许可的 `avs3a` Rust 解码代码，不在 Enji 源码仓库和任何平台的发行二进制中内置 UWA 规范数据文件。

用户在插件商店安装并启用「臻音全景声」（`enji.av3a`）插件后，Enji 自动联网从上游拉取 4 份规范数据文件（总计约 145 KiB：`avs3a_hyper_model.bin`、`avs3a_fd_tables.bin`、`avs3a_mcr_rotations.bin`、`avs3a_hoa_spatial_tables.bin`），逐一校验精确长度与 SHA-256 哈希后存入插件目录并在运行时装载；卸载插件时自动一并清理。

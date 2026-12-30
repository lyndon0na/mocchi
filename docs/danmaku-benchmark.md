# 弹幕渲染性能基准

本文记录 Mocchi 弹幕渲染改造的基准方法、环境、原始结果与限制。基准完全使用确定性合成弹幕，不访问 Bilibili / 巴哈姆特接口。

## 目标与结论摘要

- 目标场景是 **3840×2160、120Hz 输出下弹幕层保持 120fps 节奏**，视频源仍可以是 24/60fps。
- 在本机可获得的最接近条件下（嵌套 KWin 虚拟 4K119.98 输出，release 构建，空/纯色/视频内容），原生字形覆盖图集批量路径在 100 / 300 / 600 档的 FPS 中位数为 **119.97 / 119.96 / 119.87**，均为 **0 掉帧/漏帧**；600 档实测活跃弹幕均值约 585、峰值 594，P99 8.99ms，进程 CPU 约 22.8%。
- 同一 4K119.98 空内容条件下：
  - 原 QML 实现（96 个 `Text` 对象池 + 16ms Timer）固定受 Timer 节拍限制，只有约 **62.5fps**，4 秒内约 244–247 次漏帧，而且最多只渲染 96 条；
  - `QSGTextNode` 对照路径在 600 档 CPU 约 **110.1%**（一个逻辑核为 100%），P99 10.16ms；字形图集路径约 22.8%，P99 8.99ms；
  - 600 档下字形图集路径相对 `QSGTextNode` 的 CPU 占用约为其 1/5，且未出现帧间隔超限。
- 应用默认字号 34px 的补充复测（4K119.98 空内容、600 档）为 **119.94fps、0 掉帧、P99 9.02ms、CPU 23.2%**。
- 宿主真实 Wayland 会话只有 1920×1080@60.003，无法代表物理 4K120；4K 数据来自嵌套 KWin 虚拟输出，不能替代真机扫描输出/HDR 验收。视频内容在虚拟输出上存在明显的合成时序抖动，详见“结果与限制”。

## 环境

2026-12-31，全部构建、自检与基准均在 Toolbox 容器 `ani-qt-qt611` 中执行：

- CPU：AMD Ryzen 7 4800U with Radeon Graphics，16 逻辑 CPU
- GPU：AMD Radeon Renoir iGPU（共享系统内存）
- 内核 / 用户态：Linux 7.3.11-300.fc45.x86_64，Fedora 45
- KWin：6.8.4；Qt / qsb：6.12.1；FFmpeg：9.0.3
- 宿主 Wayland 输出：`eDP-1` 1920×1080@60.003
- 受控嵌套输出：`kwin_wayland --virtual` 创建的 `Virtual-0` 3840×2160@119.976
- 主结果二进制：`target/release/mocchi`（`cargo build --release -p mocchi`）

虚拟 4K120 没有物理像素时钟、显示链路、HDR 或 VRR 能力；它验证的是 4K 尺寸下 Qt Quick 帧循环、GPU 渲染、共享 iGPU 合成和 120Hz 虚拟 VBlank 节奏。

## 工作负载

合成数据由 `Danmaku.loadSynthetic(tier, span, seed)` 生成，使用固定种子的伪随机序列：

- 文本为中文/英文混合弹幕语料，单条按原实现保留 UTF-16 120 code unit 截断语义；
- 约 77% 滚动、8% 顶部、15% 底部；30% 使用彩色，70% 白色；
- 通过真实 Qt 字体度量建立轨道，并迭代生成速率，使布局峰值活跃数接近档位目标；
- 实测 `layoutMaxActive` 约为 101 / 300 / 597；10Hz 采样的实际渲染均值/峰值见结果表。

内容与渲染模式：

- `content=empty`：透明 QML 窗口，无视频。
- `content=solid`：QML 内绘制 `#101010` 纯色背景，无视频。
- `content=video`：由 mpv 播放本地 1920×1080@24 的 15 秒无音轨 H.264 SMPTE 彩条视频，视频继续走 Wayland `wl_subsurface`，不进入 QSG；Qt 主 surface 保持透明，弹幕在其上合成。基准脚本用 ffmpeg 生成该文件，并确认 `videoHasVideo=true`、`videoHasFrame=true`、且预热开始前已出现首帧。
- `mode=blank`：只有透明/纯色/视频内容与帧探针，无弹幕渲染器。
- `mode=legacy`：冻结的旧实现副本（`qml/bench/LegacyDanmakuOverlay.qml`），96 个 `Text` 对象池 + 16ms QML Timer + JS 布局/宽度估算。
- `mode=text`：`DanmakuItem` 的 `QSGTextNode` 路径（`renderer=0`），使用 Rust 紧凑布局快照。
- `mode=new`：`DanmakuItem` 的默认原生字形覆盖图集批量路径（`renderer=1`）。字形覆盖由 `QRawFont::alphaMapForGlyph(PixelAntialiasing)` 生成，保留 Qt 原生 hinting/抗锯齿；描边由欧氏距离变换生成后与填充一起写入 RG 图集通道。

主矩阵使用 `--font-size 16` 以保持高轨道密度和历史结果可比；另用 `--font-size 34`（应用默认字号）复测 600 档，见下文。

## 指标与采集

`cpp/frame_probe.h/.cpp` 的 `FrameProbe` 连接 `QQuickWindow` 的 `beforeSynchronizing`、`afterRendering` 和 `frameSwapped`：

- **帧间隔 P50/P95/P99**：相邻 `frameSwapped` 时间差，单位 ms；统计窗口 4 秒，预热 2 秒。
- **FPS**：`(frameCount - 1) / duration`。
- **掉帧（droppedFrames）**：帧间隔超过 `1.5 × 1000/targetHz` 的帧数。
- **漏帧（missedFrames）**：每帧间隔按目标周期取整后超过 1 个周期的数量之和；例如 120Hz 目标下，16.7ms 间隔计 1 次漏帧。
- **CPU%**：测量窗口内进程 `getrusage` 的 user+sys CPU 时间 / wall time；100% 等价于占满一个逻辑 CPU 核，包含该进程内 mpv 等线程。
- **GPU busy%**：每帧读取 `/sys/class/drm/card*/device/gpu_busy_percent`，取多个卡的较大值；它是**全系统共享 GPU 的 1 秒粒度利用率**，不是 mocchi 进程专属 GPU 时间，受宿主其他程序影响，仅作方向性参考。
- **syncRenderMs**：`beforeSynchronizing → afterRendering`。
- **swapMs**：`afterRendering → frameSwapped`；在 120Hz 空内容路径下通常包含等待 VBlank 的时间。
- **活跃数**：Rust 布局给出的峰值 `layoutMaxActive`，以及测量期间 10Hz 采样 `DanmakuItem.renderedActiveCount()` / legacy 实际显示的 `shownCount` 的均值与峰值。

每个场景运行独立的 `mocchi` 进程；先等待视频首帧（仅视频场景），再预热 2 秒，然后测量 4 秒。

## 复现

完整 release 主矩阵并生成原始 JSON、CSV、日志与环境信息：

```bash
toolbox run -c ani-qt-qt611 -- bash -lc '
cd /home/nemu/Projects/ani-qt
cargo build --release -p mocchi
python3 benchmarks/danmaku/run.py \
  --binary target/release/mocchi \
  --preset full --session both --repeat 2 \
  --seconds 4 --warmup-ms 2000 \
  --output-dir benchmarks/danmaku/results/2026-12-31-atlas-release
'
```

脚本默认生成无音轨的 1080p24 测试视频 `/tmp/mocchi-danmaku-benchmark-1080p24-video-only.mp4`；如已有同名文件则复用。快速冒烟或单独复测某一个档位：

```bash
python3 benchmarks/danmaku/run.py \
  --binary target/release/mocchi \
  --preset quick --session nested4k --repeat 2

python3 benchmarks/danmaku/run.py \
  --binary target/release/mocchi \
  --session nested4k \
  --scenario new,empty,600 \
  --repeat 3 --output-dir /tmp/danmaku-600

python3 benchmarks/danmaku/run.py \
  --binary target/release/mocchi \
  --session nested4k --font-size 34 \
  --scenario blank,empty,0 \
  --scenario new,empty,600 \
  --scenario new,video,600 \
  --repeat 2 --output-dir benchmarks/danmaku/results/2026-12-31-atlas-font34
```

`--session host` 使用当前宿主 Wayland（默认要求 1920×1080@60，可用 `--host-width/height/hz` 覆盖）；`nested4k` 启动并清理嵌套 KWin 虚拟输出；`both` 依次运行两者。脚本要求同一输出目录为空，覆盖需显式加 `--overwrite`。

视口变化回归可直接使用同一基准入口并加上 `--bench-resize-mode`：

```bash
./target/release/mocchi --danmaku-benchmark \
  --bench-mode new --bench-content empty --bench-tier 600 \
  --bench-width 1280 --bench-height 720 --bench-hz 60 \
  --bench-seconds 6 --bench-warmup-ms 1500 --bench-font-size 34 \
  --bench-fullscreen 0 --bench-resize-mode burst \
  --bench-resize-interval 32 --bench-output /tmp/resize-burst.json
```

- `burst`：按间隔在基准尺寸与 82% 尺寸间来回变化，用于验证拖动期间不触发同步重排。
- `size`：按较长间隔切换尺寸并留出稳定时间，用于验证最终重排与后台图集切换。
- `fullscreen`：在窗口态与全屏之间切换；宿主 Wayland 合成器的模式切换本身会造成少量空白场景掉帧，应与 `--bench-mode new` 和 `--bench-mode blank` 的同条件结果对照。

2026-12-31 在宿主 1920×1080@60、release 构建、600 档合成弹幕、字号 34 下，修改前后对照为：

| 场景 | 版本 | FPS | dropped | missed | 最大帧间隔 |
| --- | --- | ---: | ---: | ---: | ---: |
| `burst`，32ms 连续改尺寸 | 修改前 | 5.95 | 12 | 350 | 519.8ms |
| `burst`，32ms 连续改尺寸 | 修改后 | 60.00 | 0 | 0 | 18.6ms |
| `size`，每 1000ms 稳定改尺寸 | 修改前 | 35.76 | 5 | 148 | 526.8ms |
| `size`，每 1000ms 稳定改尺寸 | 修改后 | 60.01 | 0 | 0 | 18.8ms |
| `fullscreen`，每 1200ms 切换 | 空白场景 | 57.86 | 12 | 13 | 50.6ms |
| `fullscreen`，每 1200ms 切换 | 修改前 | 40.21 | 32 | 123 | 509.3ms |
| `fullscreen`，每 1200ms 切换 | 修改后 | 56.39 | 19 | 22 | 56.0ms |

持续改尺寸时修改前每 32ms 完整重排与重建图集，帧循环被拖到约 6fps；修改后视口变化只更新 uniform，最终尺寸稳定后才后台准备一次新快照。4K119.98 虚拟输出、空内容、600 档、字号 34 的常规播放回归为 119.98fps、0 掉帧、P99 8.94ms，与修改前基线一致。

输出目录包含：

- `raw/*.json`：每次运行的完整原始结果（帧统计、CPU、GPU、场景信息、命令行）；
- `raw_results.csv`：逐次运行扁平表；
- `summary.csv`：按 环境/内容/模式/档位 聚合的中位数、最小值与最大值；
- `environment.json`：机器、显示模式、视频、Git HEAD 与脏工作区状态；
- `logs/*.log`：每次运行的 stdout/stderr。

已保留结果：

- `benchmarks/danmaku/results/2026-12-31-atlas-release`：当前字形图集实现的 release 构建完整矩阵 × 2 次重复，主结果。
- `benchmarks/danmaku/results/2026-12-31-atlas-font34`：当前实现、`--font-size 34` 的空白/600 档 4K120 补充结果。
- `benchmarks/danmaku/results/2026-12-30-release`：字形质量修复前的 SDF 批量实现完整矩阵，保留作历史对照。
- `benchmarks/danmaku/results/2026-12-30`：上述历史实现的 debug 构建完整矩阵 × 3 次重复；其 CPU 数值不应作为发布性能。
- `benchmarks/danmaku/results/2026-12-30-video60`：历史实现的宿主 1080p60 + 1080p60 视频补充验证。

## 结果

以下表格的中位数均来自每个场景 2–3 次独立进程运行；FPS、P50/P95/P99、CPU%、GPU% 取各次运行结果的中位数，drop/missed 同时给出中位数/最大值。

### 宿主真实 1920×1080@60（release）

空内容：

| mode | tier | 活跃均值/峰值 | FPS | P50 ms | P95 ms | P99 ms | drop 中位/最大 | CPU % | GPU busy % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| blank | 0 | 0/0 | 60.20 | 16.67 | 17.46 | 17.84 | 0/0 | 13.7 | 41.7 |
| legacy | 100 | 95.1/96 | 59.99 | 16.63 | 17.57 | 18.38 | 0/0 | 37.0 | 50.3 |
| legacy | 300 | 96/96 | 59.95 | 16.72 | 18.38 | 20.16 | 0/0 | 42.7 | 49.2 |
| legacy | 600 | 96/96 | 59.98 | 16.65 | 17.79 | 18.51 | 0/0 | 47.2 | 51.0 |
| text | 100 | 95.8/101 | 59.99 | 16.65 | 17.47 | 17.94 | 0/0 | 25.5 | 46.7 |
| text | 300 | 285.3/296 | 59.97 | 16.67 | 17.33 | 17.61 | 0/0 | 41.4 | 50.6 |
| text | 600 | 584.9/596 | 59.97 | 16.69 | 17.34 | 17.60 | 0/0 | 69.1 | 52.6 |
| new | 100 | 95.8/101 | 59.98 | 16.67 | 17.30 | 17.62 | 0/0 | 13.2 | 47.1 |
| new | 300 | 285.1/296 | 59.98 | 16.66 | 17.36 | 17.74 | 0/0 | 13.8 | 47.8 |
| new | 600 | 584.9/595 | 59.98 | 16.65 | 17.34 | 17.67 | 0/0 | 14.0 | 49.0 |

纯色与视频内容：

| content | mode | tier | 活跃均值/峰值 | FPS | P99 ms | drop 中位/最大 | CPU % | GPU busy % |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| solid | blank | 0 | 0/0 | 60.11 | 17.93 | 0/0 | 15.0 | 43.5 |
| solid | new | 300 | 285.3/295 | 59.99 | 17.76 | 0/0 | 14.5 | 51.4 |
| video | blank | 0 | 0/0 | 59.88 | 17.97 | 0.5/1 | 27.4 | 70.0 |
| video | legacy | 100 | 95.1/96 | 59.97 | 19.63 | 0/0 | 52.2 | 71.9 |
| video | text | 100 | 95.9/100 | 60.00 | 18.19 | 0/0 | 41.6 | 71.3 |
| video | new | 100 | 96.0/101 | 59.99 | 18.27 | 0/0 | 28.3 | 72.4 |
| video | new | 300 | 285.0/297 | 60.00 | 18.16 | 0/0 | 29.1 | 74.6 |
| video | new | 600 | 585.0/596 | 59.99 | 18.31 | 0/0 | 29.6 | 74.4 |

在 1080p60 真实宿主会话上所有模式都能维持 60fps；600 档字形图集相对空白视频基线的额外 CPU 约 2 个百分点，而 `QSGTextNode` 100 档已经比字形图集 600 档更耗 CPU。

### 嵌套 KWin 虚拟 3840×2160@119.976（release，空/纯色）

| content | mode | tier | 活跃均值/峰值 | FPS | P50 ms | P95 ms | P99 ms | drop 中位/最大 | missed 中位/最大 | CPU % | GPU busy % |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| empty | blank | 0 | 0/0 | 120.14 | 8.34 | 8.81 | 8.99 | 0/0 | 0/0 | 22.6 | 34.8 |
| empty | legacy | 100 | 95.2/96 | 62.52 | 15.94 | 19.07 | 20.22 | 243.5/244 | 244/244 | 32.8 | 33.8 |
| empty | legacy | 300 | 96/96 | 62.49 | 15.99 | 18.83 | 19.93 | 240.5/243 | 241.5/244 | 39.0 | 34.4 |
| empty | legacy | 600 | 96/96 | 62.53 | 16.05 | 18.28 | 19.37 | 246/246 | 246/246 | 41.7 | 35.5 |
| empty | text | 100 | 96.1/101 | 119.97 | 8.33 | 8.72 | 8.85 | 0/0 | 0/0 | 36.1 | 43.8 |
| empty | text | 300 | 286.6/298 | 119.98 | 8.34 | 8.66 | 8.85 | 0/0 | 0/0 | 62.6 | 50.5 |
| empty | text | 600 | 585.0/595 | 119.86 | 8.34 | 9.01 | 10.16 | 0/0 | 0/0 | 110.1 | 53.2 |
| empty | new | 100 | 95.9/101 | 119.97 | 8.33 | 8.70 | 8.86 | 0/0 | 0/0 | 20.6 | 41.4 |
| empty | new | 300 | 286.6/298 | 119.96 | 8.33 | 8.73 | 8.86 | 0/0 | 0/0 | 20.2 | 43.3 |
| empty | new | 600 | 584.9/594 | 119.87 | 8.34 | 8.72 | 8.99 | 0/0 | 0/0 | 22.8 | 44.2 |
| solid | blank | 0 | 0/0 | 120.08 | 8.32 | 8.79 | 8.99 | 0/0 | 0/0 | 25.1 | 48.7 |
| solid | new | 300 | 286.6/298 | 119.96 | 8.34 | 8.68 | 8.79 | 0/0 | 0/0 | 23.2 | 58.3 |

release 构建下，字形图集路径在 100 / 300 / 600 档均达到虚拟 120Hz 刷新节奏且 0 漏帧；600 档相对 100 档 CPU 约增加 2 个百分点（20.6% → 22.8%），说明每帧成本已主要由少量 uniform/节点提交与 GPU 字形填充承担，而不是随弹幕数线性增长的 JS/QML 工作。`--font-size 34` 的空白/600 档复测为 120.19fps/119.94fps、均为 0 掉帧，600 档 P99 9.02ms、CPU 23.2%。

### 视频内容（嵌套虚拟 4K、1080p24 视频源）

虚拟输出 + mpv `wl_subsurface` 在这台共享 iGPU 的桌面环境上存在明显的时序抖动：同一配置两次运行的 FPS 和漏帧差异很大，连空白视频基线也会抖动。下表直接列出两次原始运行，不做平均：

| mode | tier | run 1 FPS / drop | run 2 FPS / drop | 说明 |
|---|---:|---:|---:|---|
| blank | 0 | 116.61 / 14 | 119.08 / 4 | 空白透明层 + 视频基线自身抖动 |
| legacy | 100 | 62.54 / 236 | 62.54 / 230 | 仍固定在约 62.5fps、96 条上限 |
| text | 100 | 99.95 / 80 | 120.02 / 6 | 100 档已明显受时序抖动影响 |
| new | 100 | 118.21 / 7 | 116.19 / 15 | 视频通路正常建立，`videoHasVideo/Frame=true` |
| new | 300 | 119.95 / 0 | 117.18 / 9 | 视频仍为 24fps，弹幕独立按 120Hz 更新 |
| new | 600 | 119.54 / 2 | 118.49 / 6 | 单次结果波动远大于档位差异 |

因此这组视频数据只能证明：

1. mpv 仍通过 Wayland 子 surface 呈现视频，没有破坏视频/弹幕分离和 `videoHasFrame`；
2. 弹幕帧循环不依赖视频帧率，24fps 视频下字形图集路径仍按约 120Hz 驱动；
3. 当前共享 iGPU + 虚拟嵌套合成环境的抖动无法用于精确比较视频场景的 100/300/600 成本。

宿主 1080p60 的真实会话中视频场景各渲染模式均维持约 60fps，`new` 100/300/600 档均为 0 掉帧；空白视频基线有一次运行受共享 GPU 负载影响出现 1 次掉帧，与空内容结论总体一致。

另外在宿主 1080p60 用 1080p60 无音轨 H.264 彩条视频做了补充验证（`results/2026-12-30-video60`，历史批次实现、各 2 次）：空白视频基线为 60.01fps、0 漏帧、CPU 46.1%；`new` 600 档为 59.87fps、0 漏帧、CPU 49.4%、P99 18.83ms。60fps 视频比 24fps 视频带来更高的解码 CPU，但弹幕层仍跟随 60Hz 输出稳定刷新；当前字形图集实现的宿主 1080p60 + 24fps 视频结果见上表（600 档 0 掉帧）。

## 瓶颈分析

1. **旧 QML 实现**：固定 16ms `Timer` 在 120Hz 输出上本身只能驱动约 60–62.5fps；96 个 `Text` 对象池又不能同时显示 300/600 条。4K 下 600 档虽然布局有 600 条，实际 `shownCount` 永远不超过 96，CPU 仍随 JS 调度和 Text 更新升至约 41%。
2. **`QSGTextNode` 第一阶段**：不再受 16ms Timer 限制，4K 空内容 100/300 档可以打满 120fps；但每条活跃弹幕需要独立文本节点并在场景图线程逐帧更新矩阵。600 档 release CPU 约 110.1%，是相同档位字形图集路径（22.8%）的约 4.8 倍；节点同步/遍历仍是主要 CPU 瓶颈，说明继续保留大量动态文本节点不适合高密度长期目标。
3. **字形图集批量路径**：600 条活跃弹幕在空内容 4K120 下 0 掉帧，CPU 约 22.8%，`syncRender` 的 P99 最大约 0.15ms，远小于 8.33ms 帧预算。顶点/索引在布局加载时一次性上传，滚动完全由 vertex shader 时间 uniform 推进；填充/描边来自原生 hinting 的覆盖图集，没有逐帧重建顶点、逐条节点矩阵更新、JSON 解析或 QML 对象调度。
4. **4K 合成与 GPU 填充**：600 档 GPU busy 从空载约 34.8% 升至约 44.2%（solid 下也显著受整屏背景合成影响），说明端到端预算已越来越多落在共享 GPU 的覆盖率和桌面合成上。物理 4K120 面板、HDR、更高像素密度或更强背景负载可能先撞到合成预算，而不是 C++ 提交线程。
5. **视频场景限制**：mpv 1080p24 视频本身在该虚拟嵌套环境会占用约 0.4 个 CPU 核并使整机 GPU busy 上升；空白视频基线的随机漏帧说明测试夹具（嵌套 KWin + 宿主共享 GPU）在播放子 surface 时不够稳定，不能把 `new` 视频档位的波动单独归因于弹幕着色器。

## 未验证项与后续建议

未验证：

- 物理 4K120 显示器 / 真实 KMS page-flip、HDR / 10-bit、VRR、非 1.0 缩放；
- native 4K 视频源及 60fps 视频在 4K120 完整矩阵中的表现（4K120 矩阵使用 1080p24；60fps 视频只做了宿主 1080p60 补充验证）；
- 超长单集与数万活跃弹幕的图集页数、加载耗时和内存峰值；当前实现会在布局加载时为整集生成静态顶点与字形图集，600 档只是目标范围；
- GPU 按进程计时（本轮只有 `syncRender`/帧间隔和全系统 `gpu_busy_percent`）；
- 多显示器、不同桌面合成器、HDR 路径和 Flatpak 沙箱内的 GPU 驱动差异。

后续建议：

1. 在真实 4K120 输出上复跑同一 `run.py` 矩阵，重点观察 `new` 300/600 档和 24/60fps 视频场景的 P99 与漏帧；
2. 若物理 4K120 + 视频时 GPU 填充成为瓶颈，优先缩小字形图集 cell padding / 贴图格式（例如两字形打包到 RGBA 或使用更紧凑的 R8 纹理），并评估只保留活跃时间窗顶点或进一步合并 draw call；
3. 对真实长集测量布局/图集构建时间与显存，必要时按时间窗分批构建，避免切集时一次生成整集顶点；
4. 保留 `QSGTextNode` 作为 `renderer=0` 回退与稀疏场景对照；默认继续使用 `renderer=1` 原生字形覆盖图集路径；
5. 视频场景在真实 Wayland 环境单独复测，避免把嵌套 KWin 的子 surface 抖动误判为弹幕渲染退化。

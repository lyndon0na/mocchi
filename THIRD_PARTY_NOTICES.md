# 第三方代码与运行时组件声明

kichi 自身以 `GPL-3.0-or-later` 发布，完整文本见 `LICENSE`。本文件记录 kichi
直接借用或随分发包提供的第三方内容；这些内容仍归各自版权持有人所有。

## 直接借用的代码与数据

| 来源 | 许可证 | 使用范围 |
| --- | --- | --- |
| [rclone](https://github.com/rclone/rclone) 的 PikPak 后端 | MIT | `mocchi-pikpak` / `kichi-core` 的端点常量、设备 ID / captcha 签名算法及部分请求形状；相关文件已标注来源 |
| pikpaktui 0.0.58 | Apache-2.0 | 分享、任务和选链等请求形状的行为参考；`mocchi-pikpak` 的播放档位规则也以其行为结论为参考，未复制的部分不产生额外义务 |
| pikpak-kotlin | MIT | 部分接口字段与请求形状的行为参考 |
| [Tabler Icons](https://github.com/tabler/tabler-icons) | MIT | `qml/components/NavIcon.qml` 中使用的路径数据 |
| [Bangumi frontend](https://github.com/bangumi/frontend) | BSD-3-Clause | `assets/bangumi-mark.svg`，取自登录页品牌图形，仅用于 Bangumi 登录入口标识 |
| [Anime4K](https://github.com/bloc97/Anime4K) v4.0.1 | MIT | `assets/anime4k/` 下随程序分发的 GLSL 画质增强着色器；文件内容未修改 |
| [wayland-protocols](https://gitlab.freedesktop.org/wayland/wayland-protocols) | MIT | `kichi/cpp/protocol/` 下由 `wayland-scanner` 生成的 linux-dmabuf / viewporter / color-management / presentation-time / content-type 客户端协议代码；版权归 Collabora、Intel 等各协议作者 |
| [bangumi-data](https://github.com/bangumi-data/bangumi-data) / [@wan0ge/bangumi-data](https://github.com/wan0ge/bangumi-data) | CC-BY-4.0 | 运行期下载的 Bangumi 条目 → 巴哈 `video_sn` / Bilibili `season_id` 站点映射，以及新番更新表使用的固定放送周期（不随包分发，缓存于用户缓存目录） |

内嵌播放器的「libmpv + Wayland 代理截帧」思路参考了 Mutsumi（MIT）；未复制其代码，
因此不随本项目分发其源码或二进制。

`bangumi-data` 数据以 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 提供；
`@wan0ge/bangumi-data` 在其基础上补充巴哈 / B 站站点字段。本项目只在运行时按需下载并
缓存这些数据，以 Bangumi 条目匹配弹幕来源、补齐新番固定档期，并在文档与代码中保留来源说明。

上述 MIT 内容使用以下许可文本：

```text
MIT License

Copyright (c) Nick Craig-Wood and rclone contributors
Copyright (c) Paweł Kuna and Tabler Icons contributors
Copyright (c) 2019 bloc97 and Anime4K contributors
Copyright © 2012-2023 Collabora, Intel Corporation and wayland-protocols contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

`assets/bangumi-mark.svg` 使用 Bangumi frontend 的 BSD-3-Clause 许可：

```text
BSD 3-Clause License

Copyright (c) 2021-2023 bgm.tv <https://github.com/bangumi>

All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

- Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

- Neither the name of the copyright holder nor the names of its
  contributors may be used to endorse or promote products derived from
  this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

`pikpaktui` 的 Apache-2.0 文本见
<https://www.apache.org/licenses/LICENSE-2.0>；若后续直接复制其代码，发布包中
还必须保留其版权声明和 NOTICE（如有）。

## Rust 依赖

构建使用的 crate 及其许可证以 `Cargo.lock` 和各 crate 的元数据为准。发布
AppImage 或二进制包时，使用 `cargo-about` 或等价的许可证扫描工具生成完整的
第三方许可证清单，并放入 `usr/share/licenses/kichi/`。

内嵌播放直接依赖的主要 crate：`libmpv2`（LGPL-2.1，libmpv 绑定）与
`wl-proxy`（MIT OR Apache-2.0，进程内 Wayland 代理）。BT 播放直接依赖
`librqbit`（Apache-2.0）、`axum` / `tokio` / `tokio-util`（MIT）与
`regex`（MIT OR Apache-2.0）；完整清单仍以 `Cargo.lock` 与各 crate 元数据为准。

## 内嵌播放的运行时组件

| 组件 | 许可证 | 使用范围 |
| --- | --- | --- |
| libmpv（Fedora `mpv-libs`） | GPL-2.0-or-later（另含 LGPL-2.1-or-later、BSD-2-Clause、BSD-3-Clause、ISC、MIT 部分） | 进程内解码与渲染；AppImage 必须打包 |
| FFmpeg、libass、libplacebo 等 libmpv 依赖 | 由 linuxdeploy 随 libmpv 递归打包，按各自项目许可 | 解码、字幕、渲染 |
| libEGL / Mesa 用户态驱动 | 宿主提供，按发行版与驱动许可 | dmabuf → GL 纹理导入 |

kichi 的 `GPL-3.0-or-later` 与 libmpv 的 `GPL-2.0-or-later` 兼容。发布 AppImage
时必须随包收集 libmpv 及其依赖的许可证文本与对应源码获取方式。

## AppImage 中的 Qt / KDE 组件

AppImage 会动态打包 Qt 6 和 KDE 运行时组件。按当前 Fedora 构建环境，主要包括：

| 组件 | 许可证 |
| --- | --- |
| Qt 6 Core / Gui / Qml / Quick / Wayland 等 | `LGPL-3.0-only OR GPL-3.0-only WITH Qt-GPL-exception-1.0` |
| KDE Kirigami | BSD-3-Clause、CC0-1.0、FSFAP、GPL-2.0-or-later、LGPL-2.x、LGPL-3.0-only、MIT 等（按文件） |
| `kf6-qqc2-desktop-style` | CC0-1.0、GPL-2.0-only、GPL-2.0-or-later、GPL-3.0-only、LGPL-2.x、LGPL-3.0-only 及 KFQF GPL 文本（按文件） |
| `plasma-integration`（KDE 平台主题） | BSD-3-Clause、CC0-1.0、GPL-2.0-only、GPL-3.0-only、LGPL-2.x、LGPL-3.0-only（按文件） |
| Breeze 图标主题 | LGPL-2.1-or-later、LGPL-3.0-or-later、CC-BY-SA-4.0（按文件） |

这些组件的完整许可证文本由发行版包提供。发布 AppImage 时必须随包收集对应文本，
并保证接收者能够取得 AppImage 所对应源码；不能只依赖系统里已有的许可证文件。

## 系统服务与外部程序

KWallet / Secret Service、XDG Desktop Portal、系统通知、系统托盘、外部 mpv / VLC
（仅在用户选择对应预设时）和图形驱动不由本项目打包，仍由用户系统提供，并受其
各自许可证约束。默认的内嵌播放使用随包分发的 libmpv，不需要宿主安装 mpv。

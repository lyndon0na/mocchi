# Anime4K v4.0.1

来自 <https://github.com/bloc97/Anime4K> 的 `v4.0.1` GLSL 着色器，MIT 许可，
完整文本见同目录 `LICENSE`。

这里只保留内置 A / B / C 三档 HQ 链路用到的文件，内容未修改；上游各模式的
完整说明见 `GLSL_Instructions.md`。程序通过 `include_str!` 编译进二进制，
首次播放时落到缓存目录，再把绝对路径交给 mpv 的 `glsl-shaders`。

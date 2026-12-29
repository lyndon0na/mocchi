//! 内置 Anime4K v4.0.1 着色器。
//!
//! shader 随二进制分发，首次播放时落到缓存目录，再把绝对路径交给 mpv 的
//! `glsl-shaders`。不读 `~/.config/mpv`，也不在运行时下载。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// 内置画质增强档位；数值与 QML 中的选项下标一致。
///
/// `Off`..`C` 的下标 0–3 保持不变（旧配置与界面历史值直接沿用），`Auto`
/// 追加在末尾；自动档位只是策略，最终会由 [`resolve`] 映射成具体档位。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anime4kMode {
    #[default]
    Off,
    A,
    B,
    C,
    Auto,
}

impl Anime4kMode {
    pub const fn index(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::A => 1,
            Self::B => 2,
            Self::C => 3,
            Self::Auto => 4,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::A,
            2 => Self::B,
            3 => Self::C,
            4 => Self::Auto,
            _ => Self::Off,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::A => "Anime4K A（高画质）",
            Self::B => "Anime4K B（均衡）",
            Self::C => "Anime4K C（轻量）",
            Self::Auto => "自动",
        }
    }

    /// 官方 v4.0.1 的 HQ 模式链路；顺序不能改。
    const fn shaders(self) -> &'static [&'static str] {
        match self {
            Self::Off | Self::Auto => &[],
            Self::A => &[
                "Anime4K_Clamp_Highlights.glsl",
                "Anime4K_Restore_CNN_VL.glsl",
                "Anime4K_Upscale_CNN_x2_VL.glsl",
                "Anime4K_AutoDownscalePre_x2.glsl",
                "Anime4K_AutoDownscalePre_x4.glsl",
                "Anime4K_Upscale_CNN_x2_M.glsl",
            ],
            Self::B => &[
                "Anime4K_Clamp_Highlights.glsl",
                "Anime4K_Restore_CNN_Soft_VL.glsl",
                "Anime4K_Upscale_CNN_x2_VL.glsl",
                "Anime4K_AutoDownscalePre_x2.glsl",
                "Anime4K_AutoDownscalePre_x4.glsl",
                "Anime4K_Upscale_CNN_x2_M.glsl",
            ],
            Self::C => &[
                "Anime4K_Clamp_Highlights.glsl",
                "Anime4K_Upscale_Denoise_CNN_x2_VL.glsl",
                "Anime4K_AutoDownscalePre_x2.glsl",
                "Anime4K_AutoDownscalePre_x4.glsl",
                "Anime4K_Upscale_CNN_x2_M.glsl",
            ],
        }
    }
}

/// mpv 实际使用的渲染后端（`gpu-api`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Vulkan,
    OpenGL,
}

/// 自动选档的输入：纯数据、不依赖真实 GPU，单元测试可直接构造。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoContext {
    /// 输出（视口）像素宽高；任一为 0 表示尚未拿到视口。
    pub output_width: u32,
    pub output_height: u32,
    pub backend: RenderBackend,
    /// 是否软件渲染（llvmpipe / lavapipe / swrast 等）。
    pub software: bool,
}

/// 一次解析的结果：实际生效档位（只会是 `Off`/`A`/`B`/`C`）与给界面看的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierDecision {
    pub tier: Anime4kMode,
    pub reason: String,
}

// 像素预算按常见分辨率取整：1080p≈2.07MP、1440p≈3.69MP、4K≈8.29MP。
const FHD_PIXELS: u64 = 2_500_000;
const QHD_PIXELS: u64 = 5_000_000;
const UHD_PIXELS: u64 = 9_000_000;

fn downgrade(tier: Anime4kMode) -> Anime4kMode {
    match tier {
        Anime4kMode::A => Anime4kMode::A,
        Anime4kMode::B => Anime4kMode::C,
        _ => Anime4kMode::Off,
    }
}

/// 把用户选择解析成实际档位。
///
/// 手动档位（`Off`/`A`/`B`/`C`）原样执行，自动策略不会覆盖显式选择；只有
/// `Auto` 才按输出分辨率、渲染后端与软件渲染标记选档：
/// - 软件渲染：一律关闭；
/// - ≤1080p：A；高于 1080p：B；4K：C；超过 4K：关闭；
/// - OpenGL 回退后端在高于 1080p 时再降一档（1440p→C，4K→关闭）。
pub fn resolve(requested: Anime4kMode, ctx: &AutoContext) -> TierDecision {
    if requested != Anime4kMode::Auto {
        return TierDecision {
            tier: requested,
            reason: String::new(),
        };
    }
    if ctx.software {
        return TierDecision {
            tier: Anime4kMode::Off,
            reason: "自动：软件渲染，已关闭超分".to_owned(),
        };
    }
    if ctx.output_width == 0 || ctx.output_height == 0 {
        return TierDecision {
            tier: Anime4kMode::A,
            reason: "自动：等待输出尺寸，暂按 1080p".to_owned(),
        };
    }
    let pixels = u64::from(ctx.output_width) * u64::from(ctx.output_height);
    let size = format!("{}×{}", ctx.output_width, ctx.output_height);
    let gl = ctx.backend == RenderBackend::OpenGL;
    if pixels <= FHD_PIXELS {
        return TierDecision {
            tier: Anime4kMode::A,
            reason: format!("自动：输出 {size}，使用 A 档"),
        };
    }
    if pixels <= QHD_PIXELS {
        return if gl {
            let tier = downgrade(Anime4kMode::B);
            TierDecision {
                tier,
                reason: format!("自动：OpenGL + {size}，已降档"),
            }
        } else {
            TierDecision {
                tier: Anime4kMode::B,
                reason: format!("自动：{size} 高于 1080p，已降档"),
            }
        };
    }
    if pixels <= UHD_PIXELS {
        return if gl {
            TierDecision {
                tier: Anime4kMode::Off,
                reason: format!("自动：OpenGL 4K 输出 {size}，已关闭"),
            }
        } else {
            TierDecision {
                tier: Anime4kMode::C,
                reason: format!("自动：4K 输出 {size}，已降档"),
            }
        };
    }
    TierDecision {
        tier: Anime4kMode::Off,
        reason: format!("自动：输出 {size} 超过 4K，已关闭"),
    }
}

/// 从环境变量与 DRM 渲染节点推断是否软件渲染；返回命中的依据。
///
/// `lookup` 与 `has_render_node` 由调用方注入，运行时读真实环境，单测直接给。
pub fn software_render_reason(
    backend: RenderBackend,
    lookup: impl Fn(&str) -> Option<String>,
    has_render_node: bool,
) -> Option<String> {
    let get = |name: &str| lookup(name).map(|value| value.trim().to_ascii_lowercase());
    if get("LIBGL_ALWAYS_SOFTWARE")
        .is_some_and(|value| matches!(value.as_str(), "1" | "true" | "yes" | "on"))
    {
        return Some("LIBGL_ALWAYS_SOFTWARE 强制软件渲染".to_owned());
    }
    for name in ["GALLIUM_DRIVER", "MESA_LOADER_DRIVER_OVERRIDE"] {
        if get(name)
            .is_some_and(|value| matches!(value.as_str(), "llvmpipe" | "softpipe" | "swrast"))
        {
            return Some(format!("{name} 指定了软件渲染驱动"));
        }
    }
    if backend == RenderBackend::Vulkan
        && ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"]
            .into_iter()
            .filter_map(get)
            .any(|value| value.contains("lvp_icd") || value.contains("lavapipe"))
    {
        return Some("Vulkan 只加载 lavapipe 软件驱动".to_owned());
    }
    if !has_render_node {
        return Some("没有 /dev/dri/renderD* 硬件渲染节点".to_owned());
    }
    None
}

/// 运行时探测：真实环境变量 + `/dev/dri/renderD*`。
pub(crate) fn runtime_software_reason(backend: RenderBackend) -> Option<String> {
    let has_render_node = std::fs::read_dir("/dev/dri").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
    });
    software_render_reason(backend, |name| std::env::var(name).ok(), has_render_node)
}

/// 编进二进制的 shader 原文；文件名与上游 v4.0.1 一致。
const SHADER_FILES: &[(&str, &str)] = &[
    (
        "Anime4K_Clamp_Highlights.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Clamp_Highlights.glsl"),
    ),
    (
        "Anime4K_Restore_CNN_VL.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Restore_CNN_VL.glsl"),
    ),
    (
        "Anime4K_Restore_CNN_Soft_VL.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Restore_CNN_Soft_VL.glsl"),
    ),
    (
        "Anime4K_Upscale_CNN_x2_VL.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Upscale_CNN_x2_VL.glsl"),
    ),
    (
        "Anime4K_Upscale_CNN_x2_M.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Upscale_CNN_x2_M.glsl"),
    ),
    (
        "Anime4K_AutoDownscalePre_x2.glsl",
        include_str!("../../../assets/anime4k/Anime4K_AutoDownscalePre_x2.glsl"),
    ),
    (
        "Anime4K_AutoDownscalePre_x4.glsl",
        include_str!("../../../assets/anime4k/Anime4K_AutoDownscalePre_x4.glsl"),
    ),
    (
        "Anime4K_Upscale_Denoise_CNN_x2_VL.glsl",
        include_str!("../../../assets/anime4k/Anime4K_Upscale_Denoise_CNN_x2_VL.glsl"),
    ),
];

/// mpv `glsl-shaders` 的值：`Off` 返回 `None`，其余返回以 `:` 分隔的绝对路径。
///
/// `Auto` 只是策略而非档位，调用前必须先经 [`resolve`] 得到具体档位；这里
/// 按关闭处理，避免漏解析时误开重档位。
pub(crate) fn option_value(mode: Anime4kMode) -> Result<Option<String>, String> {
    if matches!(mode, Anime4kMode::Off | Anime4kMode::Auto) {
        return Ok(None);
    }
    let dir = cache_dir();
    ensure_shader_files_cached(&dir, mode.shaders())?;
    let mut paths = Vec::with_capacity(mode.shaders().len());
    for name in mode.shaders() {
        paths.push(dir.join(name).to_string_lossy().into_owned());
    }
    Ok(Some(paths.join(":")))
}

fn cache_dir() -> PathBuf {
    if let Some(dir) = mocchi_xdg::env_path("MOCHI_SHADER_CACHE_DIR") {
        return dir;
    }
    mocchi_xdg::cache_dir()
        .join("shaders")
        .join("anime4k-v4.0.1")
}

fn ensure_shader_files_cached(dir: &Path, names: &[&str]) -> Result<(), String> {
    static VERIFIED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    let verified = VERIFIED.get_or_init(|| Mutex::new(HashSet::new()));
    let already_verified = verified
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(dir);
    if already_verified && names.iter().all(|name| dir.join(name).is_file()) {
        return Ok(());
    }
    ensure_shader_files(dir)?;
    verified
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(dir.to_path_buf());
    Ok(())
}

fn ensure_shader_files(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("创建着色器目录失败：{err}"))?;
    for (index, (name, content)) in SHADER_FILES.iter().enumerate() {
        let path = dir.join(name);
        // 已存在且内容一致就不重写：每次开播都落盘会白白制造 I/O。
        if std::fs::read_to_string(&path).is_ok_and(|existing| existing == *content) {
            continue;
        }
        let temp = dir.join(format!(".{name}.{}-{index}.tmp", std::process::id()));
        std::fs::write(&temp, content).map_err(|err| format!("写入着色器失败：{err}"))?;
        std::fs::rename(&temp, &path).map_err(|err| {
            let _ = std::fs::remove_file(&temp);
            format!("提交着色器失败：{err}")
        })?;
    }
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip_through_qml_index() {
        for mode in [
            Anime4kMode::Off,
            Anime4kMode::A,
            Anime4kMode::B,
            Anime4kMode::C,
            Anime4kMode::Auto,
        ] {
            assert_eq!(Anime4kMode::from_index(mode.index()), mode);
        }
        // 旧版只有 0–3 四个档位，下标含义不能变；`Auto` 追加在末尾。
        assert_eq!(Anime4kMode::Off.index(), 0);
        assert_eq!(Anime4kMode::A.index(), 1);
        assert_eq!(Anime4kMode::B.index(), 2);
        assert_eq!(Anime4kMode::C.index(), 3);
        assert_eq!(Anime4kMode::Auto.index(), 4);
        assert_eq!(Anime4kMode::from_index(99), Anime4kMode::Off);
    }

    #[test]
    fn every_preset_has_all_shaders_embedded() {
        for mode in [Anime4kMode::A, Anime4kMode::B, Anime4kMode::C] {
            assert!(!mode.shaders().is_empty());
            for name in mode.shaders() {
                assert!(
                    SHADER_FILES.iter().any(|(file, _)| file == name),
                    "{} 缺少 {name}",
                    mode.label()
                );
            }
        }
        assert!(Anime4kMode::Off.shaders().is_empty());
        assert!(Anime4kMode::Auto.shaders().is_empty());
    }

    #[test]
    fn off_needs_no_cache_directory() {
        assert_eq!(option_value(Anime4kMode::Off), Ok(None));
        assert_eq!(option_value(Anime4kMode::Auto), Ok(None));
    }

    fn hardware_vulkan(width: u32, height: u32) -> AutoContext {
        AutoContext {
            output_width: width,
            output_height: height,
            backend: RenderBackend::Vulkan,
            software: false,
        }
    }

    #[test]
    fn manual_modes_are_never_overridden() {
        let hostile = [
            AutoContext {
                software: true,
                ..hardware_vulkan(7680, 4320)
            },
            AutoContext {
                backend: RenderBackend::OpenGL,
                ..hardware_vulkan(3840, 2160)
            },
        ];
        for ctx in hostile {
            for mode in [
                Anime4kMode::Off,
                Anime4kMode::A,
                Anime4kMode::B,
                Anime4kMode::C,
            ] {
                let decision = resolve(mode, &ctx);
                assert_eq!(decision.tier, mode, "{mode:?} 被自动策略覆盖了");
                assert!(decision.reason.is_empty());
            }
        }
    }

    #[test]
    fn auto_disables_on_software_renderer() {
        for ctx in [
            AutoContext {
                software: true,
                ..hardware_vulkan(1920, 1080)
            },
            AutoContext {
                software: true,
                backend: RenderBackend::OpenGL,
                ..hardware_vulkan(3840, 2160)
            },
        ] {
            let decision = resolve(Anime4kMode::Auto, &ctx);
            assert_eq!(decision.tier, Anime4kMode::Off);
            assert!(decision.reason.contains("软件渲染"), "{}", decision.reason);
        }
    }

    #[test]
    fn auto_scales_tier_with_output_pixels() {
        let cases = [
            (1280, 720, Anime4kMode::A),
            (1920, 1080, Anime4kMode::A),
            (2560, 1440, Anime4kMode::B),
            (3840, 2160, Anime4kMode::C),
            (5120, 2880, Anime4kMode::Off),
            (7680, 4320, Anime4kMode::Off),
        ];
        for (width, height, expected) in cases {
            let decision = resolve(Anime4kMode::Auto, &hardware_vulkan(width, height));
            assert_eq!(decision.tier, expected, "{width}×{height}");
            assert!(
                decision.reason.contains(&format!("{width}×{height}")),
                "{}",
                decision.reason
            );
        }
    }

    #[test]
    fn auto_is_more_conservative_on_opengl_backend() {
        let cases = [
            (1920, 1080, Anime4kMode::A),
            (2560, 1440, Anime4kMode::C),
            (3840, 2160, Anime4kMode::Off),
        ];
        for (width, height, expected) in cases {
            let ctx = AutoContext {
                backend: RenderBackend::OpenGL,
                ..hardware_vulkan(width, height)
            };
            let decision = resolve(Anime4kMode::Auto, &ctx);
            assert_eq!(decision.tier, expected, "{width}×{height}");
            if expected != Anime4kMode::A {
                assert!(decision.reason.contains("OpenGL"), "{}", decision.reason);
            }
        }
    }

    #[test]
    fn auto_defaults_to_1080p_before_viewport_is_known() {
        let decision = resolve(Anime4kMode::Auto, &hardware_vulkan(0, 0));
        assert_eq!(decision.tier, Anime4kMode::A);
        assert!(decision.reason.contains("1080p"), "{}", decision.reason);
    }

    #[test]
    fn software_render_reason_checks_env_and_render_node() {
        let no_env = |_name: &str| None;
        fn env_lookup(
            pairs: &'static [(&'static str, &'static str)],
        ) -> impl Fn(&str) -> Option<String> {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        }
        assert_eq!(
            software_render_reason(RenderBackend::Vulkan, no_env, true),
            None
        );
        assert!(software_render_reason(RenderBackend::Vulkan, no_env, false)
            .is_some_and(|reason| reason.contains("renderD")));

        const LVP: &str = "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json";
        let cases: &[(&'static [(&'static str, &'static str)], RenderBackend)] = &[
            (&[("LIBGL_ALWAYS_SOFTWARE", "1")], RenderBackend::OpenGL),
            (&[("GALLIUM_DRIVER", "llvmpipe")], RenderBackend::Vulkan),
            (
                &[("MESA_LOADER_DRIVER_OVERRIDE", "softpipe")],
                RenderBackend::OpenGL,
            ),
            (&[("VK_DRIVER_FILES", LVP)], RenderBackend::Vulkan),
        ];
        for (pairs, backend) in cases {
            assert!(
                software_render_reason(*backend, env_lookup(pairs), true).is_some(),
                "{pairs:?} 应判定为软件渲染"
            );
        }
        // lavapipe 的 ICD 只影响 Vulkan 后端；OpenGL 走另一条驱动栈。
        assert_eq!(
            software_render_reason(
                RenderBackend::OpenGL,
                env_lookup(&[("VK_DRIVER_FILES", LVP)]),
                true
            ),
            None
        );
        assert_eq!(
            software_render_reason(
                RenderBackend::Vulkan,
                env_lookup(&[("LIBGL_ALWAYS_SOFTWARE", "0")]),
                true
            ),
            None
        );
    }

    #[test]
    fn writes_shaders_once_and_returns_absolute_paths() {
        let dir = std::env::temp_dir().join(format!("mocchi-anime4k-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ensure_shader_files(&dir).expect("写入着色器");
        for (name, content) in SHADER_FILES {
            let path = dir.join(name);
            assert_eq!(std::fs::read_to_string(&path).expect("读取"), *content);
        }
        // 第二次不应改动文件；mtime 不变即可证明走了复用分支。
        let before = std::fs::metadata(dir.join(SHADER_FILES[0].0))
            .and_then(|meta| meta.modified())
            .expect("mtime");
        ensure_shader_files(&dir).expect("复用着色器");
        let after = std::fs::metadata(dir.join(SHADER_FILES[0].0))
            .and_then(|meta| meta.modified())
            .expect("mtime");
        assert_eq!(before, after);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_check_repairs_missing_shader_file() {
        let dir =
            std::env::temp_dir().join(format!("mocchi-anime4k-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let name = SHADER_FILES[0].0;
        ensure_shader_files_cached(&dir, &[name]).expect("首次写入");
        std::fs::remove_file(dir.join(name)).expect("删除着色器");
        ensure_shader_files_cached(&dir, &[name]).expect("补回着色器");
        assert!(dir.join(name).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

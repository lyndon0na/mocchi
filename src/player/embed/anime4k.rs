//! 内置 Anime4K v4.0.1 着色器。
//!
//! shader 随二进制分发，首次播放时落到缓存目录，再把绝对路径交给 mpv 的
//! `glsl-shaders`。不读 `~/.config/mpv`，也不在运行时下载。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// 内置画质增强档位；数值与 QML 中的选项下标一致。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anime4kMode {
    #[default]
    Off,
    A,
    B,
    C,
}

impl Anime4kMode {
    pub const fn index(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::A => 1,
            Self::B => 2,
            Self::C => 3,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::A,
            2 => Self::B,
            3 => Self::C,
            _ => Self::Off,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::A => "Anime4K A（高画质）",
            Self::B => "Anime4K B（均衡）",
            Self::C => "Anime4K C（轻量）",
        }
    }

    /// 官方 v4.0.1 的 HQ 模式链路；顺序不能改。
    const fn shaders(self) -> &'static [&'static str] {
        match self {
            Self::Off => &[],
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
pub(crate) fn option_value(mode: Anime4kMode) -> Result<Option<String>, String> {
    if mode == Anime4kMode::Off {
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
    if let Some(dir) = ani_xdg::env_path("ANI_SHADER_CACHE_DIR") {
        return dir;
    }
    ani_xdg::cache_dir().join("shaders").join("anime4k-v4.0.1")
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
        ] {
            assert_eq!(Anime4kMode::from_index(mode.index()), mode);
        }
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
    }

    #[test]
    fn off_needs_no_cache_directory() {
        assert_eq!(option_value(Anime4kMode::Off), Ok(None));
    }

    #[test]
    fn writes_shaders_once_and_returns_absolute_paths() {
        let dir = std::env::temp_dir().join(format!("ani-anime4k-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("ani-anime4k-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let name = SHADER_FILES[0].0;
        ensure_shader_files_cached(&dir, &[name]).expect("首次写入");
        std::fs::remove_file(dir.join(name)).expect("删除着色器");
        ensure_shader_files_cached(&dir, &[name]).expect("补回着色器");
        assert!(dir.join(name).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

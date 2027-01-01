mod bangumi;
#[allow(clippy::drop_non_drop, clippy::too_many_arguments)]
mod bangumi_bridge;
mod cache_scan;
#[allow(clippy::drop_non_drop, clippy::too_many_arguments)]
mod cxxqt_object;
#[allow(clippy::drop_non_drop, clippy::too_many_arguments)]
mod danmaku_bridge;
mod danmaku_prefs;
#[allow(clippy::too_many_arguments)]
mod downloads;
mod history;
mod home_hidden;
mod kazumi_plugins;
mod media;
mod pikpak;
mod pikpak_bridge;
mod player;
mod player_prefs;
mod search_history;
mod secret;
mod session;
mod settings;
mod source_bridge;
mod source_plan;
mod source_prefs;
mod source_subscriptions;
mod store;
mod stream_registry;
mod stream_scores;
mod stream_webview;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

extern "C" {
    fn mocchi_install_message_handler();
    fn mocchi_install_app_icon();
    fn mocchi_install_image_cache(engine: *mut std::ffi::c_void);
    fn mocchi_install_source_icon_provider(engine: *mut std::ffi::c_void);
    fn mocchi_install_rounded_mask_item(engine: *mut std::ffi::c_void);
    fn mocchi_install_cover_palette(engine: *mut std::ffi::c_void);
    fn mocchi_install_window_palette(engine: *mut std::ffi::c_void);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn configure_malloc() {
    // glibc 在释放大块 mmap 分配后会动态抬高 mmap 阈值，之后解码器多线程里
    // 数 MiB 的帧缓冲会落进各自的 arena；线程退出后 malloc_trim 收不回这些
    // 空闲块，播放过 720p / 1080p / 4K 视频可长期残留数十到上百 MiB。
    // 固定阈值让视频帧这类大缓冲始终走 mmap，释放即归还内核。
    let overridden = std::env::var_os("MALLOC_MMAP_THRESHOLD_").is_some()
        || std::env::var_os("GLIBC_TUNABLES")
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value.contains("glibc.malloc.mmap_threshold"));
    if !overridden {
        const MMAP_THRESHOLD_BYTES: std::os::raw::c_int = 1024 * 1024;
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD_BYTES);
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn configure_malloc() {}

fn main() {
    configure_malloc();
    unsafe { mocchi_install_message_handler() };

    // Qt Quick 默认走 Vulkan RHI；OpenGL 后端会为距离场字形图集额外保留
    // 一份 CPU QDistanceField 镜像，配合大纹理上限可能占用数百 MB。
    // 用户仍可用 QSG_RHI_BACKEND=opengl 显式回退。
    if std::env::var_os("QSG_RHI_BACKEND").is_none() {
        std::env::set_var("QSG_RHI_BACKEND", "vulkan");
    }
    if std::env::var_os("QSG_DISTANCEFIELD_MAX_TEXTURE_SIZE").is_none() {
        std::env::set_var("QSG_DISTANCEFIELD_MAX_TEXTURE_SIZE", "4096");
    }
    if std::env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        std::env::set_var("QT_QUICK_CONTROLS_STYLE", "org.kde.desktop");
    }

    let mut app = QGuiApplication::new();

    QGuiApplication::set_desktop_file_name(&QString::from("io.github.lyndon0na.Mocchi"));
    unsafe { mocchi_install_app_icon() };
    if let Some(app) = app.as_mut() {
        app.set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }

    let mut engine = QQmlApplicationEngine::new();
    unsafe { mocchi_install_image_cache(engine.as_ptr() as *mut std::ffi::c_void) };
    unsafe { mocchi_install_source_icon_provider(engine.as_ptr() as *mut std::ffi::c_void) };
    unsafe { mocchi_install_rounded_mask_item(engine.as_ptr() as *mut std::ffi::c_void) };
    unsafe { mocchi_install_cover_palette(engine.as_ptr() as *mut std::ffi::c_void) };
    unsafe { mocchi_install_window_palette(engine.as_ptr() as *mut std::ffi::c_void) };
    if let Some(engine) = engine.as_mut() {
        let benchmark = std::env::args().any(|arg| arg == "--danmaku-benchmark");
        let self_test = std::env::args().any(|arg| arg == "--danmaku-selftest");
        let entry = if benchmark {
            "qrc:/qt/qml/io/mocchi/qml/bench/DanmakuBenchmark.qml"
        } else if self_test {
            "qrc:/qt/qml/io/mocchi/qml/bench/DanmakuSelfTest.qml"
        } else {
            "qrc:/qt/qml/io/mocchi/qml/main.qml"
        };
        engine.load(&QUrl::from(entry));
    }

    if let Some(app) = app.as_mut() {
        app.exec();
    }
    stream_webview::shutdown();
}

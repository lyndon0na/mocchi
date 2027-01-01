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

fn main() {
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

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
    fn mocchi_install_cover_palette(engine: *mut std::ffi::c_void);
    fn mocchi_install_window_palette(engine: *mut std::ffi::c_void);
}

fn main() {
    unsafe { mocchi_install_message_handler() };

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
    unsafe { mocchi_install_cover_palette(engine.as_ptr() as *mut std::ffi::c_void) };
    unsafe { mocchi_install_window_palette(engine.as_ptr() as *mut std::ffi::c_void) };
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/io/mocchi/qml/main.qml"));
    }

    if let Some(app) = app.as_mut() {
        app.exec();
    }
    stream_webview::shutdown();
}

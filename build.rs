use cxx_qt_build::{CxxQtBuilder, QResource, QResources, QmlModule};
use qt_build_utils::QResourceFile;

const QML_FILES: &[&str] = &[
    "qml/main.qml",
    "qml/Sidebar.qml",
    "qml/pages/CalendarPage.qml",
    "qml/pages/DownloadsPage.qml",
    "qml/pages/LibraryPage.qml",
    "qml/pages/MyAnimePage.qml",
    "qml/pages/PlayerPage.qml",
    "qml/pages/SearchPage.qml",
    "qml/pages/SettingsPage.qml",
    "qml/pages/SubjectPage.qml",
    "qml/dialogs/ConfirmDialog.qml",
    "qml/dialogs/BtDialog.qml",
    "qml/dialogs/BtEpisodeDialog.qml",
    "qml/dialogs/EpisodeDialog.qml",
    "qml/dialogs/LoginDialog.qml",
    "qml/dialogs/PikPakLoginDialog.qml",
    "qml/components/AirStatusBadge.qml",
    "qml/components/AiringScheduleSkeleton.qml",
    "qml/components/ChipTab.qml",
    "qml/components/ChipTabBar.qml",
    "qml/components/ContinueSkeleton.qml",
    "qml/components/DetailSkeleton.qml",
    "qml/components/ElidedLabel.qml",
    "qml/components/ElidedText.qml",
    "qml/components/ErrorBanner.qml",
    "qml/components/FilterChip.qml",
    "qml/components/FluidFlow.qml",
    "qml/components/KComboBox.qml",
    "qml/components/KFlatButton.qml",
    "qml/components/KScrollBar.qml",
    "qml/components/KSwitch.qml",
    "qml/components/KTextField.qml",
    "qml/components/KTheme.qml",
    "qml/components/NavIcon.qml",
    "qml/components/RefreshButton.qml",
    "qml/components/RoundedImage.qml",
    "qml/components/StatusView.qml",
    "qml/settings/BangumiAccountPanel.qml",
    "qml/settings/PeerBlacklistPanel.qml",
    "qml/settings/PikPakPanel.qml",
    "qml/settings/SettingsCatalog.qml",
    "qml/settings/SettingsGroupContent.qml",
    "qml/settings/SettingsPluginsPanel.qml",
    "qml/settings/SettingsNote.qml",
    "qml/settings/SettingsRow.qml",
    "qml/settings/SettingsRows.qml",
    "qml/settings/SettingsSegmented.qml",
    "qml/settings/SettingsSelect.qml",
    "qml/settings/SettingsSourceCard.qml",
    "qml/settings/SettingsSourceDetail.qml",
    "qml/settings/SettingsSourceExtensionCard.qml",
    "qml/settings/SettingsSubscriptionPanel.qml",
    "qml/settings/SettingsSwitch.qml",
    "qml/settings/SettingsVariantRail.qml",
    "qml/home/HomeCompletedRow.qml",
    "qml/home/HomeFoldRow.qml",
    "qml/home/HomeHero.qml",
    "qml/home/HomeHistoryRow.qml",
    "qml/home/HomePosterShelf.qml",
    "qml/home/HomePosterTile.qml",
    "qml/home/HomeRemoveButton.qml",
    "qml/home/HomeTimeline.qml",
    "qml/player/PlaybackPopover.qml",
    "qml/player/PlaybackPopoverRow.qml",
    "qml/player/PlaybackSpeedPanel.qml",
    "qml/player/PlaybackSubtitlePanel.qml",
    "qml/player/PlaybackDanmakuPanel.qml",
    "qml/player/DanmakuTitleDialog.qml",
    "qml/player/PlaybackTrackMenu.qml",
    "qml/player/DanmakuOverlay.qml",
    "qml/bench/LegacyDanmakuOverlay.qml",
    "qml/bench/DanmakuBenchmark.qml",
    "qml/bench/DanmakuSelfTest.qml",
    "qml/player/PlayerEpisodePanel.qml",
    "qml/player/PlayerEpisodeTheme.qml",
    "qml/player/PlayerIconButton.qml",
    "qml/player/PlayerStepper.qml",
    "qml/player/PlayerSwatchRow.qml",
    "qml/subject/EpisodeSkeletonTile.qml",
    "qml/subject/EpisodeTile.qml",
    "qml/subject/SubjectCard.qml",
    "qml/subject/SubjectMainSections.qml",
    "qml/subject/SubjectSidePanel.qml",
    "qml/subject/SubjectSkeletonCard.qml",
    "qml/subject/SubjectSkeletonGrid.qml",
    "qml/subject/SubjectTheme.qml",
    "qml/downloads/CacheGroup.qml",
    "qml/downloads/CacheGroupNav.qml",
    "qml/downloads/DownloadRow.qml",
];

const CPP_FILES: &[&str] = &[
    "cpp/image_cache.cpp",
    "cpp/xdg.cpp",
    "cpp/source_icon_provider.cpp",
    "cpp/rounded_mask_item.cpp",
    "cpp/cover_palette.cpp",
    "cpp/window_palette.cpp",
    "cpp/mpv_video_item.h",
    "cpp/mpv_video_item.cpp",
    "cpp/danmaku_item.h",
    "cpp/danmaku_item.cpp",
    "cpp/frame_probe.h",
    "cpp/frame_probe.cpp",
    "cpp/wayland_video_surface.h",
    "cpp/wayland_video_surface.cpp",
    "cpp/app_platform.h",
    "cpp/app_platform.cpp",
    "cpp/protocol/color-management-v1-protocol.cpp",
    "cpp/protocol/content-type-v1-protocol.cpp",
    "cpp/protocol/linux-dmabuf-v1-protocol.cpp",
    "cpp/protocol/presentation-time-protocol.cpp",
    "cpp/protocol/viewporter-protocol.cpp",
];

const CPP_HEADERS: &[&str] = &[
    "cpp/image_cache.h",
    "cpp/xdg.h",
    "cpp/source_icon_provider.h",
    "cpp/rounded_mask_item.h",
    "cpp/cover_palette.h",
    "cpp/embed_ffi.h",
    "cpp/protocol/color-management-v1-client-protocol.h",
    "cpp/protocol/content-type-v1-client-protocol.h",
    "cpp/protocol/linux-dmabuf-v1-client-protocol.h",
    "cpp/protocol/presentation-time-client-protocol.h",
    "cpp/protocol/viewporter-client-protocol.h",
    "cpp/window_palette.h",
];

fn require_libmpv() {
    let found = std::process::Command::new("pkg-config")
        .args(["--exists", "mpv"])
        .status()
        .is_ok_and(|status| status.success());
    assert!(
        found,
        "未找到 libmpv 开发文件。Fedora: sudo dnf install mpv-devel"
    );
}

fn compile_shader(input: &str, output: &std::path::Path) {
    let compiler = ["qsb-qt6", "qsb"]
        .into_iter()
        .find(|candidate| {
            std::process::Command::new(candidate)
                .arg("--version")
                .output()
                .is_ok_and(|result| result.status.success())
        })
        .expect("未找到 qsb-qt6/qsb。请安装 Qt Shader Tools");
    let status = std::process::Command::new(compiler)
        .args(["--qt6", "-o"])
        .arg(output)
        .arg(input)
        .status()
        .unwrap_or_else(|error| panic!("无法运行 {compiler}: {error}"));
    assert!(status.success(), "{compiler} 编译 {input} 失败");
}

fn main() {
    require_libmpv();
    println!("cargo:rustc-link-lib=wayland-client");

    for file in QML_FILES {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rerun-if-changed=src/cxxqt_object.rs");
    for file in CPP_FILES.iter().chain(CPP_HEADERS) {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rerun-if-changed=assets/bangumi-mark.svg");
    println!("cargo:rerun-if-changed=shaders/danmaku_atlas.vert");
    println!("cargo:rerun-if-changed=shaders/danmaku_atlas.frag");

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let shader_dir = out_dir.join("shaders");
    std::fs::create_dir_all(&shader_dir).expect("创建 shader 输出目录失败");
    let vertex_shader = shader_dir.join("danmaku_atlas.vert.qsb");
    let fragment_shader = shader_dir.join("danmaku_atlas.frag.qsb");
    compile_shader("shaders/danmaku_atlas.vert", &vertex_shader);
    compile_shader("shaders/danmaku_atlas.frag", &fragment_shader);

    let mut module = QmlModule::new("io.mocchi")
        .depend("QtQuick")
        .depend("QtCore");
    for file in QML_FILES {
        module = module.qml_file(*file);
    }

    let mut builder = CxxQtBuilder::new_qml_module(module)
        .crate_include_root(None)
        .qrc_resources(
            QResources::new()
                .resource(QResource::new().prefix("/").file("assets/icon.svg"))
                .resource(QResource::new().prefix("/").file("assets/bangumi-mark.svg"))
                .resource(QResource::new().prefix("/").file(
                    QResourceFile::new(&vertex_shader).alias("shaders/danmaku_atlas.vert.qsb"),
                ))
                .resource(QResource::new().prefix("/").file(
                    QResourceFile::new(&fragment_shader).alias("shaders/danmaku_atlas.frag.qsb"),
                )),
        )
        .files([
            "src/cxxqt_object.rs",
            "src/danmaku_bridge.rs",
            "src/bangumi_bridge.rs",
            "src/source_bridge.rs",
            "src/pikpak_bridge.rs",
            "src/downloads.rs",
        ])
        .qt_module("Quick")
        .qt_module("Qml")
        .qt_module("Network");
    for file in CPP_FILES {
        builder = builder.cpp_file(*file);
    }
    // 手写的 QObject 头文件需要显式交给 cxx-qt-build 跑 moc。
    builder = builder.cpp_file("cpp/rounded_mask_item.h");
    builder = builder.cpp_file("cpp/cover_palette.h");
    builder = builder.cpp_file("cpp/window_palette.h");
    builder.build();
}

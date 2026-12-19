use cxx_qt_build::{CxxQtBuilder, QmlModule, QResource, QResources};

const QML_FILES: &[&str] = &[
    "qml/main.qml",
    "qml/KTheme.qml",
    "qml/KScrollBar.qml",
    "qml/KFlatButton.qml",
    "qml/ChipTab.qml",
    "qml/ChipTabBar.qml",
    "qml/FilterChip.qml",
    "qml/KTextField.qml",
    "qml/KComboBox.qml",
    "qml/KSwitch.qml",
    "qml/PlayerPage.qml",
    "qml/PlayerEpisodePanel.qml",
    "qml/NavIcon.qml",
    "qml/PlayerIconButton.qml",
    "qml/PlayerStepper.qml",
    "qml/PlayerSwatchRow.qml",
    "qml/PlaybackPopover.qml",
    "qml/PlaybackPopoverRow.qml",
    "qml/PlaybackTrackMenu.qml",
    "qml/PlaybackSpeedPanel.qml",
    "qml/PlaybackSubtitlePanel.qml",
    "qml/Sidebar.qml",
    "qml/LibraryPage.qml",
    "qml/HomeHero.qml",
    "qml/HomeRemoveButton.qml",
    "qml/HomeWaitingRow.qml",
    "qml/HomeContinueCard.qml",
    "qml/HomeCompletedCard.qml",
    "qml/HomeHistoryRow.qml",
    "qml/MyAnimePage.qml",
    "qml/RefreshButton.qml",
    "qml/FluidFlow.qml",
    "qml/RoundedImage.qml",
    "qml/ContinueCard.qml",
    "qml/SearchPage.qml",
    "qml/SubjectPage.qml",
    "qml/SubjectTheme.qml",
    "qml/SubjectSidePanel.qml",
    "qml/SubjectMainSections.qml",
    "qml/EpisodeDialog.qml",
    "qml/LoginDialog.qml",
    "qml/BtDialog.qml",
    "qml/BtEpisodeDialog.qml",
    "qml/SubjectCard.qml",
    "qml/SubjectSkeletonCard.qml",
    "qml/SubjectSkeletonGrid.qml",
    "qml/EpisodeTile.qml",
    "qml/EpisodeSkeletonTile.qml",
    "qml/DetailSkeleton.qml",
    "qml/StatusView.qml",
    "qml/ErrorBanner.qml",
    "qml/SettingsPage.qml",
    "qml/PikPakLoginDialog.qml",
    "qml/DownloadsPage.qml",
    "qml/DownloadRow.qml",
    "qml/CacheGroup.qml",
    "qml/CacheGroupNav.qml",
];

const CPP_FILES: &[&str] = &[
    "cpp/image_cache.cpp",
    "cpp/cover_palette.cpp",
    "cpp/mpv_video_item.h",
    "cpp/mpv_video_item.cpp",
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
    "cpp/cover_palette.h",
    "cpp/embed_ffi.h",
    "cpp/protocol/color-management-v1-client-protocol.h",
    "cpp/protocol/content-type-v1-client-protocol.h",
    "cpp/protocol/linux-dmabuf-v1-client-protocol.h",
    "cpp/protocol/presentation-time-client-protocol.h",
    "cpp/protocol/viewporter-client-protocol.h",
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

    let mut module = QmlModule::new("io.ani")
        .depend("QtQuick")
        .depend("QtCore");
    for file in QML_FILES {
        module = module.qml_file(*file);
    }

    let mut builder = CxxQtBuilder::new_qml_module(module)
        .qrc_resources(
            QResources::new().resource(QResource::new().prefix("/").file("assets/icon.svg")),
        )
        .files([
            "src/cxxqt_object.rs",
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
    builder = builder.cpp_file("cpp/cover_palette.h");
    builder.build();
}

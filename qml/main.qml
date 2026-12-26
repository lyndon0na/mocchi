import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Shapes
import io.ani 1.0

ApplicationWindow {
    id: root

    width: 1180
    height: 760
    minimumWidth: 900
    minimumHeight: 620
    visible: true
    title: "ani-qt"
    // 视频是 Qt 窗口下面的原生 wl_subsurface；窗口始终保持透明，
    // 非播放页由下面这层 QML 背景负责不透明，避免退出播放时切换
    // 窗口 alpha 造成一帧闪烁。
    color: "transparent"

    palette.window: theme.surface
    palette.windowText: theme.textPrimary
    palette.base: theme.base
    palette.text: theme.textPrimary
    palette.button: theme.button
    palette.buttonText: theme.textPrimary
    palette.placeholderText: theme.textMuted
    palette.mid: theme.hairline
    palette.highlight: theme.accent
    palette.highlightedText: theme.accentForeground

    KTheme {
        id: theme
        nsfwBlur: backend.nsfwBlur
    }

    Player {
        id: backend
    }

    Bangumi {
        id: bangumi
    }

    Source {
        id: source
    }

    PikPak {
        id: pikpak
    }

    Downloads {
        id: downloads
    }

    // 0 继续 / 1 探索 / 2 详情 / 3 播放器 / 4 设置 / 5 追番 / 6 下载
    property int route: 0
    property int previousRoute: 0
    property int detailReturnRoute: 0
    readonly property bool playerMode: route === 3
    // StackLayout 不含播放器页：设置、追番、下载依次排在详情页之后。
    readonly property int sectionIndex: {
        switch (route) {
        case 4: return 3
        case 5: return 4
        case 6: return 5
        default: return Math.min(route, 2)
        }
    }
    property int pageSlide: 0
    property int pageLift: theme.motionPageLift
    property real pageFadeFrom: 0

    function navigate(index) {
        if (index === 3 && route !== 3)
            previousRoute = route
        if (index !== 3)
            setPageTransition(route, index)
        route = index
    }

    function enterPlayer() {
        if (route !== 3) {
            previousRoute = route
            route = 3
        }
    }

    function openSubject(id) {
        if (route !== 2)
            detailReturnRoute = route
        previousRoute = route
        setPageTransition(route, 2)
        subjectPage.subjectId = id
        route = 2
    }

    function goBack() {
        setPageTransition(route, previousRoute)
        route = previousRoute
    }

    function backFromDetail() {
        setPageTransition(route, detailReturnRoute)
        route = detailReturnRoute
    }

    // 侧栏从上到下的页面顺序，用来判断纵向转场方向。
    function routeOrder(route) {
        switch (route) {
        case 0: return 0
        case 5: return 1
        case 1: return 2
        case 6: return 3
        case 4: return 4
        default: return -1
        }
    }

    // 详情页只做横向滑入，避免和淡入叠成竖向移动的观感。
    function setPageTransition(fromRoute, toRoute) {
        if (toRoute === 2 && fromRoute !== 2) {
            pageSlide = theme.motionPageSlide
            pageLift = 0
            pageFadeFrom = 0.5
        } else if (fromRoute === 2 && toRoute !== 2) {
            pageSlide = -theme.motionPageSlide
            pageLift = 0
            pageFadeFrom = 0.5
        } else {
            var fromOrder = routeOrder(fromRoute)
            var toOrder = routeOrder(toRoute)
            pageSlide = 0
            // 切到侧栏下方的页面时从上往下滑入，切到上方时从下往上滑入。
            pageLift = fromOrder < 0 || toOrder < 0 || fromOrder === toOrder
                ? 0
                : (toOrder > fromOrder
                    ? -theme.motionPageLift : theme.motionPageLift)
            pageFadeFrom = 0
        }
    }

    function toggleFullscreen() {
        if (root.visibility === Window.FullScreen)
            root.visibility = Window.Windowed
        else
            root.visibility = Window.FullScreen
    }

    function hasPageTitleBarPalette() {
        return (root.route === 2 && subjectPage.subjectId > 0)
            || (root.route === 0 && libraryPage.hasCoverColor)
            || root.route === 3
    }

    function syncWindowDecoration(force) {
        // 全屏时 KWin 没有服务端装饰，此时提交调色板会在退出全屏后被
        // 旧装饰状态覆盖；等退出全屏后再同步当前路由的配色。
        if (root.visibility === Window.FullScreen)
            return
        if (root.route === 2 && subjectPage.subjectId > 0)
            WindowPalette.apply(root, subjectPage.titleBarPalette, !!force)
        else if (root.route === 0 && libraryPage.hasCoverColor)
            WindowPalette.apply(root, libraryPage.titleBarPalette, !!force)
        else if (root.route === 3)
            WindowPalette.apply(root, playerPage.titleBarPalette, !!force)
        else
            WindowPalette.apply(root, theme.titleBarPalette, !!force)
    }

    Connections {
        target: subjectPage
        function onTitleBarPaletteChanged() {
            if (root.route === 2 && subjectPage.subjectId > 0)
                root.syncWindowDecoration()
        }
    }

    Connections {
        target: libraryPage
        function onTitleBarPaletteChanged() {
            if (root.route === 0)
                root.syncWindowDecoration()
        }
    }

    Connections {
        target: playerPage
        function onTitleBarPaletteChanged() {
            if (root.route === 3)
                root.syncWindowDecoration()
        }
    }

    Connections {
        target: theme
        function onTitleBarPaletteChanged() {
            if (!root.hasPageTitleBarPalette())
                root.syncWindowDecoration()
        }
    }

    Timer {
        id: windowDecorationTimer
        interval: 80
        onTriggered: root.syncWindowDecoration(true)
    }

    onVisibilityChanged: {
        if (root.visibility !== Window.FullScreen) {
            root.syncWindowDecoration(true)
            windowDecorationTimer.restart()
        }
    }

    onRouteChanged: {
        var wasFullscreen = root.visibility === Window.FullScreen
        if (route !== 3) {
            playerPage.cancelNext()
            subjectPage.cancelAutoPlay()
            if (wasFullscreen)
                root.visibility = Window.Windowed
            if (backend.hasVideo)
                stopVideoTimer.restart()
        }
        if (!wasFullscreen)
            root.syncWindowDecoration()
    }

    // 等非播放页先画出不透明背景，再拆视频 surface；避免退出时
    // 合成器短暂看到窗口底层。
    Timer {
        id: stopVideoTimer
        interval: 90
        onTriggered: {
            if (!root.playerMode)
                backend.stopKeepDownloading()
        }
    }

    ParallelAnimation {
        id: pageTransition

        NumberAnimation {
            target: contentStack
            property: "opacity"
            from: root.pageFadeFrom
            to: 1
            duration: theme.motionPage
            easing.type: Easing.OutCubic
        }

        NumberAnimation {
            target: contentMotion
            property: "x"
            from: root.pageSlide
            to: 0
            duration: theme.motionPage
            easing.type: Easing.OutCubic
        }

        NumberAnimation {
            target: contentMotion
            property: "y"
            from: root.pageLift
            to: 0
            duration: theme.motionPage
            easing.type: Easing.OutCubic
        }
    }

    Rectangle {
        anchors.fill: parent
        visible: !root.playerMode
        color: theme.surface
        gradient: Gradient {
            GradientStop {
                position: 0.0
                color: root.route === 0 ? libraryPage.pageBgTop : theme.surface
            }
            GradientStop {
                position: 0.55
                color: root.route === 0 ? libraryPage.pageBgMid : theme.surface
            }
            GradientStop {
                position: 1.0
                color: root.route === 0 ? libraryPage.pageBgBottom : theme.surface
            }
        }

        // 继续页主推封面取色的氛围层：主色聚在封面一侧，辅色铺向右上
        // 与标题区，跨侧栏与主面板铺满窗口，顶部再与标题栏同色收口。
        Item {
            id: continueAmbience
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            // 最大半径 520、中心在标题下方约 200，760px 内已完全淡出。
            height: Math.min(parent.height, 760)
            visible: root.route === 0 && libraryPage.hasCoverColor

            Shape {
                anchors.fill: parent

                ShapePath {
                    fillColor: "transparent"
                    strokeWidth: 0
                    fillGradient: RadialGradient {
                        id: continuePrimaryGlow

                        centerX: sidebar.railWidth + libraryPage.ambientPrimaryX
                        centerY: libraryPage.ambientPrimaryY
                        centerRadius: libraryPage.ambientPrimaryRadius
                        focalX: continuePrimaryGlow.centerX
                        focalY: continuePrimaryGlow.centerY

                        GradientStop {
                            position: 0.0
                            color: Qt.rgba(libraryPage.heroGlowPrimary.r,
                                           libraryPage.heroGlowPrimary.g,
                                           libraryPage.heroGlowPrimary.b,
                                           theme.darkMode ? 0.34 : 0.17)
                        }
                        GradientStop {
                            position: 0.52
                            color: Qt.rgba(libraryPage.heroGlowPrimary.r,
                                           libraryPage.heroGlowPrimary.g,
                                           libraryPage.heroGlowPrimary.b,
                                           theme.darkMode ? 0.15 : 0.075)
                        }
                        GradientStop {
                            position: 1.0
                            color: Qt.rgba(libraryPage.heroGlowPrimary.r,
                                           libraryPage.heroGlowPrimary.g,
                                           libraryPage.heroGlowPrimary.b, 0)
                        }
                    }

                    startX: 0
                    startY: 0
                    PathLine { x: continueAmbience.width; y: 0 }
                    PathLine { x: continueAmbience.width; y: continueAmbience.height }
                    PathLine { x: 0; y: continueAmbience.height }
                    PathLine { x: 0; y: 0 }
                }
            }

            Shape {
                anchors.fill: parent

                ShapePath {
                    fillColor: "transparent"
                    strokeWidth: 0
                    fillGradient: RadialGradient {
                        id: continueSecondaryGlow

                        centerX: sidebar.railWidth + libraryPage.ambientSecondaryX
                        centerY: libraryPage.ambientSecondaryY
                        centerRadius: libraryPage.ambientSecondaryRadius
                        focalX: continueSecondaryGlow.centerX
                        focalY: continueSecondaryGlow.centerY

                        GradientStop {
                            position: 0.0
                            color: Qt.rgba(libraryPage.heroGlowSecondary.r,
                                           libraryPage.heroGlowSecondary.g,
                                           libraryPage.heroGlowSecondary.b,
                                           theme.darkMode ? 0.26 : 0.13)
                        }
                        GradientStop {
                            position: 0.55
                            color: Qt.rgba(libraryPage.heroGlowSecondary.r,
                                           libraryPage.heroGlowSecondary.g,
                                           libraryPage.heroGlowSecondary.b,
                                           theme.darkMode ? 0.11 : 0.055)
                        }
                        GradientStop {
                            position: 1.0
                            color: Qt.rgba(libraryPage.heroGlowSecondary.r,
                                           libraryPage.heroGlowSecondary.g,
                                           libraryPage.heroGlowSecondary.b, 0)
                        }
                    }

                    startX: 0
                    startY: 0
                    PathLine { x: continueAmbience.width; y: 0 }
                    PathLine { x: continueAmbience.width; y: continueAmbience.height }
                    PathLine { x: 0; y: continueAmbience.height }
                    PathLine { x: 0; y: 0 }
                }
            }

            Rectangle {
                width: parent.width
                height: Math.min(parent.height, 96)
                gradient: Gradient {
                    GradientStop { position: 0.0; color: libraryPage.pageBgTop }
                    GradientStop {
                        position: 1.0
                        color: Qt.rgba(libraryPage.pageBgTop.r,
                                       libraryPage.pageBgTop.g,
                                       libraryPage.pageBgTop.b, 0)
                    }
                }
            }
        }

        RowLayout {
            anchors.fill: parent
            spacing: 0

            Sidebar {
                id: sidebar
                Layout.fillHeight: true
                Layout.preferredWidth: sidebar.railWidth
                // 详情页铺满整窗，不显示侧栏。
                visible: root.route !== 2
                theme: theme
                backdrop: root.route === 0 ? "transparent" : theme.surface
                currentRoute: root.route
                activeDownloads: downloads.activeCount
                onNavigate: function (index) { root.navigate(index) }
            }

            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true

                StackLayout {
                    id: contentStack
                    anchors.fill: parent
                    currentIndex: root.sectionIndex
                    opacity: 1
                    transform: Translate {
                        id: contentMotion
                    }

                    onCurrentIndexChanged: pageTransition.restart()

                    LibraryPage {
                        id: libraryPage
                        backend: backend
                        bangumi: bangumi
                        theme: theme
                        active: root.route === 0
                        windowActive: root.active
                        onResumeRequested: function (key) {
                            backend.resumeHistory(key)
                            root.enterPlayer()
                        }
                        onRemoveHistoryRequested: function (key) {
                            backend.removeHistory(key)
                        }
                        onPlayEpisodeRequested: function (item) {
                            subjectPage.playOnDeck(item)
                            root.enterPlayer()
                        }
                        onOpenSubjectRequested: function (id) {
                            root.openSubject(id)
                        }
                        onBrowseLibraryRequested: {
                            myAnimePage.showWatching()
                            root.navigate(5)
                        }
                        onExploreRequested: root.navigate(1)
                        onLoginRequested: loginDialog.open()
                    }

                    SearchPage {
                        id: searchPage
                        bangumi: bangumi
                        backend: backend
                        theme: theme
                        active: root.route === 1
                        windowActive: root.active
                        onOpenSubject: function (id) { root.openSubject(id) }
                    }

                    SubjectPage {
                        id: subjectPage
                        bangumi: bangumi
                        theme: theme
                        source: source
                        backend: backend
                        active: root.route === 2
                        onBack: root.backFromDetail()
                        onPlayRequested: root.enterPlayer()
                        onNextEpisodeReady: function (item) { playerPage.scheduleNext(item) }
                        onOpenSubject: function (id) { root.openSubject(id) }
                    }

                    SettingsPage {
                        id: settingsPage
                        bangumi: bangumi
                        pikpak: pikpak
                        backend: backend
                        source: source
                        theme: theme
                        active: root.route === 4
                        onBangumiLoginRequested: loginDialog.open()
                        onBangumiLogoutRequested: bangumi.logout()
                    }

                    MyAnimePage {
                        id: myAnimePage
                        bangumi: bangumi
                        theme: theme
                        active: root.route === 5
                        onOpenSubject: function (id) { root.openSubject(id) }
                        onPlayRequested: function (item) {
                            subjectPage.playOnDeck(item)
                            root.enterPlayer()
                        }
                        onLoginRequested: loginDialog.open()
                    }

                    DownloadsPage {
                        id: downloadsPage
                        downloads: downloads
                        backend: backend
                        theme: theme
                        active: root.route === 6
                        onPlayRequested: function (id) {
                            backend.playDownload(id)
                            root.enterPlayer()
                        }
                        onPlayerRequested: root.enterPlayer()
                    }
                }
            }
        }
    }

    PlayerPage {
        id: playerPage
        anchors.fill: parent
        visible: root.playerMode
        active: root.playerMode
        backend: backend
        theme: theme
        episodePage: subjectPage
        playContext: subjectPage.playContext
        bangumi: bangumi
        source: source
        episodeSearchBusy: subjectPage.episodeSearchBusy
        episodeSearchFailed: subjectPage.episodeSearchFailed
        episodeSearchMessage: subjectPage.episodeSearchMessage
        isFullscreen: root.visibility === Window.FullScreen
        onBack: root.goBack()
        onToggleFullscreen: root.toggleFullscreen()
        onRetrySearchRequested: subjectPage.retryEpisodePlay()
        onChooseSourceRequested: subjectPage.openEpisodeSourceDialog()
        onSourceSearchRequested: subjectPage.loadEpisodeSources()
        onBackgroundDownloadRequested: {
            backend.backgroundDownload()
            root.navigate(6)
        }
        onNextPlayRequested: function (item) { subjectPage.playNextEpisode(item) }
        onEpisodePlayRequested: function (item) { subjectPage.playNextEpisode(item) }
    }

    LoginDialog {
        id: loginDialog
        bangumi: bangumi
        theme: theme
    }

    PikPakLoginDialog {
        id: pikpakLoginDialog
        pikpak: pikpak
        theme: theme
    }

    Connections {
        target: pikpak
        function onChanged() {
            if ((pikpak.captchaUrl.length > 0 || pikpak.status === "需要人机验证")
                    && !pikpakLoginDialog.visible && root.route !== 4)
                pikpakLoginDialog.open()
        }
    }

    Connections {
        target: backend
        function onWatchedThresholdReached(subjectId, episodeId, episodeType) {
            subjectPage.markPlaybackWatched(subjectId, episodeId, episodeType)
        }
        function onPlaybackEnded(subjectId, episodeId, episode, episodeType) {
            if (!root.playerMode)
                return
            subjectPage.handlePlaybackEnded(subjectId, episode, episodeType)
        }
    }

    Timer {
        interval: 80
        repeat: true
        running: true
        onTriggered: {
            bangumi.tick()
            source.tick()
            pikpak.tick()
            downloads.tick()
        }
    }

    onClosing: function (close) {
        backend.shutdown()
        downloads.shutdown()
        bangumi.shutdown()
        source.shutdown()
        pikpak.shutdown()
    }

    Component.onCompleted: {
        bangumi.hydrateLocal()
        backend.openInitial()
        root.syncWindowDecoration()
        if (Qt.application.arguments.length > 1)
            root.route = 3
    }

}

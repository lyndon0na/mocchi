import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.mocchi 1.0

ApplicationWindow {
    id: root

    width: 1180
    height: 760
    minimumWidth: 900
    minimumHeight: 620
    visible: true
    title: "Mocchi"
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

    Danmaku {
        id: danmaku
    }

    // Loader 的内联 Component 中，未限定的同名标识符会优先解析为页面自身属性，
    // 因此统一通过 root 上的别名把共享对象传进去，避免自绑定成 undefined。
    readonly property var appTheme: theme
    readonly property var appBackend: backend
    readonly property var appBangumi: bangumi
    readonly property var appSource: source
    readonly property var appPikpak: pikpak
    readonly property var appDownloads: downloads
    readonly property var appDanmaku: danmaku

    // 0 继续 / 1 探索 / 2 详情 / 3 播放器 / 4 设置 / 5 追番 / 6 下载 / 7 新番
    property int route: 0
    property int previousRoute: 0
    property int detailReturnRoute: 0
    readonly property bool playerMode: route === 3
    // StackLayout 不含播放器页：设置、追番、下载、新番依次排在详情页之后。
    readonly property int sectionIndex: {
        switch (route) {
        case 4: return 3
        case 5: return 4
        case 6: return 5
        case 7: return 6
        default: return Math.min(route, 2)
        }
    }
    property int pageSlide: 0
    property int pageLift: theme.motionPageLift
    property real pageFadeFrom: 0
    /// 只额外保留上一个页面，兼顾返回动画/搜索状态与整页卸载后的内存占用。
    property int retainedRoute: -1
    /// 已退出但延迟到转场结束后再卸载的页面，避免点击时同步销毁整棵页面树。
    property var retiringRoutes: []
    property int lastTrackedRoute: 0
    readonly property int memoryCleanupDelay: 1500
    readonly property int memoryTrimDelay: 3500
    property string pendingSearchQuery: ""
    property bool myAnimeWatchingPending: false
    property bool loginDialogLoaded: false
    property bool loginDialogOpenPending: false
    property bool pikpakLoginDialogLoaded: false
    property bool pikpakLoginDialogOpenPending: false

    function isSidebarLoaderRoute(route) {
        return route === 1 || route === 4 || route === 5
            || route === 6 || route === 7
    }

    function pageLoaderActive(route) {
        return root.route === route || root.retainedRoute === route
            || root.retiringRoutes.indexOf(route) >= 0
    }

    function scheduleMemoryCleanup() {
        imageCachePurgeTimer.restart()
        memoryTrimTimer.restart()
    }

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

    function showWatchingLibrary() {
        if (myAnimePageLoader.item) {
            myAnimePageLoader.item.showWatching()
        } else {
            myAnimeWatchingPending = true
        }
        root.navigate(5)
    }

    function openLoginDialog() {
        if (loginDialogLoader.item) {
            loginDialogLoader.item.open()
        } else {
            loginDialogOpenPending = true
            loginDialogLoaded = true
        }
    }

    function openPikPakLoginDialog() {
        if (pikpakLoginDialogLoader.item) {
            if (!pikpakLoginDialogLoader.item.visible)
                pikpakLoginDialogLoader.item.open()
        } else {
            pikpakLoginDialogOpenPending = true
            pikpakLoginDialogLoaded = true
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

    function openSearch(keyword) {
        var text = String(keyword || "").trim()
        if (text.length === 0)
            return
        root.pendingSearchQuery = text
        if (root.route !== 1)
            root.navigate(1)
        if (searchPageLoader.item) {
            searchPageLoader.item.searchFor(text)
            root.pendingSearchQuery = ""
        }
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
        case 7: return 2
        case 1: return 3
        case 6: return 4
        case 4: return 5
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
            || (root.route === 0 && libraryPage.hasCoverColor
                && libraryPage.heroInView)
            || root.route === 3
    }

    function syncWindowDecoration(force) {
        // 全屏时 KWin 没有服务端装饰，此时提交调色板会在退出全屏后被
        // 旧装饰状态覆盖；等退出全屏后再同步当前路由的配色。
        if (root.visibility === Window.FullScreen)
            return
        if (root.route === 2 && subjectPage.subjectId > 0)
            WindowPalette.apply(root, subjectPage.titleBarPalette, !!force)
        else if (root.route === 0 && libraryPage.hasCoverColor
                && libraryPage.heroInView)
            WindowPalette.apply(root, libraryPage.titleBarPalette, !!force)
        else if (root.route === 3 && playerPageLoader.item)
            WindowPalette.apply(root, playerPageLoader.item.titleBarPalette, !!force)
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
        function onHeroInViewChanged() {
            if (root.route === 0)
                root.syncWindowDecoration()
        }
    }

    Connections {
        target: playerPageLoader.item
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
        var hiddenOrMinimized = root.visibility === Window.Minimized
            || root.visibility === Window.Hidden
        if (hiddenOrMinimized)
            backgroundCleanupTimer.restart()
        else if (root.active)
            backgroundCleanupTimer.stop()
    }

    onActiveChanged: {
        if (!root.active)
            backgroundCleanupTimer.restart()
        else
            backgroundCleanupTimer.stop()
    }

    onRouteChanged: {
        var previous = root.lastTrackedRoute
        root.lastTrackedRoute = root.route
        var oldRetained = root.retainedRoute
        if (previous !== root.route) {
            // 先把旧页面放入 retiringRoutes，避免更新 retainedRoute 的瞬间
            // 让 Loader 失活后又被重新激活，导致整页被同步卸载再实例化。
            var nextRetiring = []
            for (var r = 0; r < root.retiringRoutes.length; ++r) {
                var oldRoute = root.retiringRoutes[r]
                if (root.isSidebarLoaderRoute(oldRoute)
                        && nextRetiring.indexOf(oldRoute) < 0)
                    nextRetiring.push(oldRoute)
            }
            if (root.isSidebarLoaderRoute(previous)
                    && nextRetiring.indexOf(previous) < 0)
                nextRetiring.push(previous)
            if (oldRetained >= 0 && nextRetiring.indexOf(oldRetained) < 0)
                nextRetiring.push(oldRetained)
            root.retiringRoutes = nextRetiring
            // 回到继续页时卸载其它页面和详情页内容，让图片缓存与场景图释放
            // 已访问页面占用的内存；真正卸载延后到 retiringRoutes 过期。
            if (root.route === 0 || root.route === 3) {
                root.retainedRoute = -1
            } else if (root.isSidebarLoaderRoute(previous)) {
                root.retainedRoute = previous
            } else {
                root.retainedRoute = -1
            }
            if (nextRetiring.length > 0)
                retireTimer.restart()
        }
        root.scheduleMemoryCleanup()
        var wasFullscreen = root.visibility === Window.FullScreen
        if (route !== 3) {
            if (playerPageLoader.item)
                playerPageLoader.item.cancelNext()
            subjectPage.cancelAutoPlay()
            if (wasFullscreen)
                root.visibility = Window.Windowed
            if (backend.hasVideo || backend.preparing)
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

    Timer {
        id: imageCachePurgeTimer
        interval: root.memoryCleanupDelay
        repeat: false
        onTriggered: backend.purgeImageCache()
    }

    // QML GC 与 malloc_trim 明显比图片清理更重，等页面真正空闲更久再执行。
    Timer {
        id: memoryTrimTimer
        interval: root.memoryTrimDelay
        repeat: false
        onTriggered: backend.trimMemory()
    }

    // 窗口失焦 / 最小化时用户已经看不到界面，可以更快完成较重回收。
    Timer {
        id: backgroundCleanupTimer
        interval: 450
        repeat: false
        onTriggered: {
            var hiddenOrMinimized = root.visibility === Window.Minimized
                || root.visibility === Window.Hidden
            if (root.active && !hiddenOrMinimized)
                return
            imageCachePurgeTimer.stop()
            memoryTrimTimer.stop()
            backend.purgeImageCache()
            backend.trimMemory()
        }
    }

    // 转场动画结束后再卸载已经离开的页面，避免点击时同步销毁整页内容。
    Timer {
        id: retireTimer
        interval: Math.max(350, theme.motionPage + 100)
        repeat: false
        onTriggered: root.retiringRoutes = []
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

        // 继续页顶部氛围：跟随内容向上滚动，并随主推卡可见比例整块淡出。
        Canvas {
            id: continueAmbience
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.topMargin: -libraryPage.scrollOffset
            height: Math.min(parent.height, libraryPage.ambienceHeight)
            visible: root.route === 0 && libraryPage.hasCoverColor
                && libraryPage.heroInView
            opacity: libraryPage.heroVisibility
            clip: true

            readonly property color topColor: libraryPage.pageBgTop
            readonly property color primaryColor: libraryPage.heroGlowPrimary
            readonly property color secondaryColor: libraryPage.heroGlowSecondary
            readonly property real fadeStart: libraryPage.ambienceFadeStart
            readonly property real primaryX: sidebar.railWidth
                + libraryPage.ambientPrimaryX
            readonly property real primaryY: libraryPage.ambientPrimaryY
            readonly property real primaryRadius: libraryPage.ambientPrimaryRadius
            readonly property real secondaryX: sidebar.railWidth
                + libraryPage.ambientSecondaryX
            readonly property real secondaryY: libraryPage.ambientSecondaryY
            readonly property real secondaryRadius: libraryPage.ambientSecondaryRadius
            readonly property bool darkMode: theme.darkMode

            onTopColorChanged: requestPaint()
            onPrimaryColorChanged: requestPaint()
            onSecondaryColorChanged: requestPaint()
            onFadeStartChanged: requestPaint()
            onPrimaryXChanged: requestPaint()
            onPrimaryYChanged: requestPaint()
            onPrimaryRadiusChanged: requestPaint()
            onSecondaryXChanged: requestPaint()
            onSecondaryYChanged: requestPaint()
            onSecondaryRadiusChanged: requestPaint()
            onDarkModeChanged: requestPaint()
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onVisibleChanged: if (visible) requestPaint()

            onPaint: {
                var ctx = getContext("2d")
                ctx.clearRect(0, 0, width, height)
                if (!visible || width <= 0 || height <= 0)
                    return

                ctx.save()

                var fadeAt = Math.max(0, Math.min(fadeStart, height))
                var fadeRatio = fadeAt / height
                var baseWash = ctx.createLinearGradient(0, 0, 0, height)
                baseWash.addColorStop(0.0, topColor)
                if (fadeRatio > 0.001)
                    baseWash.addColorStop(fadeRatio, topColor)
                baseWash.addColorStop(1.0, Qt.rgba(topColor.r, topColor.g,
                                                   topColor.b, 0))
                ctx.fillStyle = baseWash
                ctx.fillRect(0, 0, width, height)

                var primary = ctx.createRadialGradient(
                    primaryX, primaryY, 0, primaryX, primaryY, primaryRadius)
                primary.addColorStop(0.0, Qt.rgba(primaryColor.r, primaryColor.g,
                                                  primaryColor.b,
                                                  darkMode ? 0.26 : 0.14))
                primary.addColorStop(0.52, Qt.rgba(primaryColor.r, primaryColor.g,
                                                   primaryColor.b,
                                                   darkMode ? 0.10 : 0.06))
                primary.addColorStop(1.0, Qt.rgba(primaryColor.r, primaryColor.g,
                                                  primaryColor.b, 0))
                ctx.fillStyle = primary
                ctx.fillRect(0, 0, width, height)

                var secondary = ctx.createRadialGradient(
                    secondaryX, secondaryY, 0, secondaryX, secondaryY,
                    secondaryRadius)
                secondary.addColorStop(0.0, Qt.rgba(secondaryColor.r,
                                                    secondaryColor.g,
                                                    secondaryColor.b,
                                                    darkMode ? 0.18 : 0.09))
                secondary.addColorStop(0.55, Qt.rgba(secondaryColor.r,
                                                     secondaryColor.g,
                                                     secondaryColor.b,
                                                     darkMode ? 0.07 : 0.035))
                secondary.addColorStop(1.0, Qt.rgba(secondaryColor.r,
                                                    secondaryColor.g,
                                                    secondaryColor.b, 0))
                ctx.fillStyle = secondary
                ctx.fillRect(0, 0, width, height)

                ctx.globalCompositeOperation = "destination-in"
                var bottomFade = ctx.createLinearGradient(0, 0, 0, height)
                bottomFade.addColorStop(0.0, "rgba(0, 0, 0, 1)")
                if (fadeRatio > 0.001)
                    bottomFade.addColorStop(fadeRatio, "rgba(0, 0, 0, 1)")
                bottomFade.addColorStop(1.0, "rgba(0, 0, 0, 0)")
                ctx.fillStyle = bottomFade
                ctx.fillRect(0, 0, width, height)

                var horizontalFade = ctx.createLinearGradient(0, 0, width, 0)
                horizontalFade.addColorStop(0.0, "rgba(0, 0, 0, 1)")
                horizontalFade.addColorStop(0.38, "rgba(0, 0, 0, 1)")
                horizontalFade.addColorStop(0.66, "rgba(0, 0, 0, 0)")
                ctx.fillStyle = horizontalFade
                ctx.fillRect(0, 0, width, height)
                ctx.restore()
            }
        }

        // 顶部固定过渡层：起点与标题栏共用同一颜色，再向下融入滚动氛围。
        Rectangle {
            id: continueTopBlend
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            height: Math.min(parent.height, theme.gapXl * 2 + theme.gapLg)
            visible: root.route === 0 && libraryPage.hasCoverColor
                && libraryPage.heroInView
            color: "transparent"
            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: libraryPage.titleBarBackground
                }
                GradientStop {
                    position: 1.0
                    color: Qt.rgba(libraryPage.titleBarBackground.r,
                                   libraryPage.titleBarBackground.g,
                                   libraryPage.titleBarBackground.b, 0)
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
                        onBrowseLibraryRequested: root.showWatchingLibrary()
                        onExploreRequested: root.navigate(1)
                        onLoginRequested: root.openLoginDialog()
                    }

                    Loader {
                        id: searchPageLoader
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: root.pageLoaderActive(1)
                        sourceComponent: searchPageComponent
                        onLoaded: {
                            item.width = Qt.binding(function () {
                                return searchPageLoader.width
                            })
                            item.height = Qt.binding(function () {
                                return searchPageLoader.height
                            })
                            if (root.pendingSearchQuery.length > 0) {
                                item.searchFor(root.pendingSearchQuery)
                                root.pendingSearchQuery = ""
                            }
                        }
                    }

                    SubjectPage {
                        id: subjectPage
                        bangumi: bangumi
                        theme: theme
                        source: source
                        backend: backend
                        active: root.route === 2
                        playerMode: root.playerMode
                        onBack: root.backFromDetail()
                        onPlayRequested: root.enterPlayer()
                        onNextEpisodeReady: function (item) {
                            if (playerPageLoader.item)
                                playerPageLoader.item.scheduleNext(item)
                        }
                        onOpenSubject: function (id) { root.openSubject(id) }
                    }

                    Loader {
                        id: settingsPageLoader
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: root.pageLoaderActive(4)
                        sourceComponent: settingsPageComponent
                        onLoaded: {
                            item.width = Qt.binding(function () {
                                return settingsPageLoader.width
                            })
                            item.height = Qt.binding(function () {
                                return settingsPageLoader.height
                            })
                        }
                    }

                    Loader {
                        id: myAnimePageLoader
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: root.pageLoaderActive(5)
                        sourceComponent: myAnimePageComponent
                        onLoaded: {
                            item.width = Qt.binding(function () {
                                return myAnimePageLoader.width
                            })
                            item.height = Qt.binding(function () {
                                return myAnimePageLoader.height
                            })
                            if (root.myAnimeWatchingPending) {
                                root.myAnimeWatchingPending = false
                                item.showWatching()
                            }
                        }
                    }

                    Loader {
                        id: downloadsPageLoader
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: root.pageLoaderActive(6)
                        sourceComponent: downloadsPageComponent
                        onLoaded: {
                            item.width = Qt.binding(function () {
                                return downloadsPageLoader.width
                            })
                            item.height = Qt.binding(function () {
                                return downloadsPageLoader.height
                            })
                        }
                    }

                    Loader {
                        id: calendarPageLoader
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: root.pageLoaderActive(7)
                        sourceComponent: calendarPageComponent
                        onLoaded: {
                            item.width = Qt.binding(function () {
                                return calendarPageLoader.width
                            })
                            item.height = Qt.binding(function () {
                                return calendarPageLoader.height
                            })
                        }
                    }
                }
            }
        }
    }

    Loader {
        id: playerPageLoader
        anchors.fill: parent
        visible: root.playerMode
        // 离开播放器后等视频/取链状态清空再卸载，避免在 mpv 还持有 surface 时拆页。
        active: root.playerMode || backend.hasVideo || backend.preparing
            || backend.resolving || backend.streamResolving
        sourceComponent: playerPageComponent
        onLoaded: {
            item.width = Qt.binding(function () {
                return playerPageLoader.width
            })
            item.height = Qt.binding(function () {
                return playerPageLoader.height
            })
            if (root.route === 3)
                root.syncWindowDecoration(true)
        }
        onActiveChanged: if (!active) root.scheduleMemoryCleanup()
    }

    Component {
        id: searchPageComponent

        SearchPage {
            bangumi: root.appBangumi
            backend: root.appBackend
            theme: root.appTheme
            active: root.route === 1
            windowActive: root.active
            onOpenSubject: function (id) { root.openSubject(id) }
        }
    }

    Component {
        id: settingsPageComponent

        SettingsPage {
            bangumi: root.appBangumi
            pikpak: root.appPikpak
            backend: root.appBackend
            source: root.appSource
            theme: root.appTheme
            active: root.route === 4
            onBangumiLoginRequested: root.openLoginDialog()
            onBangumiLogoutRequested: bangumi.logout()
        }
    }

    Component {
        id: myAnimePageComponent

        MyAnimePage {
            bangumi: root.appBangumi
            theme: root.appTheme
            active: root.route === 5
            onOpenSubject: function (id) { root.openSubject(id) }
            onPlayRequested: function (item) {
                subjectPage.playOnDeck(item)
                root.enterPlayer()
            }
            onLoginRequested: root.openLoginDialog()
        }
    }

    Component {
        id: downloadsPageComponent

        DownloadsPage {
            downloads: root.appDownloads
            backend: root.appBackend
            theme: root.appTheme
            active: root.route === 6
            onPlayRequested: function (id) {
                backend.playDownload(id)
                root.enterPlayer()
            }
            onPlayerRequested: root.enterPlayer()
        }
    }

    Component {
        id: calendarPageComponent

        CalendarPage {
            bangumi: root.appBangumi
            backend: root.appBackend
            theme: root.appTheme
            active: root.route === 7
            windowActive: root.active
            onOpenSubject: function (id) { root.openSubject(id) }
            onSearchRequested: function (title) { root.openSearch(title) }
        }
    }

    Component {
        id: playerPageComponent

        PlayerPage {
            active: root.playerMode
            backend: root.appBackend
            danmaku: root.appDanmaku
            theme: root.appTheme
            episodePage: subjectPage
            playContext: subjectPage.playContext
            bangumi: root.appBangumi
            source: root.appSource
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
    }

    Loader {
        id: loginDialogLoader
        anchors.fill: parent
        active: root.loginDialogLoaded
        sourceComponent: loginDialogComponent
        onLoaded: {
            if (root.loginDialogOpenPending) {
                root.loginDialogOpenPending = false
                item.open()
            }
        }
    }

    Loader {
        id: pikpakLoginDialogLoader
        anchors.fill: parent
        active: root.pikpakLoginDialogLoaded
        sourceComponent: pikPakLoginDialogComponent
        onLoaded: {
            if (root.pikpakLoginDialogOpenPending) {
                root.pikpakLoginDialogOpenPending = false
                item.open()
            }
        }
    }

    Component {
        id: loginDialogComponent

        LoginDialog {
            bangumi: root.appBangumi
            theme: root.appTheme
        }
    }

    Component {
        id: pikPakLoginDialogComponent

        PikPakLoginDialog {
            pikpak: root.appPikpak
            theme: root.appTheme
        }
    }

    Connections {
        target: pikpak
        function onChanged() {
            if ((pikpak.captchaUrl.length > 0 || pikpak.status === "需要人机验证")
                    && root.route !== 4)
                root.openPikPakLoginDialog()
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
        interval: root.active ? 100 : 500
        repeat: true
        running: true
        onTriggered: {
            bangumi.tick()
            source.tick()
            pikpak.tick()
            downloads.tick()
            danmaku.tick()
        }
    }

    onClosing: function (close) {
        backend.shutdown()
        downloads.shutdown()
        bangumi.shutdown()
        source.shutdown()
        pikpak.shutdown()
        danmaku.shutdown()
    }

    Component.onCompleted: {
        bangumi.hydrateLocal()
        backend.openInitial()
        root.syncWindowDecoration()
        if (Qt.application.arguments.length > 1)
            root.route = 3
    }

}

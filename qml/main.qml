import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

ApplicationWindow {
    id: root

    width: 1180
    height: 760
    minimumWidth: 900
    minimumHeight: 620
    visible: true
    readonly property string sectionTitle: root.route === 0
        ? "番剧库"
        : (root.route === 1 ? "搜索" : (root.route === 2 ? "番剧详情" : "播放器"))
    title: root.playerMode && backend.title.length > 0
        ? backend.title + " · ani-qt"
        : "ani-qt · " + root.sectionTitle
    // 视频是 Qt 窗口下面的原生 wl_subsurface；播放页必须透明。
    color: root.playerMode ? "transparent" : theme.surface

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
    }

    Player {
        id: backend
    }

    Bangumi {
        id: bangumi
    }

    // 0 番剧库 / 1 搜索 / 2 详情 / 3 播放器
    property int route: 0
    property int previousRoute: 0
    readonly property bool playerMode: route === 3

    function navigate(index) {
        route = index
    }

    function openSubject(id) {
        previousRoute = route
        subjectPage.subjectId = id
        route = 2
    }

    function goBack() {
        route = previousRoute
    }

    function toggleFullscreen() {
        if (root.visibility === Window.FullScreen)
            root.visibility = Window.Windowed
        else
            root.visibility = Window.FullScreen
    }

    onRouteChanged: {
        if (route !== 3 && backend.hasVideo) {
            backend.stop()
            root.visibility = Window.Windowed
        }
    }

    Item {
        anchors.fill: parent
        visible: !root.playerMode

        RowLayout {
            anchors.fill: parent
            spacing: 0

            Sidebar {
                Layout.preferredWidth: 208
                Layout.fillHeight: true
                bangumi: bangumi
                theme: theme
                currentRoute: root.route
                onNavigate: function (index) { root.navigate(index) }
                onLoginRequested: loginDialog.open()
                onLogoutRequested: bangumi.logout()
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: Math.min(root.route, 2)

                LibraryPage {
                    id: libraryPage
                    bangumi: bangumi
                    theme: theme
                    onOpenSubject: function (id) { root.openSubject(id) }
                    onLoginRequested: loginDialog.open()
                }

                SearchPage {
                    id: searchPage
                    bangumi: bangumi
                    theme: theme
                    onOpenSubject: function (id) { root.openSubject(id) }
                }

                SubjectPage {
                    id: subjectPage
                    bangumi: bangumi
                    theme: theme
                    onBack: root.goBack()
                }
            }
        }
    }

    PlayerPage {
        anchors.fill: parent
        visible: root.playerMode
        active: root.playerMode
        backend: backend
        theme: theme
        isFullscreen: root.visibility === Window.FullScreen
        onBack: root.navigate(0)
        onToggleFullscreen: root.toggleFullscreen()
    }

    LoginDialog {
        id: loginDialog
        bangumi: bangumi
        theme: theme
    }

    Timer {
        interval: 80
        repeat: true
        running: true
        onTriggered: bangumi.tick()
    }

    onClosing: function (close) {
        backend.shutdown()
        bangumi.shutdown()
    }

    Component.onCompleted: {
        bangumi.restoreSession()
        backend.openInitial()
        if (Qt.application.arguments.length > 1)
            root.route = 3
    }
}

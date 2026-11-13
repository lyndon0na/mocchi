import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import io.ani 1.0

ApplicationWindow {
    id: root

    width: 1100
    height: 700
    visible: true
    title: backend.title.length > 0 ? backend.title + " · ani-qt" : "ani-qt"
    // 视频是 Qt 窗口下面的原生 wl_subsurface；父窗口必须透明才能看到画面。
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
    }

    Player {
        id: backend
    }

    FileDialog {
        id: videoDialog
        title: "选择视频"
        nameFilters: [
            "视频文件 (*.mkv *.mp4 *.webm *.avi *.mov *.ts *.m2ts)",
            "所有文件 (*)"
        ]
        onAccepted: {
            root.currentVideo = String(selectedFile)
            backend.openFile(root.currentVideo, "")
        }
    }

    FileDialog {
        id: subtitleDialog
        title: "选择外挂字幕"
        nameFilters: ["字幕文件 (*.ass *.srt *.ssa *.vtt)", "所有文件 (*)"]
        onAccepted: {
            if (root.currentVideo.length > 0)
                backend.openFile(root.currentVideo, String(selectedFile))
        }
    }

    property string currentVideo: ""

    // —— chrome 自动隐藏 ——
    property bool chromeVisible: true
    // 暂停、拖动进度、指针停在控制条上时不隐藏。
    readonly property bool chromePinned: !backend.hasVideo
        || backend.paused
        || backend.ended
        || seekSlider.pressed
        || topBar.hovered
        || controls.hovered

    function showChrome() {
        chromeVisible = true
        hideTimer.restart()
    }

    function toggleFullscreen() {
        if (root.visibility === Window.FullScreen)
            root.visibility = Window.Windowed
        else
            root.visibility = Window.FullScreen
    }

    function clockText(seconds) {
        if (!isFinite(seconds) || seconds < 0)
            seconds = 0
        var total = Math.floor(seconds)
        var h = Math.floor(total / 3600)
        var m = Math.floor((total % 3600) / 60)
        var s = total % 60
        var mm = (m < 10 ? "0" : "") + m
        var ss = (s < 10 ? "0" : "") + s
        return h > 0 ? h + ":" + mm + ":" + ss : mm + ":" + ss
    }

    Shortcut {
        sequence: "Space"
        context: Qt.WindowShortcut
        onActivated: backend.ended ? backend.replay() : backend.togglePause()
    }
    Shortcut {
        sequence: "Left"
        context: Qt.WindowShortcut
        onActivated: backend.seek(Math.max(0, backend.position - 10))
    }
    Shortcut {
        sequence: "Right"
        context: Qt.WindowShortcut
        onActivated: backend.seek(backend.position + 10)
    }
    Shortcut {
        sequence: "M"
        context: Qt.WindowShortcut
        onActivated: backend.toggleMute()
    }
    Shortcut {
        sequence: "F"
        context: Qt.WindowShortcut
        onActivated: root.toggleFullscreen()
    }
    Shortcut {
        sequence: "Escape"
        context: Qt.WindowShortcut
        onActivated: {
            if (root.visibility === Window.FullScreen)
                root.visibility = Window.Windowed
        }
    }

    Item {
        id: videoArea
        // 视频铺满整个窗口，chrome 叠在视频上；这样原生 surface 的宽高比
        // 和窗口一致，mpv 自己出黑边，不会在 QML 里留下透明缝。
        anchors.fill: parent

        MpvVideo {
            id: video
            anchors.fill: parent
            active: backend.hasVideo
        }

        // 第一帧出来前先盖黑幕，避免透明窗口露出桌面。
        Rectangle {
            anchors.fill: parent
            color: "black"
            visible: !video.hasFrame
        }

        Text {
            anchors.centerIn: parent
            visible: !backend.hasVideo
            text: "打开一个本地视频\n\n空格 播放 / 暂停　　← → 快退 / 快进 10 秒\nF 全屏　　M 静音"
            color: theme.textMuted
            font.pixelSize: theme.fontSection
            horizontalAlignment: Text.AlignHCenter
            lineHeight: 1.6
        }

        BusyIndicator {
            anchors.centerIn: parent
            running: backend.buffering && backend.hasVideo
            visible: running
        }

        MouseArea {
            id: hoverArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: root.chromeVisible ? Qt.ArrowCursor : Qt.BlankCursor
            onClicked: backend.ended ? backend.replay() : backend.togglePause()
            onPositionChanged: root.showChrome()
            onEntered: root.showChrome()
            onExited: hideTimer.restart()
        }
    }

    Timer {
        id: hideTimer
        interval: 2600
        onTriggered: {
            if (!root.chromePinned)
                root.chromeVisible = false
        }
    }

    onChromePinnedChanged: {
        if (chromePinned) {
            chromeVisible = true
            hideTimer.stop()
        } else {
            hideTimer.restart()
        }
    }

    Rectangle {
        id: topBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: 52
        color: theme.scrim
        opacity: root.chromeVisible ? 1 : 0
        visible: opacity > 0
        Behavior on opacity {
            NumberAnimation { duration: theme.motionNormal; easing.type: Easing.OutCubic }
        }

        property bool hovered: topBarHover.hovered

        HoverHandler {
            id: topBarHover
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: theme.gapLg
            anchors.rightMargin: theme.gapMd
            spacing: theme.gapSm

            Label {
                text: backend.title.length > 0 ? backend.title : "ani-qt"
                elide: Text.ElideRight
                font.pixelSize: theme.fontSection
                font.bold: true
                Layout.fillWidth: true
            }

            Label {
                text: backend.status
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
                visible: backend.error.length === 0
            }

            Label {
                text: backend.error
                color: theme.danger
                font.pixelSize: theme.fontMeta
                visible: backend.error.length > 0
                elide: Text.ElideRight
                Layout.maximumWidth: 420
            }

            Button {
                text: "打开视频"
                onClicked: videoDialog.open()
            }

            Button {
                text: "外挂字幕"
                enabled: backend.hasVideo
                onClicked: subtitleDialog.open()
            }
        }
    }

    Rectangle {
        id: controls
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 108
        color: theme.scrim
        opacity: root.chromeVisible ? 1 : 0
        visible: opacity > 0
        Behavior on opacity {
            NumberAnimation { duration: theme.motionNormal; easing.type: Easing.OutCubic }
        }

        property bool hovered: controlsHover.hovered

        HoverHandler {
            id: controlsHover
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.leftMargin: theme.gapLg
            anchors.rightMargin: theme.gapLg
            anchors.topMargin: theme.gapXs
            anchors.bottomMargin: theme.gapSm
            spacing: theme.gapXs

            Slider {
                id: seekSlider
                Layout.fillWidth: true
                from: 0
                to: Math.max(backend.duration, 1)
                enabled: backend.duration > 0
                onMoved: backend.seek(value)
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme.gapSm

                Button {
                    text: backend.ended ? "重播" : (backend.paused ? "继续" : "暂停")
                    enabled: backend.hasVideo
                    onClicked: backend.ended ? backend.replay() : backend.togglePause()
                }

                Label {
                    text: root.clockText(backend.position) + " / " + root.clockText(backend.duration)
                    font.family: "monospace"
                    font.pixelSize: theme.fontBody
                    color: theme.textSecondary
                }

                Item { Layout.fillWidth: true }

                Button {
                    text: backend.muted ? "取消静音" : "静音"
                    enabled: backend.hasVideo
                    onClicked: backend.toggleMute()
                }

                Slider {
                    Layout.preferredWidth: 150
                    from: 0
                    to: 100
                    value: backend.volume
                    enabled: backend.hasVideo
                    onMoved: backend.setVolume(value)
                }

                Button {
                    text: backend.speed.toFixed(2) + "x"
                    enabled: backend.hasVideo
                    onClicked: {
                        var speeds = [1.0, 1.25, 1.5, 2.0, 0.75]
                        var index = 0
                        for (var i = 0; i < speeds.length; i++) {
                            if (Math.abs(speeds[i] - backend.speed) < 0.01)
                                index = i
                        }
                        backend.setSpeed(speeds[(index + 1) % speeds.length])
                    }
                }

                Button {
                    text: root.visibility === Window.FullScreen ? "退出全屏" : "全屏"
                    onClicked: root.toggleFullscreen()
                }

                Button {
                    text: "停止"
                    enabled: backend.hasVideo
                    onClicked: backend.stop()
                }
            }
        }
    }

    // tick() 每 100ms 拉一次 mpv 状态；拖动进度条时不要用 mpv 的位置
    // 覆盖用户正在拖的值，所以进度条不做声明式绑定。
    Connections {
        target: backend
        function onChanged() {
            if (backend.hasVideo && !seekSlider.pressed)
                seekSlider.value = backend.position
        }
    }

    Timer {
        interval: 100
        repeat: true
        running: true
        onTriggered: backend.tick()
    }

    onClosing: function (close) {
        backend.shutdown()
    }

    Component.onCompleted: backend.openInitial()
}

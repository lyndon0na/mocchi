import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import io.ani 1.0

Item {
    id: page

    property var backend
    property var theme
    property bool active: false
    property bool isFullscreen: false
    signal back()
    signal toggleFullscreen()

    property string currentVideo: ""
    property bool chromeVisible: true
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

    FileDialog {
        id: videoDialog
        title: "选择视频"
        nameFilters: [
            "视频文件 (*.mkv *.mp4 *.webm *.avi *.mov *.ts *.m2ts)",
            "所有文件 (*)"
        ]
        onAccepted: {
            page.currentVideo = String(selectedFile)
            page.backend.openFile(page.currentVideo, "")
        }
    }

    FileDialog {
        id: subtitleDialog
        title: "选择外挂字幕"
        nameFilters: ["字幕文件 (*.ass *.srt *.ssa *.vtt)", "所有文件 (*)"]
        onAccepted: {
            if (page.currentVideo.length > 0)
                page.backend.openFile(page.currentVideo, String(selectedFile))
        }
    }

    BtDialog {
        id: btDialog
        backend: page.backend
        theme: page.theme
    }

    BtEpisodeDialog {
        id: btEpisodeDialog
        backend: page.backend
        theme: page.theme
    }

    Shortcut {
        sequence: "Space"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
    }
    Shortcut {
        sequence: "Left"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: page.backend.seek(Math.max(0, page.backend.position - 10))
    }
    Shortcut {
        sequence: "Right"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: page.backend.seek(page.backend.position + 10)
    }
    Shortcut {
        sequence: "M"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: page.backend.toggleMute()
    }
    Shortcut {
        sequence: "F"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: page.toggleFullscreen()
    }
    Shortcut {
        sequence: "Escape"
        enabled: page.active
        context: Qt.WindowShortcut
        onActivated: {
            if (page.isFullscreen)
                page.toggleFullscreen()
        }
    }

    Item {
        id: videoArea
        anchors.fill: parent

        MpvVideo {
            id: video
            anchors.fill: parent
            active: page.backend.hasVideo
        }

        Rectangle {
            anchors.fill: parent
            color: page.theme.videoBackdrop
            visible: !video.hasFrame
        }

        Text {
            anchors.centerIn: parent
            visible: !page.backend.hasVideo && !page.backend.btActive && !page.backend.resolving
            text: "打开一个本地视频\n\n空格 播放 / 暂停　　← → 快退 / 快进 10 秒\nF 全屏　　M 静音"
            color: page.theme.videoTextMuted
            font.pixelSize: page.theme.fontSection
            horizontalAlignment: Text.AlignHCenter
            lineHeight: 1.6
        }

        Column {
            anchors.centerIn: parent
            spacing: page.theme.gapMd
            visible: (page.backend.btActive || page.backend.resolving) && !page.backend.hasVideo

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                running: parent.visible
            }

            ProgressBar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 260
                from: 0
                to: 1
                value: page.backend.btProgress
                visible: page.backend.btActive
            }

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                text: page.backend.resolving
                    ? page.backend.resolveStatus
                    : page.backend.btStatus
                color: page.theme.videoTextSecondary
                font.pixelSize: page.theme.fontBody
            }
        }

        BusyIndicator {
            anchors.centerIn: parent
            running: page.backend.buffering && page.backend.hasVideo
            visible: running
        }

        MouseArea {
            id: hoverArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: page.chromeVisible ? Qt.ArrowCursor : Qt.BlankCursor
            onClicked: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
            onPositionChanged: page.showChrome()
            onEntered: page.showChrome()
            onExited: hideTimer.restart()
        }
    }

    Timer {
        id: hideTimer
        interval: 2600
        onTriggered: {
            if (page.active && !page.chromePinned)
                page.chromeVisible = false
        }
    }

    onActiveChanged: {
        if (active) {
            page.showChrome()
        } else {
            page.chromeVisible = true
            hideTimer.stop()
        }
    }

    onChromePinnedChanged: {
        if (!page.active)
            return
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
        color: page.theme.scrim
        opacity: page.chromeVisible ? 1 : 0
        visible: opacity > 0
        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        property bool hovered: topBarHover.hovered

        HoverHandler {
            id: topBarHover
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: page.theme.gapMd
            anchors.rightMargin: page.theme.gapMd
            spacing: page.theme.gapSm

            KFlatButton {
                text: "← 返回"
                theme: page.theme
                onClicked: page.back()
            }

            Label {
                text: page.backend.title.length > 0 ? page.backend.title : "播放器"
                color: page.theme.textPrimary
                elide: Text.ElideRight
                font.pixelSize: page.theme.fontSection
                font.bold: true
                Layout.fillWidth: true
            }

            Label {
                text: page.backend.ended
                    ? page.backend.status
                    : (page.backend.resolving
                        ? page.backend.resolveStatus
                        : (page.backend.btActive ? page.backend.btStatus : page.backend.status))
                color: page.theme.textMuted
                font.pixelSize: page.theme.fontMeta
                visible: page.backend.error.length === 0
                elide: Text.ElideRight
                Layout.maximumWidth: 360
            }

            Label {
                text: page.backend.error
                color: page.theme.danger
                font.pixelSize: page.theme.fontMeta
                visible: page.backend.error.length > 0
                elide: Text.ElideRight
                Layout.maximumWidth: 360
            }

            Button {
                text: "打开视频"
                onClicked: videoDialog.open()
            }

            Button {
                text: "BT 磁力"
                onClicked: btDialog.open()
            }

            Button {
                text: "外挂字幕"
                enabled: page.backend.hasVideo
                onClicked: subtitleDialog.open()
            }

            Button {
                text: page.isFullscreen ? "退出全屏" : "全屏"
                onClicked: page.toggleFullscreen()
            }
        }
    }

    Rectangle {
        id: controls
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 108
        color: page.theme.scrim
        opacity: page.chromeVisible ? 1 : 0
        visible: opacity > 0
        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        property bool hovered: controlsHover.hovered

        HoverHandler {
            id: controlsHover
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.leftMargin: page.theme.gapLg
            anchors.rightMargin: page.theme.gapLg
            anchors.topMargin: page.theme.gapXs
            anchors.bottomMargin: page.theme.gapSm
            spacing: page.theme.gapXs

            Slider {
                id: seekSlider
                Layout.fillWidth: true
                from: 0
                to: Math.max(page.backend.duration, 1)
                enabled: page.backend.duration > 0
                onMoved: page.backend.seek(value)
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Button {
                    text: page.backend.ended ? "重播" : (page.backend.paused ? "继续" : "暂停")
                    enabled: page.backend.hasVideo
                    onClicked: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
                }

                Label {
                    text: page.clockText(page.backend.position) + " / " + page.clockText(page.backend.duration)
                    font.family: "monospace"
                    font.pixelSize: page.theme.fontBody
                    color: page.theme.textSecondary
                }

                Item { Layout.fillWidth: true }

                Button {
                    text: page.backend.muted ? "取消静音" : "静音"
                    enabled: page.backend.hasVideo
                    onClicked: page.backend.toggleMute()
                }

                Slider {
                    Layout.preferredWidth: 150
                    from: 0
                    to: 100
                    value: page.backend.volume
                    enabled: page.backend.hasVideo
                    onMoved: page.backend.setVolume(value)
                }

                Button {
                    text: page.backend.speed.toFixed(2) + "x"
                    enabled: page.backend.hasVideo
                    onClicked: {
                        var speeds = [1.0, 1.25, 1.5, 2.0, 0.75]
                        var index = 0
                        for (var i = 0; i < speeds.length; i++) {
                            if (Math.abs(speeds[i] - page.backend.speed) < 0.01)
                                index = i
                        }
                        page.backend.setSpeed(speeds[(index + 1) % speeds.length])
                    }
                }

                Button {
                    text: "停止"
                    enabled: page.backend.hasVideo || page.backend.btActive
                        || page.backend.resolving
                    onClicked: page.backend.stop()
                }
            }
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            if (page.backend.hasVideo && !seekSlider.pressed)
                seekSlider.value = page.backend.position
        }
    }

    Timer {
        interval: 100
        repeat: true
        running: page.active
        onTriggered: page.backend.tick()
    }
}

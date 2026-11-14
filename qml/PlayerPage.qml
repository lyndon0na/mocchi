import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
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
    signal retrySearchRequested()
    signal chooseSourceRequested()
    signal nextPlayRequested(var item)

    property string currentVideo: ""
    property bool chromeVisible: true
    property string lastSourcesJson: ""
    property var sources: []
    property var pendingNext: null
    property int pendingNextSeconds: 5
    property bool episodeSearchBusy: false
    property bool episodeSearchFailed: false
    property string episodeSearchMessage: ""

    function refreshSources() {
        var text = backend.sourcesJson || "[]"
        if (text === lastSourcesJson)
            return
        lastSourcesJson = text
        try {
            var value = JSON.parse(text)
            sources = Array.isArray(value) ? value : []
        } catch (error) {
            sources = []
        }
    }

    function scheduleNext(next) {
        if (!next || !next.item)
            return
        pendingNext = next
        pendingNextSeconds = 5
        nextTimer.restart()
    }

    function cancelNext() {
        nextTimer.stop()
        pendingNext = null
        pendingNextSeconds = 5
    }

    function playNextNow() {
        var next = pendingNext
        cancelNext()
        if (next && next.item)
            nextPlayRequested(next.item)
    }

    Connections {
        target: page.backend
        function onChanged() {
            page.refreshSources()
            if (!page.backend.ended)
                page.cancelNext()
        }
    }

    Component.onCompleted: refreshSources()

    readonly property bool chromePinned: !backend.hasVideo
        || backend.paused
        || backend.ended
        || seekSlider.pressed
        || volumeControl.expanded
        || volumeSlider.pressed
        || topBar.hovered
        || bottomBar.hovered
        || sourceMenu.opened
        || moreMenu.opened
        || speedMenu.opened
        || anime4kMenu.opened

    readonly property string statusLine: {
        if (backend.error.length > 0)
            return backend.error
        if (backend.resolving)
            return backend.resolveStatus
        if (backend.btActive && !backend.hasVideo)
            return backend.btStatus
        if (backend.hasVideo && backend.fileName.length > 0
                && backend.fileName !== backend.title)
            return backend.fileName
        return backend.hasVideo ? backend.status : ""
    }

    function showChrome() {
        chromeVisible = true
        hideTimer.restart()
    }

    // 滚轮调音量：一格 5%，触控板的小增量也至少走一格，避免滚不动。
    function stepVolume(delta) {
        if (!backend.hasVideo || delta === 0)
            return
        var steps = Math.sign(delta) * Math.max(1, Math.round(Math.abs(delta) / 120))
        var next = Math.round(backend.volume + steps * 5)
        backend.setVolume(Math.max(0, Math.min(100, next)))
        showChrome()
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

    function speedLabel(value) {
        return Number(value).toFixed(2).replace(/\.?0+$/, "") + "×"
    }

    function anime4kLetter(mode) {
        if (mode === 1)
            return "A"
        if (mode === 2)
            return "B"
        if (mode === 3)
            return "C"
        return ""
    }

    component ChromeToolButton: ToolButton {
        id: control

        property int glyphSize: 21

        implicitWidth: 39
        implicitHeight: 39
        padding: 0
        icon.width: glyphSize
        icon.height: glyphSize
        icon.color: control.enabled ? page.theme.chromeText : page.theme.chromeTextMuted

        contentItem: IconLabel {
            spacing: 0
            display: control.display
            icon.name: control.icon.name
            icon.source: control.icon.source
            icon.width: control.icon.width
            icon.height: control.icon.height
            icon.color: control.icon.color
            text: control.text
            font: control.font
            color: control.enabled ? page.theme.chromeText : page.theme.chromeTextMuted
            mirrored: control.mirrored
            alignment: Qt.AlignCenter
        }

        background: Rectangle {
            radius: page.theme.radiusControl
            color: control.down
                ? page.theme.chromePressed
                : (control.hovered ? page.theme.chromeHover : "transparent")

            Behavior on color {
                ColorAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component ChromeSlider: Slider {
        id: control

        implicitHeight: 34
        leftPadding: 0
        rightPadding: 0

        background: Rectangle {
            x: control.leftPadding
            y: control.topPadding + (control.availableHeight - height) / 2
            width: control.availableWidth
            height: 4
            radius: height / 2
            color: page.theme.chromeTrack

            Rectangle {
                width: parent.width * control.visualPosition
                height: parent.height
                radius: parent.radius
                color: page.theme.chromeText
            }
        }

        handle: Rectangle {
            x: control.leftPadding + control.visualPosition * (control.availableWidth - width)
            y: control.topPadding + (control.availableHeight - height) / 2
            width: control.pressed || control.hovered ? 16 : 10
            height: width
            radius: width / 2
            color: page.theme.chromeText
            opacity: control.enabled ? 1 : 0.35

            Behavior on width {
                NumberAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component ChromeVolumeSlider: Slider {
        id: control

        orientation: Qt.Vertical
        implicitWidth: 29
        implicitHeight: 156
        leftPadding: 0
        rightPadding: 0
        topPadding: 0
        bottomPadding: 0

        background: Rectangle {
            x: (control.availableWidth - width) / 2
            y: control.topPadding
            width: 4
            height: control.availableHeight
            radius: width / 2
            color: page.theme.chromeTrack

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: parent.height * control.position
                radius: parent.radius
                color: page.theme.chromeText
            }
        }

        handle: Rectangle {
            x: (control.availableWidth - width) / 2
            y: control.topPadding + control.visualPosition
               * (control.availableHeight - height)
            width: control.pressed || control.hovered ? 18 : 13
            height: width
            radius: width / 2
            color: page.theme.chromeText
            opacity: control.enabled ? 1 : 0.35

            Behavior on width {
                NumberAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component ChromeButton: Button {
        id: control

        property color textColor: page.theme.chromeText

        contentItem: IconLabel {
            spacing: 6
            display: control.display
            icon.name: control.icon.name
            icon.source: control.icon.source
            icon.width: control.icon.width
            icon.height: control.icon.height
            icon.color: control.icon.color
            text: control.text
            font: control.font
            color: control.textColor
            mirrored: control.mirrored
        }
    }

    component ChromeSpinner: Item {
        id: spinner

        property bool running: true

        implicitWidth: 30
        implicitHeight: 30
        width: implicitWidth
        height: implicitHeight

        RotationAnimator on rotation {
            from: 0
            to: 360
            duration: 900
            loops: Animation.Infinite
            running: spinner.running && spinner.visible
        }

        Repeater {
            model: 8

            delegate: Rectangle {
                required property int index

                width: 3
                height: 7
                radius: width / 2
                color: page.theme.chromeText
                opacity: 0.18 + 0.82 * (index / 8)
                x: spinner.width / 2 - width / 2
                   + Math.cos(index * Math.PI / 4 - Math.PI / 2) * 10
                y: spinner.height / 2 - height / 2
                   + Math.sin(index * Math.PI / 4 - Math.PI / 2) * 10

                transform: Rotation {
                    angle: index * 45
                    origin.x: width / 2
                    origin.y: height / 2
                }
            }
        }
    }

    component PlayerActionButton: Button {
        id: control

        property bool primary: false

        implicitHeight: 32
        leftPadding: 14
        rightPadding: 14

        contentItem: IconLabel {
            spacing: 6
            display: control.display
            icon.name: control.icon.name
            icon.width: control.icon.width
            icon.height: control.icon.height
            icon.color: control.primary
                ? page.theme.accentForeground
                : page.theme.chromeText
            text: control.text
            font: control.font
            color: control.primary
                ? page.theme.accentForeground
                : page.theme.chromeText
            mirrored: control.mirrored
        }

        background: Rectangle {
            radius: page.theme.radiusControl
            color: control.primary
                ? (control.down
                    ? Qt.darker(page.theme.accent, 1.15)
                    : (control.hovered
                        ? Qt.lighter(page.theme.accent, 1.08)
                        : page.theme.accent))
                : (control.down
                    ? page.theme.chromePressed
                    : (control.hovered ? page.theme.chromeHover : page.theme.chrome))
            border.width: control.primary ? 0 : 1
            border.color: page.theme.chromeHairline

            Behavior on color {
                ColorAnimation { duration: page.theme.motionFast }
            }
        }
    }

    // 播放器菜单统一压在视频上，和控制条共用同一层深色玻璃，
    // 不跟随系统浅色窗口表面，否则浅色主题会弹出亮色面板。
    component PlayerMenu: Menu {
        topPadding: page.theme.gapXs
        bottomPadding: page.theme.gapXs
        leftPadding: page.theme.gapXs
        rightPadding: page.theme.gapXs

        background: Rectangle {
            implicitWidth: 184
            implicitHeight: 36
            color: page.theme.chrome
            radius: page.theme.radiusSurface
            border.width: 1
            border.color: page.theme.chromeHairline
        }
    }

    component PlayerMenuItem: MenuItem {
        id: control

        padding: page.theme.gapSm
        spacing: page.theme.gapSm

        contentItem: IconLabel {
            spacing: control.spacing
            display: control.display
            icon.name: control.icon.name
            icon.source: control.icon.source
            icon.width: 20
            icon.height: 20
            icon.color: control.enabled ? page.theme.chromeText : page.theme.chromeTextMuted
            text: control.text
            font: control.font
            color: control.enabled ? page.theme.chromeText : page.theme.chromeTextMuted
            mirrored: control.mirrored
            alignment: Qt.AlignLeft | Qt.AlignVCenter
            leftPadding: control.checkable ? control.indicator.width + control.spacing : 0
        }

        indicator: Text {
            x: control.mirrored ? control.width - width - control.rightPadding : control.leftPadding
            y: control.topPadding + (control.availableHeight - height) / 2
            visible: control.checkable && control.checked
            text: "✓"
            color: page.theme.chromeText
            font.pixelSize: 15
        }

        background: Rectangle {
            implicitWidth: 184
            implicitHeight: 30
            radius: page.theme.radiusControl
            color: control.down
                ? page.theme.chromePressed
                : (control.highlighted ? page.theme.chromeHover : "transparent")

            Behavior on color {
                ColorAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component PlayerMenuSeparator: MenuSeparator {
        id: control

        topPadding: page.theme.gapXs
        bottomPadding: page.theme.gapXs

        contentItem: Rectangle {
            implicitWidth: 184
            implicitHeight: 1
            color: page.theme.chromeHairline
        }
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

        MouseArea {
            id: hoverArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: page.chromeVisible ? Qt.ArrowCursor : Qt.BlankCursor
            onClicked: {
                if (!page.backend.hasVideo)
                    return
                page.backend.ended ? page.backend.replay() : page.backend.togglePause()
            }
            onPositionChanged: page.showChrome()
            onEntered: page.showChrome()
            onExited: hideTimer.restart()
        }

        Column {
            anchors.centerIn: parent
            spacing: 8
            visible: !page.backend.hasVideo && !page.backend.btActive
                     && !page.backend.resolving
                     && !page.episodeSearchBusy && !page.episodeSearchFailed
                     && page.pendingNext === null

            Column {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 3

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "还没有打开视频"
                    color: page.theme.videoText
                    font.pixelSize: 16
                    font.weight: Font.DemiBold
                }

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "打开本地文件，或粘贴磁力链接开始观看"
                    color: page.theme.videoTextMuted
                    font.pixelSize: 12
                }
            }

            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 8

                ChromeButton {
                    id: openVideoButton
                    text: "打开视频"
                    icon.name: "folder-open-symbolic"
                    icon.width: 16
                    icon.height: 16
                    icon.color: page.theme.accentForeground
                    textColor: page.theme.accentForeground
                    leftPadding: 14
                    rightPadding: 14
                    topPadding: 7
                    bottomPadding: 7

                    background: Rectangle {
                        radius: page.theme.radiusControl
                        color: openVideoButton.down
                            ? Qt.darker(page.theme.accent, 1.15)
                            : (openVideoButton.hovered
                                ? Qt.lighter(page.theme.accent, 1.08)
                                : page.theme.accent)

                        Behavior on color {
                            ColorAnimation { duration: page.theme.motionFast }
                        }
                    }

                    onClicked: videoDialog.open()
                }

                ChromeButton {
                    id: magnetButton
                    text: "磁力链接"
                    icon.name: "insert-link"
                    icon.width: 16
                    icon.height: 16
                    icon.color: page.theme.chromeText
                    textColor: page.theme.chromeText
                    leftPadding: 14
                    rightPadding: 14
                    topPadding: 7
                    bottomPadding: 7

                    background: Rectangle {
                        radius: page.theme.radiusControl
                        color: magnetButton.down
                            ? page.theme.chromePressed
                            : (magnetButton.hovered
                                ? page.theme.chromeHover
                                : page.theme.chrome)
                        border.width: 1
                        border.color: page.theme.chromeHairline

                        Behavior on color {
                            ColorAnimation { duration: page.theme.motionFast }
                        }
                    }

                    onClicked: btDialog.open()
                }
            }
        }

        Column {
            anchors.centerIn: parent
            spacing: 10
            visible: page.episodeSearchBusy

            ChromeSpinner {
                anchors.horizontalCenter: parent.horizontalCenter
                running: parent.visible
            }

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                text: page.episodeSearchMessage
                color: page.theme.chromeTextMuted
                font.pixelSize: 12
            }
        }

        Column {
            anchors.centerIn: parent
            width: Math.min(parent.width - 48, 440)
            spacing: 10
            visible: page.episodeSearchFailed
                     && !page.backend.resolving && !page.backend.btActive

            Label {
                width: parent.width
                text: "没能自动播放这一集"
                color: page.theme.videoText
                font.pixelSize: 16
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
            }

            Label {
                width: parent.width
                text: page.episodeSearchMessage
                color: page.theme.videoTextMuted
                font.pixelSize: 12
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
            }

            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 8

                PlayerActionButton {
                    text: "重试"
                    primary: true
                    icon.name: "view-refresh"
                    icon.width: 16
                    icon.height: 16
                    onClicked: page.retrySearchRequested()
                }

                PlayerActionButton {
                    text: "选择片源…"
                    icon.name: "view-list-details"
                    icon.width: 16
                    icon.height: 16
                    onClicked: page.chooseSourceRequested()
                }

                PlayerActionButton {
                    text: "返回详情"
                    icon.name: "go-previous"
                    icon.width: 16
                    icon.height: 16
                    onClicked: page.back()
                }
            }
        }

        Column {
            anchors.centerIn: parent
            spacing: 10
            visible: (page.backend.btActive || page.backend.resolving) && !page.backend.hasVideo

            ChromeSpinner {
                anchors.horizontalCenter: parent.horizontalCenter
                running: parent.visible
            }

            ProgressBar {
                id: btProgressBar
                anchors.horizontalCenter: parent.horizontalCenter
                width: 220
                from: 0
                to: 1
                value: page.backend.btProgress
                visible: page.backend.btActive

                background: Rectangle {
                    implicitHeight: 4
                    radius: height / 2
                    color: page.theme.chromeTrack
                }

                contentItem: Item {
                    Rectangle {
                        width: parent.width * btProgressBar.visualPosition
                        height: parent.height
                        radius: height / 2
                        color: page.theme.accent
                    }
                }
            }

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                text: page.backend.resolving
                    ? page.backend.resolveStatus
                    : page.backend.btStatus
                color: page.theme.chromeTextMuted
                font.pixelSize: 12
            }
        }

        ChromeSpinner {
            anchors.centerIn: parent
            running: page.backend.buffering && page.backend.hasVideo
            visible: running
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

    Timer {
        id: nextTimer
        interval: 1000
        repeat: true
        onTriggered: {
            if (page.pendingNextSeconds > 1) {
                page.pendingNextSeconds -= 1
            } else {
                page.playNextNow()
            }
        }
    }

    onActiveChanged: {
        if (active) {
            page.showChrome()
        } else {
            page.cancelNext()
            page.chromeVisible = true
            volumeControl.expanded = false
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

    ChromeToolButton {
        id: centerPlayButton
        anchors.centerIn: parent
        width: 83
        height: 83
        glyphSize: 36
        icon.name: page.backend.ended ? "view-refresh" : "media-playback-start"
        visible: page.backend.hasVideo && (page.backend.paused || page.backend.ended)
        opacity: page.chromeVisible ? 1 : 0
        scale: page.chromeVisible ? 1 : 0.92

        background: Rectangle {
            radius: width / 2
            color: centerPlayButton.down
                ? page.theme.chromePressed
                : (centerPlayButton.hovered ? page.theme.chromeHover : page.theme.chrome)
            border.width: 1
            border.color: page.theme.chromeHairline
        }

        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionFast; easing.type: Easing.OutCubic }
        }

        Behavior on scale {
            NumberAnimation { duration: page.theme.motionFast; easing.type: Easing.OutCubic }
        }

        onClicked: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
    }

    Rectangle {
        id: topBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: 56
        color: "transparent"
        opacity: page.chromeVisible ? 1 : 0
        visible: opacity > 0
        property bool hovered: topHover.hovered

        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            height: 104

            gradient: Gradient {
                GradientStop { position: 0; color: page.theme.topScrim }
                GradientStop { position: 1; color: page.theme.topScrimFade }
            }
        }

        HoverHandler {
            id: topHover
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            anchors.rightMargin: 8
            spacing: 4

            ChromeToolButton {
                icon.name: "go-previous"
                onClicked: page.back()
            }

            Column {
                Layout.fillWidth: true
                Layout.leftMargin: 2
                spacing: 0

                Label {
                    width: parent.width
                    text: page.backend.title
                    visible: text.length > 0
                    color: page.theme.chromeText
                    font.pixelSize: 13
                    font.bold: true
                    elide: Text.ElideRight
                }

                Label {
                    width: parent.width
                    text: page.statusLine
                    visible: text.length > 0
                    color: page.backend.error.length > 0
                        ? page.theme.chromeDanger
                        : page.theme.chromeTextMuted
                    font.pixelSize: 11
                    elide: Text.ElideRight
                }
            }

            ChromeToolButton {
                id: sourceButton
                visible: page.sources.length > 1
                icon.name: "view-refresh"
                Accessible.name: "切换片源"
                onClicked: sourceMenu.open()
            }

            ChromeToolButton {
                id: moreButton
                icon.name: "application-menu"
                onClicked: moreMenu.opened ? moreMenu.close() : moreMenu.open()
            }
        }
    }

    Rectangle {
        id: bottomBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 84
        color: "transparent"
        opacity: page.chromeVisible ? 1 : 0
        visible: opacity > 0
        property bool hovered: bottomHover.hovered

        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 140

            gradient: Gradient {
                GradientStop { position: 0; color: page.theme.topScrimFade }
                GradientStop { position: 0.38; color: page.theme.bottomScrimSoft }
                GradientStop { position: 1; color: page.theme.bottomScrim }
            }
        }

        HoverHandler {
            id: bottomHover
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 14
            anchors.rightMargin: 14
            spacing: 2

            ChromeToolButton {
                implicitWidth: 49
                implicitHeight: 49
                glyphSize: 29
                icon.name: page.backend.ended
                    ? "media-playback-start"
                    : (page.backend.paused ? "media-playback-start" : "media-playback-pause")
                enabled: page.backend.hasVideo
                onClicked: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
            }

            ChromeToolButton {
                icon.name: "media-seek-backward"
                enabled: page.backend.hasVideo
                onClicked: page.backend.seek(Math.max(0, page.backend.position - 10))
            }

            ChromeToolButton {
                icon.name: "media-seek-forward"
                enabled: page.backend.hasVideo
                onClicked: page.backend.seek(page.backend.position + 10)
            }

            Label {
                Layout.leftMargin: 8
                text: page.clockText(page.backend.position)
                color: page.theme.chromeText
                font.pixelSize: 16
                font.features: ({ "tnum": 1 })
            }

            ChromeSlider {
                id: seekSlider
                Layout.fillWidth: true
                Layout.minimumWidth: 96
                from: 0
                to: Math.max(page.backend.duration, 1)
                enabled: page.backend.duration > 0
                onMoved: page.backend.seek(value)
            }

            Label {
                text: page.clockText(page.backend.duration)
                color: page.theme.chromeTextMuted
                font.pixelSize: 16
                font.features: ({ "tnum": 1 })
            }

            // 音量：平时只留一个图标，悬浮才展开竖直滑条；两者都能用滚轮调。
            Item {
                id: volumeControl

                implicitWidth: 39
                implicitHeight: 39
                property bool expanded: false

                function showPanel() {
                    volumeCloseTimer.stop()
                    expanded = true
                }

                function hidePanelSoon() {
                    if (!muteHover.hovered && !volumePanelHover.hovered && !volumeSlider.pressed)
                        volumeCloseTimer.restart()
                }

                ChromeToolButton {
                    id: muteButton

                    anchors.fill: parent
                    icon.name: page.backend.muted ? "audio-volume-muted" : "audio-volume-high"
                    Accessible.name: page.backend.muted ? "取消静音" : "静音"
                    enabled: page.backend.hasVideo
                    onClicked: page.backend.toggleMute()

                    HoverHandler {
                        id: muteHover
                        enabled: page.backend.hasVideo
                        onHoveredChanged: hovered
                            ? volumeControl.showPanel()
                            : volumeControl.hidePanelSoon()
                    }

                    WheelHandler {
                        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                        onWheel: function(event) {
                            event.accepted = true
                            page.stepVolume(event.angleDelta.y)
                        }
                    }
                }

                Rectangle {
                    id: volumePanel

                    width: 57
                    height: 192
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.bottom: parent.top
                    anchors.bottomMargin: 3
                    radius: page.theme.radiusSurface
                    color: page.theme.chrome
                    border.width: 1
                    border.color: page.theme.chromeHairline
                    visible: opacity > 0
                    opacity: volumeControl.expanded ? 1 : 0

                    Behavior on opacity {
                        NumberAnimation { duration: page.theme.motionFast }
                    }

                    HoverHandler {
                        id: volumePanelHover
                        onHoveredChanged: hovered
                            ? volumeControl.showPanel()
                            : volumeControl.hidePanelSoon()
                    }

                    WheelHandler {
                        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                        onWheel: function(event) {
                            event.accepted = true
                            page.stepVolume(event.angleDelta.y)
                        }
                    }

                    ChromeVolumeSlider {
                        id: volumeSlider

                        anchors.fill: parent
                        anchors.topMargin: 18
                        anchors.bottomMargin: 18
                        anchors.leftMargin: 13
                        anchors.rightMargin: 13
                        from: 0
                        to: 100
                        Accessible.name: "音量"
                        enabled: page.backend.hasVideo
                        onMoved: page.backend.setVolume(Math.round(value))
                    }
                }

                Timer {
                    id: volumeCloseTimer
                    interval: 260
                    onTriggered: if (!muteHover.hovered && !volumePanelHover.hovered
                                     && !volumeSlider.pressed)
                        volumeControl.expanded = false
                }
            }

            ChromeToolButton {
                id: speedButton
                implicitWidth: 62
                text: page.speedLabel(page.backend.speed)
                display: AbstractButton.TextOnly
                enabled: page.backend.hasVideo
                onClicked: speedMenu.opened ? speedMenu.close() : speedMenu.open()

                contentItem: Text {
                    text: speedButton.text
                    color: page.theme.chromeText
                    font.pixelSize: 14
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }

            ChromeToolButton {
                id: anime4kButton
                implicitWidth: 68
                text: page.backend.anime4k === 0
                    ? "超分"
                    : "超分·" + page.anime4kLetter(page.backend.anime4k)
                display: AbstractButton.TextOnly
                enabled: page.backend.hasVideo
                Accessible.name: "超分（Anime4K）"
                onClicked: anime4kMenu.opened ? anime4kMenu.close() : anime4kMenu.open()

                contentItem: Text {
                    text: anime4kButton.text
                    color: page.theme.chromeText
                    font.pixelSize: 14
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    opacity: anime4kButton.enabled ? 1.0 : 0.5
                }
            }

            ChromeToolButton {
                icon.name: "add-subtitle"
                enabled: page.backend.hasVideo
                onClicked: subtitleDialog.open()
            }

            ChromeToolButton {
                icon.name: page.isFullscreen ? "view-restore" : "view-fullscreen"
                onClicked: page.toggleFullscreen()
            }
        }
    }

    Rectangle {
        id: nextOverlay
        visible: page.pendingNext !== null
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 88
        width: Math.min(parent.width - 32, 460)
        implicitHeight: nextRow.implicitHeight + 20
        radius: page.theme.radiusSurface
        color: page.theme.surfaceRaised
        border.width: 1
        border.color: page.theme.hairline
        z: 10

        MouseArea {
            anchors.fill: parent
        }

        RowLayout {
            id: nextRow
            anchors.fill: parent
            anchors.margins: 10
            spacing: page.theme.gapSm

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                Label {
                    Layout.fillWidth: true
                    text: page.pendingNext ? "即将播放 " + page.pendingNext.label : ""
                    color: page.theme.textPrimary
                    font.pixelSize: page.theme.fontBody
                    font.bold: true
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    text: page.pendingNextSeconds + " 秒后开始"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }
            }

            PlayerActionButton {
                text: "立即播放"
                primary: true
                onClicked: page.playNextNow()
            }

            PlayerActionButton {
                text: "取消"
                onClicked: page.cancelNext()
            }
        }
    }

    Binding {
        target: seekSlider
        property: "value"
        value: page.backend.position
        when: !seekSlider.pressed
    }

    Binding {
        target: volumeSlider
        property: "value"
        value: page.backend.volume
        when: !volumeSlider.pressed
    }

    PlayerMenu {
        id: sourceMenu
        parent: page

        onAboutToShow: {
            var anchor = sourceButton.mapToItem(page, 0, 0)
            x = Math.min(page.width - width - 8, anchor.x + sourceButton.width - width)
            y = anchor.y + sourceButton.height
        }

        PlayerMenuItem {
            text: "换下一个源"
            enabled: page.backend.canTryNextSource
            onTriggered: page.backend.playNextSource()
        }

        Repeater {
            model: page.sources

            delegate: PlayerMenuItem {
                required property var modelData

                text: modelData.label
                checkable: true
                checked: modelData.active
                onTriggered: page.backend.playSource(modelData.index)
            }
        }
    }

    PlayerMenu {
        id: moreMenu
        parent: page

        onAboutToShow: {
            var anchor = moreButton.mapToItem(page, 0, 0)
            x = Math.min(page.width - width - 8, anchor.x + moreButton.width - width)
            y = anchor.y + moreButton.height
        }

        PlayerMenuItem {
            text: "打开视频"
            icon.name: "folder-open"
            onTriggered: videoDialog.open()
        }

        PlayerMenuItem {
            text: "磁力链接"
            icon.name: "insert-link"
            onTriggered: btDialog.open()
        }

        PlayerMenuItem {
            text: "载入字幕"
            icon.name: "add-subtitle"
            enabled: page.backend.hasVideo
            onTriggered: subtitleDialog.open()
        }

        PlayerMenuSeparator {}

        PlayerMenuItem {
            text: "停止播放"
            icon.name: "media-playback-stop"
            enabled: page.backend.hasVideo || page.backend.btActive || page.backend.resolving
            onTriggered: page.backend.stop()
        }
    }

    PlayerMenu {
        id: speedMenu
        parent: page

        onAboutToShow: {
            var anchor = speedButton.mapToItem(page, 0, 0)
            x = Math.max(8, Math.min(page.width - width - 8,
                                     anchor.x + speedButton.width / 2 - width / 2))
            y = anchor.y - height
        }

        Repeater {
            model: [0.75, 1.0, 1.25, 1.5, 2.0]

            delegate: PlayerMenuItem {
                required property var modelData

                text: page.speedLabel(modelData)
                checkable: true
                checked: Math.abs(page.backend.speed - modelData) < 0.01
                onTriggered: page.backend.setSpeed(modelData)
            }
        }
    }

    PlayerMenu {
        id: anime4kMenu
        parent: page

        onAboutToShow: {
            var anchor = anime4kButton.mapToItem(page, 0, 0)
            x = Math.max(8, Math.min(page.width - width - 8,
                                     anchor.x + anime4kButton.width / 2 - width / 2))
            y = anchor.y - height
        }

        Repeater {
            model: [
                { "mode": 0, "label": "关闭" },
                { "mode": 1, "label": "A · 高画质" },
                { "mode": 2, "label": "B · 均衡" },
                { "mode": 3, "label": "C · 轻量" }
            ]

            delegate: PlayerMenuItem {
                required property var modelData

                text: modelData.label
                checkable: true
                checked: page.backend.anime4k === modelData.mode
                onTriggered: page.backend.setAnime4k(modelData.mode)
            }
        }
    }

    Timer {
        interval: 100
        repeat: true
        running: page.active
        onTriggered: page.backend.tick()
    }
}

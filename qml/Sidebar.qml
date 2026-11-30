import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: sidebar

    property var theme
    property int currentRoute: 0
    property int activeDownloads: 0
    readonly property real defaultWidth: 188
    // 最窄时只保留图标；文字放不下时才进入 compact 模式。
    readonly property real minimumWidth: 60
    readonly property real maximumWidth: defaultWidth
    readonly property var navItems: [
        { label: "继续", route: 0, icon: "layout-grid" },
        { label: "追番", route: 5, icon: "heart" },
        { label: "探索", route: 1, icon: "compass" },
        { label: "下载", route: 6, icon: "download" },
        { label: "设置", route: 4, icon: "settings" }
    ]
    readonly property string widestNavLabel: {
        var widest = ""
        for (var i = 0; i < navItems.length; ++i) {
            if (navItems[i].label.length > widest.length)
                widest = navItems[i].label
        }
        return widest
    }
    readonly property real labelFitWidth: theme.gapSm * 2 + theme.gapMd * 2
        + 18 + theme.gapSm + navLabelMetrics.advanceWidth
    readonly property real badgeFitWidth: labelFitWidth + 26
    readonly property bool compact: width < labelFitWidth
    signal navigate(int index)
    signal resizeRequested(real width)

    TextMetrics {
        id: navLabelMetrics
        font.pixelSize: sidebar.theme.fontBody
        font.bold: true
        text: sidebar.widestNavLabel
    }

    function updateSelection(animate) {
        if (!selectionHighlight || !navRepeater)
            return

        var target = -selectionHighlight.height
        var found = false
        for (var i = 0; i < navRepeater.count; ++i) {
            var item = navRepeater.itemAt(i)
            if (item && item.navRoute === currentRoute) {
                var position = item.mapToItem(sidebar, 0, 0)
                target = position.y
                found = true
                break
            }
        }

        selectionHighlight.visible = found
        if (animate && selectionHighlight.y >= 0 && target >= 0) {
            selectionHighlight.y = target
        } else {
            selectionMotion.enabled = false
            selectionHighlight.y = target
            selectionMotion.enabled = true
        }
    }

    onCurrentRouteChanged: updateSelection(true)
    Component.onCompleted: Qt.callLater(function () {
        updateSelection(false)
    })

    color: Qt.tint(theme.surface, Qt.rgba(theme.textPrimary.r,
                                          theme.textPrimary.g,
                                          theme.textPrimary.b, 0.04))
    implicitWidth: defaultWidth

    Rectangle {
        anchors.right: parent.right
        width: resizeHandle.pressed || resizeHandle.containsMouse ? 2 : 1
        height: parent.height
        color: resizeHandle.pressed || resizeHandle.containsMouse
            ? theme.accent
            : theme.hairline

        Behavior on width {
            NumberAnimation { duration: sidebar.theme.motionFast }
        }

        Behavior on color {
            ColorAnimation { duration: sidebar.theme.motionFast }
        }
    }

    Rectangle {
        id: selectionHighlight
        x: theme.gapSm
        y: -height
        width: sidebar.width - theme.gapSm * 2
        height: 40
        radius: theme.radiusControl
        color: theme.selected
        visible: false

        Behavior on y {
            id: selectionMotion
            NumberAnimation {
                duration: sidebar.theme.motionSelection
                easing.type: Easing.OutBack
                easing.overshoot: 1.4
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapSm
        anchors.rightMargin: theme.gapSm
        anchors.topMargin: theme.gapMd
        anchors.bottomMargin: theme.gapMd
        spacing: theme.gapXs

        Repeater {
            id: navRepeater
            model: sidebar.navItems

            delegate: Button {
                id: navButton
                property int navRoute: modelData.route
                Layout.fillWidth: true
                Layout.preferredHeight: 40
                padding: 0
                focusPolicy: Qt.NoFocus
                text: modelData.label
                onClicked: sidebar.navigate(modelData.route)

                contentItem: Item {
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        x: sidebar.compact
                            ? Math.round((parent.width - width) / 2)
                            : sidebar.theme.gapMd
                        spacing: sidebar.theme.gapSm

                        NavIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 18
                            height: 18
                            name: modelData.icon
                            color: sidebar.currentRoute === modelData.route
                                ? sidebar.theme.accent
                                : sidebar.theme.textSecondary

                            Behavior on color {
                                ColorAnimation { duration: sidebar.theme.motionFast }
                            }
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !sidebar.compact
                            text: navButton.text
                            color: sidebar.currentRoute === modelData.route
                                ? sidebar.theme.accent
                                : sidebar.theme.textSecondary
                            font.pixelSize: sidebar.theme.fontBody
                            font.bold: sidebar.currentRoute === modelData.route

                            Behavior on color {
                                ColorAnimation { duration: sidebar.theme.motionFast }
                            }
                        }
                    }

                    Rectangle {
                        visible: navButton.navRoute === 6
                            && sidebar.activeDownloads > 0
                            && sidebar.width >= sidebar.badgeFitWidth
                        anchors.right: parent.right
                        anchors.rightMargin: sidebar.theme.gapMd
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(18, downloadCount.implicitWidth + 8)
                        height: 18
                        radius: height / 2
                        color: sidebar.theme.accent

                        Text {
                            id: downloadCount
                            anchors.centerIn: parent
                            text: sidebar.activeDownloads
                            color: sidebar.theme.accentForeground
                            font.pixelSize: sidebar.theme.fontCaption
                            font.bold: true
                        }
                    }
                }

                ToolTip.visible: navButton.hovered && sidebar.compact
                ToolTip.text: navButton.text
                ToolTip.delay: 500

                background: Rectangle {
                    radius: sidebar.theme.radiusControl
                    color: navButton.hovered
                           && sidebar.currentRoute !== modelData.route
                        ? sidebar.theme.hover
                        : "transparent"
                }
            }
        }

        Item { Layout.fillHeight: true }
    }

    MouseArea {
        id: resizeHandle
        anchors.right: parent.right
        width: 7
        height: parent.height
        hoverEnabled: true
        preventStealing: true
        cursorShape: Qt.SplitHCursor
        property real pressSceneX: 0
        property real pressWidth: 0

        onPressed: function (mouse) {
            pressSceneX = mapToItem(null, mouse.x, mouse.y).x
            pressWidth = sidebar.width
        }

        onPositionChanged: function (mouse) {
            if (!pressed)
                return
            var sceneX = mapToItem(null, mouse.x, mouse.y).x
            var target = pressWidth + sceneX - pressSceneX
            sidebar.resizeRequested(Math.max(sidebar.minimumWidth,
                Math.min(sidebar.maximumWidth, target)))
        }

        onDoubleClicked: sidebar.resizeRequested(sidebar.defaultWidth)
    }
}

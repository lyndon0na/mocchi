import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: sidebar

    property var theme
    property int currentRoute: 0
    property int activeDownloads: 0
    signal navigate(int index)

    function updateSelection(animate) {
        if (!selectionHighlight || !navRepeater)
            return

        var target = -selectionHighlight.height
        var targetX = theme.gapSm
        var targetWidth = sidebar.width - theme.gapSm * 2
        var found = false
        for (var i = 0; i < navRepeater.count; ++i) {
            var item = navRepeater.itemAt(i)
            if (item && item.navRoute === currentRoute) {
                var position = item.mapToItem(sidebar, 0, 0)
                target = position.y
                targetX = position.x
                targetWidth = item.width
                found = true
                break
            }
        }

        selectionHighlight.visible = found
        selectionHighlight.x = targetX
        selectionHighlight.width = targetWidth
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
    implicitWidth: 188

    Rectangle {
        anchors.right: parent.right
        width: 1
        height: parent.height
        color: theme.hairline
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
            model: [
                { label: "首页", route: 0, icon: "layout-grid" },
                { label: "追番", route: 5, icon: "heart" },
                { label: "探索", route: 1, icon: "compass" },
                { label: "下载", route: 6, icon: "download" },
                { label: "设置", route: 4, icon: "settings" }
            ]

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
                        anchors.left: parent.left
                        anchors.leftMargin: sidebar.theme.gapMd
                        anchors.verticalCenter: parent.verticalCenter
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
                        visible: navButton.navRoute === 6 && sidebar.activeDownloads > 0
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
}

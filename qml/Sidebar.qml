import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: sidebar

    property var theme
    property int currentRoute: 0
    signal navigate(int index)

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

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapSm
        anchors.rightMargin: theme.gapSm
        anchors.topMargin: theme.gapMd
        anchors.bottomMargin: theme.gapMd
        spacing: theme.gapXs

        Repeater {
            model: [
                { label: "首页", route: 0, icon: "layout-grid" },
                { label: "追番", route: 5, icon: "heart" },
                { label: "探索", route: 1, icon: "compass" },
                { label: "设置", route: 4, icon: "settings" }
            ]

            delegate: Button {
                id: navButton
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
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: navButton.text
                            color: sidebar.currentRoute === modelData.route
                                ? sidebar.theme.accent
                                : sidebar.theme.textSecondary
                            font.pixelSize: sidebar.theme.fontBody
                            font.bold: sidebar.currentRoute === modelData.route
                        }
                    }
                }

                background: Rectangle {
                    radius: sidebar.theme.radiusControl
                    color: sidebar.currentRoute === modelData.route
                        ? sidebar.theme.selected
                        : (navButton.hovered ? sidebar.theme.hover : "transparent")
                }
            }
        }

        Item { Layout.fillHeight: true }
    }
}

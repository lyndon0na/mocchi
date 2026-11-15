import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: sidebar

    property var theme
    property int currentRoute: 0
    signal navigate(int index)

    color: "transparent"
    implicitWidth: 208

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.rightMargin: theme.gapMd
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapSm

        Repeater {
            model: [
                { label: "番剧库", route: 0 },
                { label: "我的番剧", route: 5 },
                { label: "搜索", route: 1 },
                { label: "播放器", route: 3 },
                { label: "设置", route: 4 }
            ]

            delegate: Button {
                id: navButton
                Layout.fillWidth: true
                Layout.preferredHeight: 40
                padding: 0
                focusPolicy: Qt.NoFocus
                text: modelData.label
                onClicked: sidebar.navigate(modelData.route)

                contentItem: Text {
                    text: navButton.text
                    color: sidebar.currentRoute === modelData.route
                        ? sidebar.theme.accent
                        : sidebar.theme.textSecondary
                    font.pixelSize: sidebar.theme.fontBody
                    font.bold: sidebar.currentRoute === modelData.route
                    leftPadding: sidebar.theme.gapMd
                    verticalAlignment: Text.AlignVCenter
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

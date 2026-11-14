import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: sidebar

    property var bangumi
    property var pikpak
    property var theme
    property int currentRoute: 0
    signal navigate(int index)
    signal loginRequested()
    signal logoutRequested()

    color: theme.base
    implicitWidth: 208

    Rectangle {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        width: 1
        color: theme.hairline
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapMd
        anchors.rightMargin: theme.gapMd
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapMd
        spacing: theme.gapSm

        Label {
            text: "ani-qt"
            color: theme.textPrimary
            font.pixelSize: theme.fontTitle
            font.bold: true
        }

        Label {
            text: "Bangumi 番剧库"
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
            Layout.bottomMargin: theme.gapMd
        }

        Repeater {
            model: [
                { label: "番剧库", route: 0 },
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

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 84
            radius: sidebar.theme.radiusSurface
            color: sidebar.theme.surfaceRaised
            border.color: sidebar.theme.hairline

            RowLayout {
                anchors.fill: parent
                anchors.margins: sidebar.theme.gapMd
                spacing: sidebar.theme.gapSm

                Rectangle {
                    Layout.preferredWidth: 40
                    Layout.preferredHeight: 40
                    radius: 20
                    color: sidebar.theme.selected
                    clip: true

                    Image {
                        id: avatarImage
                        anchors.fill: parent
                        source: sidebar.bangumi.avatar
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                        cache: true
                        visible: status === Image.Ready
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: !avatarImage.visible
                        text: (sidebar.bangumi.nickname.length > 0
                            ? sidebar.bangumi.nickname
                            : "?").charAt(0)
                        color: sidebar.theme.accent
                        font.pixelSize: sidebar.theme.fontTitle
                        font.bold: true
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2

                    Label {
                        Layout.fillWidth: true
                        text: sidebar.bangumi.restoring
                            ? (sidebar.bangumi.loggedIn
                                ? sidebar.bangumi.nickname
                                : "正在恢复登录…")
                            : (sidebar.bangumi.loggedIn
                                ? sidebar.bangumi.nickname
                                : "未登录")
                        color: sidebar.theme.textPrimary
                        font.pixelSize: sidebar.theme.fontBody
                        font.bold: true
                        elide: Text.ElideRight
                    }

                    Label {
                        Layout.fillWidth: true
                        text: sidebar.bangumi.restoring
                            ? (sidebar.bangumi.loggedIn
                                ? "正在验证登录…"
                                : "请稍候")
                            : (sidebar.bangumi.loggedIn
                                ? "@" + sidebar.bangumi.username
                                : "登录后同步收藏")
                        color: sidebar.theme.textMuted
                        font.pixelSize: sidebar.theme.fontMeta
                        elide: Text.ElideRight
                    }
                }
            }
        }

        Button {
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            text: sidebar.bangumi.restoring
                ? "正在恢复…"
                : (sidebar.bangumi.loggedIn ? "退出登录" : "登录 Bangumi")
            enabled: !sidebar.bangumi.busy && !sidebar.bangumi.restoring
            onClicked: {
                if (sidebar.bangumi.loggedIn)
                    sidebar.logoutRequested()
                else
                    sidebar.loginRequested()
            }
        }

        Button {
            id: pikpakStatus
            Layout.fillWidth: true
            Layout.preferredHeight: 30
            padding: 0
            focusPolicy: Qt.NoFocus
            onClicked: sidebar.navigate(4)

            contentItem: RowLayout {
                spacing: sidebar.theme.gapSm

                Rectangle {
                    Layout.preferredWidth: 6
                    Layout.preferredHeight: 6
                    radius: 3
                    color: sidebar.pikpak.loggedIn
                        ? sidebar.theme.accent
                        : sidebar.theme.textMuted
                }

                Text {
                    text: sidebar.pikpak.restoring
                        ? "PikPak 连接中…"
                        : (sidebar.pikpak.loggedIn
                            ? "PikPak 已连接"
                            : "PikPak 未登录")
                    color: sidebar.theme.textMuted
                    font.pixelSize: sidebar.theme.fontMeta
                    verticalAlignment: Text.AlignVCenter
                }

                Item { Layout.fillWidth: true }
            }

            background: Rectangle {
                radius: sidebar.theme.radiusControl
                color: pikpakStatus.hovered ? sidebar.theme.hover : "transparent"
            }
        }
    }
}

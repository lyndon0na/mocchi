import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 首页「继续」卡：积压条目的 320×88 版本。
// 有集数或本机进度时给直达播放按钮；只有收藏进度的条目退回选集页。
Rectangle {
    id: card

    property var item: ({})
    property var theme

    readonly property bool playable: (item.key && item.key.length > 0)
        || (item.episode_id || 0) > 0
        || (item.episode || 0) > 0
    readonly property real lineProgress: {
        var total = item.total_episodes || 0
        var watched = item.ep_status || 0
        if (total > 0)
            return Math.max(0, Math.min(1, watched / total))
        return Math.max(0, Math.min(1, item.progress || 0))
    }

    signal playRequested()
    signal openDetailRequested()

    implicitWidth: 320
    implicitHeight: 88
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.width: 1
    border.color: hover.hovered ? theme.accent : theme.hairline

    Accessible.name: (card.item.title || "") + " " + (card.item.status_line || "")
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.openDetailRequested()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: card.openDetailRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 10
        spacing: 10

        RoundedImage {
            Layout.preferredWidth: 44
            Layout.preferredHeight: 62
            radius: theme.radiusControl
            backgroundColor: theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            source: card.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 2

            Label {
                Layout.fillWidth: true
                text: card.item.title || ""
                color: card.theme.textPrimary
                font.pixelSize: card.theme.fontSection
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                text: card.item.status_line || ""
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontMeta
                elide: Text.ElideRight
            }

            Item { Layout.fillHeight: true }

            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: 26
                spacing: 8

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 3
                    radius: 1.5
                    color: card.theme.hover

                    Rectangle {
                        width: Math.max(0, parent.width * card.lineProgress)
                        height: parent.height
                        radius: parent.radius
                        color: card.theme.accent
                    }
                }

                Button {
                    id: actionButton
                    readonly property bool direct: card.playable
                    Layout.preferredHeight: 26
                    Layout.maximumWidth: 150
                    leftPadding: 10
                    rightPadding: 10
                    topPadding: 0
                    bottomPadding: 0
                    text: actionButton.direct
                        ? (card.item.play_label || "▶ 继续播放")
                        : "选集"
                    focusPolicy: Qt.NoFocus
                    hoverEnabled: true
                    Accessible.name: text
                    onClicked: actionButton.direct
                        ? card.playRequested()
                        : card.openDetailRequested()

                    contentItem: Text {
                        text: actionButton.text
                        color: actionButton.direct
                            ? card.theme.accentForeground
                            : card.theme.accent
                        font.pixelSize: card.theme.fontMeta
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                    }

                    background: Rectangle {
                        radius: height / 2
                        color: actionButton.direct
                            ? (actionButton.hovered || actionButton.down
                                ? Qt.lighter(card.theme.accent, 1.08)
                                : card.theme.accent)
                            : (actionButton.hovered || actionButton.down
                                ? card.theme.selected
                                : "transparent")
                        border.width: actionButton.direct ? 0 : 1
                        border.color: card.theme.hairline
                    }
                }
            }
        }
    }
}

import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 首页「继续」紧凑卡：封面 44×60，右侧只保留可选集提示和 2px 进度条。
Rectangle {
    id: card

    property var item: ({})
    property var theme

    readonly property bool playable: (item.key && item.key.length > 0)
        || (item.episode_id || 0) > 0
        || (item.episode || 0) > 0
    readonly property real lineProgress: {
        var total = card.item.total_episodes || 0
        var watched = card.item.ep_status || 0
        if (total > 0)
            return Math.max(0, Math.min(1, watched / total))
        return Math.max(0, Math.min(1, card.item.progress || 0))
    }

    signal playRequested()
    signal openDetailRequested()

    implicitHeight: 78
    radius: theme.radiusCard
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
        spacing: 12

        RoundedImage {
            Layout.preferredWidth: 44
            Layout.preferredHeight: 60
            radius: card.theme.radiusSurface
            backgroundColor: card.theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: card.theme.nsfwBlur && card.item.nsfw === true
            source: card.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 4

            Text {
                Layout.fillWidth: true
                text: card.item.title || ""
                color: card.theme.textPrimary
                font.pixelSize: card.theme.fontHomeBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Text {
                    Layout.fillWidth: true
                    text: card.item.status_line || ""
                    color: card.theme.textMuted
                    font.pixelSize: card.theme.fontHomeMeta
                    elide: Text.ElideRight
                }

                Text {
                    text: "选集"
                    color: card.theme.textSecondary
                    opacity: hover.hovered ? 1 : 0.55
                    font.pixelSize: card.theme.fontHomeMeta
                }
            }

            Item { Layout.fillHeight: true }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 2
                radius: 1
                color: card.theme.chipSurface
                visible: card.lineProgress > 0

                Rectangle {
                    width: Math.max(0, parent.width * card.lineProgress)
                    height: parent.height
                    radius: parent.radius
                    color: Qt.rgba(card.theme.accent.r, card.theme.accent.g,
                                   card.theme.accent.b, 0.72)
                }
            }
        }
    }
}

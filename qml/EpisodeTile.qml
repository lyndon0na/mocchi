import QtQuick
import QtQuick.Controls

Rectangle {
    id: tile

    property var item: ({})
    property var theme
    property bool watched: false
    property bool current: false
    property bool unaired: false
    property bool markable: false
    property bool pending: false
    property bool locked: false
    property real progress: 0

    signal activated(var item)
    signal watchedToggled(var item, bool watched)
    signal menuRequested(var item, var anchor)

    implicitHeight: 58
    radius: theme.radiusControl
    color: current ? theme.selected
        : (hover.hovered ? theme.hover : theme.surfaceRaised)
    border.width: 1
    border.color: current ? theme.accent
        : (hover.hovered ? theme.accent : theme.hairline)
    opacity: unaired ? 0.45 : 1

    Accessible.role: Accessible.Button
    Accessible.name: (item.type_label || "") + " " + (item.number || "")
        + (watched ? "，已看" : "，未看") + (unaired ? "，未开播" : "")
    Accessible.description: markable ? "回车播放；右键可标记已看" : "回车播放"
    Accessible.onPressAction: tile.activated(tile.item)

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: function (mouse) {
            if (mouse.button === Qt.RightButton)
                tile.menuRequested(tile.item, tile)
            else
                tile.activated(tile.item)
        }
    }

    Text {
        x: 12
        y: 8
        text: tile.item.number !== undefined ? tile.item.number : ""
        color: tile.watched ? tile.theme.textMuted : tile.theme.textPrimary
        font.pixelSize: 15
        font.bold: true
        font.family: "monospace"
    }

    Text {
        x: 12
        y: 31
        width: tile.width - 44
        text: tile.item.title || tile.item.name || ""
        color: tile.watched ? tile.theme.textMuted : tile.theme.textSecondary
        font.pixelSize: 11
        elide: Text.ElideRight
    }

    Rectangle {
        anchors.right: parent.right
        anchors.rightMargin: 9
        anchors.top: parent.top
        anchors.topMargin: 9
        width: 16
        height: 16
        radius: 8
        color: tile.watched ? tile.theme.accent : "transparent"
        border.width: tile.watched ? 0 : 1.5
        border.color: dotHover.hovered ? tile.theme.accent : tile.theme.hairline
        opacity: !tile.markable ? 0 : (tile.watched ? 0.7 : 1)

        Text {
            anchors.centerIn: parent
            visible: tile.watched
            text: "✓"
            color: tile.theme.accentForeground
            font.pixelSize: 10
            font.bold: true
        }

        HoverHandler {
            id: dotHover
            cursorShape: Qt.PointingHandCursor
        }

        ToolTip.visible: dotHover.hovered && tile.markable
        ToolTip.text: tile.watched ? "取消已看" : "标记为已看"

        MouseArea {
            anchors.fill: parent
            enabled: tile.markable && !tile.locked && !tile.pending
            onClicked: tile.watchedToggled(tile.item, !tile.watched)
        }
    }

    Rectangle {
        anchors.left: parent.left
        anchors.leftMargin: 10
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 5
        width: parent.width - 20
        height: 2
        radius: 1
        visible: tile.current && tile.progress > 0
        color: Qt.rgba(tile.theme.accent.r, tile.theme.accent.g, tile.theme.accent.b, 0.32)

        Rectangle {
            width: parent.width * Math.max(0, Math.min(1, tile.progress))
            height: parent.height
            radius: 1
            color: tile.theme.accent
        }
    }

    ToolTip.visible: hover.hovered && tile.unaired
    ToolTip.text: "未开播"
}

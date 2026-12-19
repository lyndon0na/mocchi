import QtQuick

Rectangle {
    id: tile

    property var theme
    property real tileWidth: 220
    property bool compact: false

    readonly property real imageHeight: compact ? 0 : Math.round(tileWidth * 9 / 16)

    width: tileWidth
    height: compact ? 58 : imageHeight + 48
    radius: theme.radiusControl
    color: theme.tileSurface ? theme.tileSurface : theme.surfaceRaised

    Rectangle {
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: tile.imageHeight
        radius: tile.theme.radiusControl
        color: Qt.rgba(tile.theme.textPrimary.r, tile.theme.textPrimary.g,
                       tile.theme.textPrimary.b, 0.06)
        visible: !tile.compact
    }

    Rectangle {
        x: 12
        y: tile.compact ? 9 : tile.imageHeight + 8
        width: Math.max(18, parent.width * 0.16)
        height: 10
        radius: 5
        color: Qt.rgba(tile.theme.textPrimary.r, tile.theme.textPrimary.g,
                       tile.theme.textPrimary.b, 0.16)
    }

    Rectangle {
        x: 12
        y: tile.compact ? 31 : tile.imageHeight + 26
        width: Math.max(28, parent.width * 0.54)
        height: 8
        radius: 4
        color: Qt.rgba(tile.theme.textPrimary.r, tile.theme.textPrimary.g,
                       tile.theme.textPrimary.b, 0.1)
    }
}

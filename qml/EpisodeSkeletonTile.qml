import QtQuick

Rectangle {
    id: tile

    property var theme
    property real tileWidth: 160

    width: tileWidth
    height: 58
    radius: theme.radiusControl
    color: theme.surfaceRaised
    border.width: 1
    border.color: theme.hairline

    Rectangle {
        x: 12
        y: 9
        width: Math.max(18, parent.width * 0.16)
        height: 10
        radius: 5
        color: Qt.rgba(tile.theme.textPrimary.r, tile.theme.textPrimary.g,
                       tile.theme.textPrimary.b, 0.16)
    }

    Rectangle {
        x: 12
        y: 31
        width: Math.max(28, parent.width * 0.54)
        height: 8
        radius: 4
        color: Qt.rgba(tile.theme.textPrimary.r, tile.theme.textPrimary.g,
                       tile.theme.textPrimary.b, 0.1)
    }
}

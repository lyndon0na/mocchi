import QtQuick
import io.mocchi 1.0

// 无卡片横向海报架：每个分区一行，超出宽度时横向滚动。
Flickable {
    id: shelf

    property var items: []
    property string selectedKey: ""
    property var theme
    property bool showRemove: false

    readonly property real tileWidth: 148
    readonly property real coverHeight: Math.round(tileWidth / 0.707)

    signal itemPlayRequested(var item)
    signal itemOpenRequested(var item)
    signal itemRemoveRequested(var item)

    implicitHeight: coverHeight + 54
    contentWidth: row.width
    contentHeight: height
    clip: true
    flickableDirection: Flickable.HorizontalFlick
    boundsBehavior: Flickable.StopAtBounds

    Row {
        id: row
        height: parent.height
        spacing: 16

        Repeater {
            model: shelf.items

            delegate: HomePosterTile {
                width: shelf.tileWidth
                item: modelData
                selected: shelf.selectedKey.length > 0
                    && (modelData.ref || "") === shelf.selectedKey
                playable: modelData.poster_playable === true
                removable: shelf.showRemove
                theme: shelf.theme
                onClicked: shelf.itemOpenRequested(modelData)
                onPlayRequested: shelf.itemPlayRequested(modelData)
                onRemoveRequested: shelf.itemRemoveRequested(modelData)
            }
        }
    }

    WheelHandler {
        acceptedModifiers: Qt.ShiftModifier
        onWheel: function (event) {
            var limit = Math.max(0, shelf.contentWidth - shelf.width)
            shelf.contentX = Math.max(0, Math.min(limit,
                shelf.contentX - event.angleDelta.y))
            event.accepted = true
        }
    }
}

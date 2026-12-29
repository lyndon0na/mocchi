import QtQuick
import io.mocchi 1.0

// 追番日历：按日期分列的横向时间轴，日期标题在轴线上方，
// 下方复用书架的海报瓦片；超出宽度横向滚动。
Flickable {
    id: timeline

    property var groups: []
    property string selectedKey: ""
    property var theme

    readonly property real tileWidth: 148
    readonly property real tileGap: 16
    readonly property real tileHeight: Math.round(tileWidth / 0.707) + 47
    readonly property real columnGap: 28
    readonly property int axisY: 26
    readonly property int tileTop: 38
    readonly property real axisAlpha: theme
        ? (theme.darkMode ? 0.18 : 0.16) : 0
    readonly property color axisColor: theme
        ? Qt.rgba(
            theme.textPrimary.r * axisAlpha
                + theme.surface.r * (1 - axisAlpha),
            theme.textPrimary.g * axisAlpha
                + theme.surface.g * (1 - axisAlpha),
            theme.textPrimary.b * axisAlpha
                + theme.surface.b * (1 - axisAlpha),
            1)
        : "transparent"

    implicitHeight: tileTop + tileHeight + 6
    contentWidth: Math.max(width, contentRow.width)
    contentHeight: height
    clip: true
    flickableDirection: Flickable.HorizontalFlick
    boundsBehavior: Flickable.StopAtBounds

    signal itemSelected(var item)

    // 多日期列时轴线只贯穿实际内容，节点压在轴线上。
    Rectangle {
        visible: timeline.groups.length > 1
        x: 4
        y: timeline.axisY - 0.5
        width: Math.max(0, contentRow.width - 8)
        height: 1
        color: timeline.axisColor
    }

    Row {
        id: contentRow
        height: timeline.height
        spacing: timeline.columnGap

        Repeater {
            model: timeline.groups

            delegate: Item {
                id: dayColumn

                property var group: modelData
                readonly property real tilesWidth: {
                    var count = dayColumn.group.items.length
                    return Math.max(timeline.tileWidth,
                        count * timeline.tileWidth
                            + Math.max(0, count - 1) * timeline.tileGap)
                }
                readonly property real headerWidth: 18 + dayLabel.implicitWidth
                    + 8 + dayCount.implicitWidth

                width: Math.max(tilesWidth, headerWidth)
                height: timeline.height

                Rectangle {
                    x: 0
                    y: timeline.axisY - 4.5
                    width: 9
                    height: 9
                    radius: 4.5
                    color: dayColumn.group.isToday
                        ? timeline.theme.accent
                        : timeline.theme.surfaceRaised
                    border.width: 1.5
                    border.color: dayColumn.group.isToday
                        ? timeline.theme.accent
                        : Qt.rgba(timeline.theme.accent.r,
                                   timeline.theme.accent.g,
                                   timeline.theme.accent.b, 0.45)
                }

                Text {
                    id: dayLabel
                    x: 18
                    y: 0
                    text: dayColumn.group.label
                    color: dayColumn.group.isToday
                        ? timeline.theme.accentText : timeline.theme.textSecondary
                    font.pixelSize: timeline.theme.fontHomeBody
                    font.bold: dayColumn.group.isToday
                    textFormat: Text.PlainText
                }

                Text {
                    id: dayCount
                    anchors.left: dayLabel.right
                    anchors.leftMargin: 8
                    anchors.baseline: dayLabel.baseline
                    text: dayColumn.group.items.length + " 部"
                    color: timeline.theme.textMuted
                    font.pixelSize: timeline.theme.fontHomeMeta
                    textFormat: Text.PlainText
                }

                Row {
                    x: 0
                    y: timeline.tileTop
                    spacing: timeline.tileGap

                    Repeater {
                        model: dayColumn.group.items

                        delegate: HomePosterTile {
                            width: timeline.tileWidth
                            item: modelData
                            selected: timeline.selectedKey.length > 0
                                && timeline.selectedKey
                                    === (modelData.ref || "")
                            theme: timeline.theme
                            onClicked: timeline.itemSelected(modelData)
                        }
                    }
                }
            }
        }
    }

    WheelHandler {
        acceptedModifiers: Qt.ShiftModifier
        onWheel: function (event) {
            var limit = Math.max(0, timeline.contentWidth - timeline.width)
            timeline.contentX = Math.max(0, Math.min(limit,
                timeline.contentX - event.angleDelta.y))
            event.accepted = true
        }
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls

// 播放器专用浮层：深色表面 + 细描边 + 10px 圆角，不用系统 Menu。
Popup {
    id: popover

    property var theme: null
    property int bodyHeight: 0
    property int popupWidth: 260
    property int maxPopupHeight: 420
    readonly property int scrollThickness: theme ? theme.scrollBarThickness : 10

    default property alias items: column.data
    property alias headerItems: headerColumn.data
    property alias footerItems: footerColumn.data

    signal hoverChanged(bool hovered)

    width: popupWidth
    height: Math.min(bodyHeight + topPadding + bottomPadding, maxPopupHeight)
    padding: 6
    topPadding: 6
    bottomPadding: 6
    modal: false
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

    palette.window: theme ? theme.mediaSurface : "transparent"
    palette.windowText: theme ? theme.mediaText : "transparent"
    palette.base: theme ? theme.mediaSurface : "transparent"
    palette.text: theme ? theme.mediaText : "transparent"
    palette.placeholderText: theme ? theme.mediaTextMuted : "transparent"

    background: Rectangle {
        radius: popover.theme ? popover.theme.mediaRadius : 10
        color: popover.theme ? popover.theme.mediaSurface : "transparent"
        border.width: 1
        border.color: popover.theme ? popover.theme.mediaBorder : "transparent"
    }

    contentItem: Item {
        id: content

        HoverHandler {
            onHoveredChanged: popover.hoverChanged(hovered)
        }

        Column {
            id: headerColumn
            width: parent.width - (popover.scrollVisible ? popover.scrollThickness : 0)
            anchors.top: parent.top
        }

        Flickable {
            id: flick

            anchors.top: headerColumn.bottom
            anchors.bottom: footerColumn.top
            width: parent.width
            contentHeight: column.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            interactive: contentHeight > height

            ScrollBar.vertical: KScrollBar {
                theme: popover.theme
                handleColor: popover.theme ? popover.theme.mediaTextMuted : "transparent"
            }

            Column {
                id: column
                width: flick.width - (popover.scrollVisible ? popover.scrollThickness : 0)
                spacing: 0
            }
        }

        Column {
            id: footerColumn
            width: parent.width - (popover.scrollVisible ? popover.scrollThickness : 0)
            anchors.bottom: parent.bottom
        }
    }

    /// 只有内容真的超出可视高度时才给滚动条留槽，短列表不做无意义的右侧留白。
    readonly property bool scrollVisible: flick.contentHeight > flick.height

    function openAbove(anchor) {
        var origin = anchor.mapToItem(null, 0, 0)
        x = Math.round(origin.x + anchor.width - width)
        y = Math.round(origin.y - height - 8)
        open()
    }

    function ensureRowVisible(index, rowHeight) {
        if (!opened)
            return
        if (flick.height <= 0 || flick.contentHeight <= 0) {
            Qt.callLater(function () { popover.ensureRowVisible(index, rowHeight) })
            return
        }
        var top = index * rowHeight
        var bottom = top + rowHeight
        var maxY = Math.max(0, flick.contentHeight - flick.height)
        if (top < flick.contentY)
            flick.contentY = Math.min(top, maxY)
        else if (bottom > flick.contentY + flick.height)
            flick.contentY = Math.min(bottom - flick.height, maxY)
    }
}

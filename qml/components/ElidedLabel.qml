import QtQuick
import QtQuick.Controls

// 会省略显示的标签：只有实际被截断时，悬停才用提示显示完整内容。
Label {
    id: root

    property string tooltipText: text
    property bool tooltipAlways: false
    readonly property alias hovered: hover.hovered

    HoverHandler {
        id: hover
    }

    ToolTip.visible: hover.hovered && root.enabled
        && (root.tooltipAlways || root.truncated)
    ToolTip.text: root.tooltipText
    ToolTip.delay: 500
}

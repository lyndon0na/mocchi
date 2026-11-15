import QtQuick
import QtQuick.Controls

// 播放器控制条按钮：无边框，悬停出现一层浅色圆角底。
ToolButton {
    id: control

    property var theme: null
    property string iconName: ""
    property bool iconFilled: false
    property int iconSize: 18
    property real iconOpacity: 0.9
    property color iconColor: theme ? theme.mediaText : "transparent"
    property bool selected: false

    implicitWidth: 34
    implicitHeight: 34
    padding: 0
    focusPolicy: Qt.NoFocus

    background: Rectangle {
        radius: control.theme ? control.theme.radiusSmall : 4
        color: !control.enabled ? "transparent"
             : control.down ? (control.theme ? control.theme.mediaPressed : "transparent")
             : control.hovered ? (control.theme ? control.theme.mediaHover : "transparent")
             : control.selected ? (control.theme ? control.theme.mediaSelected : "transparent")
             : "transparent"
    }

    contentItem: Item {
        implicitWidth: control.iconSize
        implicitHeight: control.iconSize

        NavIcon {
            anchors.centerIn: parent
            width: control.iconSize
            height: control.iconSize
            name: control.iconName
            filled: control.iconFilled
            color: control.iconColor
            opacity: control.enabled
                ? (control.selected ? 1 : control.iconOpacity)
                : control.iconOpacity * 0.4
        }
    }
}

import QtQuick
import io.mocchi 1.0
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
    property color hoverColor: theme ? theme.mediaHover : "transparent"
    property color pressedColor: theme ? theme.mediaPressed : "transparent"
    property color selectedColor: theme ? theme.mediaSelected : "transparent"
    property bool selected: false

    implicitWidth: 34
    implicitHeight: 34
    padding: 0
    focusPolicy: Qt.NoFocus

    background: Rectangle {
        radius: control.theme ? control.theme.radiusSmall : 4
        color: {
            if (!control.enabled)
                return "transparent"
            return control.down ? control.pressedColor
                 : control.hovered ? control.hoverColor
                 : control.selected ? control.selectedColor
                 : "transparent"
        }

        Behavior on color {
            ColorAnimation { duration: control.theme ? control.theme.motionFast : 120 }
        }
    }

    contentItem: Item {
        implicitWidth: control.iconSize
        implicitHeight: control.iconSize

        NavIcon {
            anchors.centerIn: parent
            width: control.iconSize
            height: width
            name: control.iconName
            filled: control.iconFilled
            color: control.iconColor
            opacity: control.enabled
                ? (control.selected ? 1 : control.iconOpacity)
                : control.iconOpacity * 0.4
        }
    }
}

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
    /// 主操作（播放 / 暂停）：放大并填充系统高亮色，拉开与辅助按钮的层级。
    property bool prominent: false

    implicitWidth: prominent ? 42 : 34
    implicitHeight: prominent ? 42 : 34
    padding: 0
    focusPolicy: Qt.NoFocus

    background: Rectangle {
        radius: control.prominent ? width / 2 : (control.theme ? control.theme.radiusSmall : 4)
        color: {
            if (!control.enabled)
                return "transparent"
            if (control.prominent && control.theme) {
                return control.down
                    ? Qt.darker(control.theme.accent, 1.16)
                    : (control.hovered
                        ? Qt.lighter(control.theme.accent, 1.08)
                        : control.theme.accent)
            }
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
        implicitWidth: control.prominent ? control.iconSize + 2 : control.iconSize
        implicitHeight: control.prominent ? control.iconSize + 2 : control.iconSize

        NavIcon {
            anchors.centerIn: parent
            width: control.prominent ? control.iconSize + 2 : control.iconSize
            height: width
            name: control.iconName
            filled: control.iconFilled
            color: control.prominent && control.theme
                ? control.theme.accentForeground : control.iconColor
            opacity: control.prominent
                ? (control.enabled ? 1 : 0.4)
                : (control.enabled
                    ? (control.selected ? 1 : control.iconOpacity)
                    : control.iconOpacity * 0.4)
        }
    }
}

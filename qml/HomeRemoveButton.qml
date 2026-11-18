import QtQuick
import QtQuick.Controls

// 首页卡片右上角的悬浮移除按钮：hover 才出现，点一下把条目从首页移除。
// 图标用两条旋转的短矩形画 ✕，不额外引入图标资源。
Button {
    id: control

    property var theme

    implicitWidth: 22
    implicitHeight: 22
    padding: 0
    focusPolicy: Qt.NoFocus
    hoverEnabled: true

    Accessible.name: "从首页移除"
    Accessible.role: Accessible.Button

    ToolTip.visible: hovered
    ToolTip.text: "从首页移除"
    ToolTip.delay: 500

    contentItem: Item {
        Rectangle {
            anchors.centerIn: parent
            width: 10
            height: 1.6
            radius: 0.8
            color: control.theme ? control.theme.textPrimary : control.palette.buttonText
            rotation: 45
            antialiasing: true
        }

        Rectangle {
            anchors.centerIn: parent
            width: 10
            height: 1.6
            radius: 0.8
            color: control.theme ? control.theme.textPrimary : control.palette.buttonText
            rotation: -45
            antialiasing: true
        }
    }

    background: Rectangle {
        radius: width / 2
        color: control.hovered || control.down
            ? (control.theme ? control.theme.hover : "transparent")
            : (control.theme ? Qt.rgba(control.theme.base.r, control.theme.base.g,
                                       control.theme.base.b, 0.82) : "transparent")
        border.width: 1
        border.color: control.theme ? control.theme.hairline : "transparent"
    }
}

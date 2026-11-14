import QtQuick
import QtQuick.Controls

// 扁平按钮：KDE 桌面样式不读取窗口 palette 覆盖，文字颜色必须显式给。
Button {
    id: control

    property var theme

    flat: true

    contentItem: Text {
        text: control.text
        color: control.theme ? control.theme.textPrimary : control.palette.buttonText
        font: control.font
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        opacity: control.enabled ? 1.0 : 0.5
    }
}

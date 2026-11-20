import QtQuick
import QtQuick.Controls

// 扁平按钮：KDE 桌面样式不读取窗口 palette 覆盖，文字颜色必须显式给。
Button {
    id: control

    property var theme

    flat: true

    // 不能沿用 KDE 原生按钮背景：它会在自定义 contentItem 之外再画一遍
    // 按钮文字，叠起来像文字下方多了一根下划线。
    background: Rectangle {
        radius: control.theme ? control.theme.radiusControl : 4
        color: control.down
               ? (control.theme ? control.theme.selected
                                : Qt.rgba(0, 0, 0, 0.14))
               : control.hovered
                 ? (control.theme ? control.theme.hover
                                  : Qt.rgba(0, 0, 0, 0.07))
                 : "transparent"
    }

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

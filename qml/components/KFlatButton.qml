import QtQuick
import QtQuick.Controls

// 扁平按钮：KDE 桌面样式不读取窗口 palette 覆盖，文字颜色必须显式给。
Button {
    id: control

    property var theme
    /// flat：无边框文字按钮；outline：描边按钮；primary：高亮主操作。
    property string variant: "flat"
    property bool compact: false

    flat: true
    implicitHeight: control.compact ? 24 : 32
    leftPadding: control.compact ? 6 : 10
    rightPadding: control.compact ? 6 : 10
    topPadding: 0
    bottomPadding: 0
    hoverEnabled: true

    // 不能沿用 KDE 原生按钮背景：它会在自定义 contentItem 之外再画一遍
    // 按钮文字，叠起来像文字下方多了一根下划线。
    background: Rectangle {
        radius: control.theme ? control.theme.radiusButton : 8
        opacity: control.enabled ? 1.0 : 0.55
        color: {
            if (control.variant === "primary") {
                if (control.down || control.hovered)
                    return control.theme ? Qt.lighter(control.theme.accent, 1.08)
                                         : control.palette.highlight
                return control.theme ? control.theme.accent : control.palette.highlight
            }
            if (control.down)
                return control.theme ? control.theme.selected
                                     : Qt.rgba(0, 0, 0, 0.14)
            if (control.hovered)
                return control.theme ? control.theme.hover
                                     : Qt.rgba(0, 0, 0, 0.07)
            return "transparent"
        }
        border.width: control.variant === "outline" ? 1 : 0
        border.color: control.theme ? control.theme.hairline : control.palette.mid

        Behavior on color {
            ColorAnimation {
                duration: control.theme ? control.theme.motionFast : 120
                easing.type: Easing.OutCubic
            }
        }

        Behavior on border.color {
            ColorAnimation {
                duration: control.theme ? control.theme.motionFast : 120
                easing.type: Easing.OutCubic
            }
        }
    }

    contentItem: ElidedText {
        text: control.text
        color: control.variant === "primary"
            ? (control.theme ? control.theme.accentForeground : control.palette.highlightedText)
            : (control.theme ? control.theme.textPrimary : control.palette.buttonText)
        font: control.font
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        opacity: control.enabled ? 1.0 : 0.5
    }
}

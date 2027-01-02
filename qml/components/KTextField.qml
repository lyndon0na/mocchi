import QtQuick
import QtQuick.Templates as T

// 统一主题的单行输入框：chipSurface 底、hairline 描边、32px 高，聚焦时 accent 描边。
T.TextField {
    id: control

    property var theme

    implicitWidth: 200
    implicitHeight: 32
    leftPadding: 10
    rightPadding: 10
    topPadding: 0
    bottomPadding: 0
    font.pixelSize: theme ? theme.fontBody : 13
    color: theme ? theme.textPrimary : palette.text
    placeholderTextColor: theme ? theme.textMuted : palette.placeholderText
    selectionColor: theme ? theme.accent : palette.highlight
    selectedTextColor: theme ? theme.accentForeground : palette.highlightedText
    selectByMouse: true
    hoverEnabled: true
    verticalAlignment: TextInput.AlignVCenter

    ElidedText {
        id: placeholder

        x: control.leftPadding
        y: control.topPadding
        width: control.width - control.leftPadding - control.rightPadding
        height: control.height - control.topPadding - control.bottomPadding
        text: control.placeholderText
        font: control.font
        color: control.placeholderTextColor
        verticalAlignment: control.verticalAlignment
        visible: !control.length && !control.preeditText
            && (!control.activeFocus || control.horizontalAlignment !== Qt.AlignHCenter)
        elide: Text.ElideRight
    }

    background: Rectangle {
        radius: control.theme ? control.theme.radiusButton : 8
        color: control.theme ? control.theme.chipSurface : control.palette.base
        border.width: 1
        border.color: control.activeFocus
            ? (control.theme
               ? Qt.rgba(control.theme.accent.r, control.theme.accent.g,
                         control.theme.accent.b, 0.55)
               : control.palette.highlight)
            : (control.theme ? control.theme.hairline : control.palette.mid)
        opacity: control.enabled ? 1.0 : 0.55

        Behavior on border.color {
            ColorAnimation {
                duration: control.theme ? control.theme.motionFast : 120
                easing.type: Easing.OutCubic
            }
        }
    }
}

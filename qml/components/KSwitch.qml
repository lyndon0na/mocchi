import QtQuick
import QtQuick.Controls

// 滑动开关：整行可点，左侧文字、右侧圆角轨道 + 圆点滑块。
// 轨道与滑块颜色全部来自 theme（系统 palette 推导），不写死色值。
Switch {
    id: control

    property var theme

    padding: 0
    spacing: 0
    hoverEnabled: true

    implicitHeight: Math.max(30, label.implicitHeight)

    contentItem: ElidedText {
        id: label

        text: control.text
        color: control.theme ? control.theme.textPrimary : control.palette.windowText
        font.pixelSize: control.theme ? control.theme.fontBody : control.font.pixelSize
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        rightPadding: switchTrack.width + (control.theme ? control.theme.gapMd : 12)
        opacity: control.enabled ? 1.0 : 0.5
    }

    indicator: Item {
        id: switchTrack

        x: control.width - width
        y: (control.height - height) / 2
        width: 40
        height: 22

        // 键盘焦点环：只在外圈加一层淡淡的高亮描边。
        Rectangle {
            anchors.fill: parent
            anchors.margins: -3
            radius: height / 2
            color: "transparent"
            border.width: 2
            border.color: control.theme
                ? Qt.rgba(control.theme.accent.r, control.theme.accent.g,
                          control.theme.accent.b, 0.55)
                : control.palette.highlight
            visible: control.visualFocus && control.enabled
        }

        Rectangle {
            id: track

            anchors.fill: parent
            radius: height / 2
            color: control.checked
                ? (control.theme ? control.theme.accent : control.palette.highlight)
                : (control.theme
                   ? (control.hovered ? control.theme.switchTrackHover : control.theme.switchTrack)
                   : control.palette.mid)

            Behavior on color {
                ColorAnimation {
                    duration: control.theme ? control.theme.motionFast : 120
                    easing.type: Easing.OutCubic
                }
            }

            Rectangle {
                id: knob

                width: 16
                height: 16
                radius: height / 2
                y: (parent.height - height) / 2
                x: control.checked ? parent.width - width - 3 : 3
                color: control.checked
                    ? (control.theme ? control.theme.accentForeground : control.palette.highlightedText)
                    : (control.theme ? control.theme.switchKnob : control.palette.base)

                Behavior on color {
                    ColorAnimation {
                        duration: control.theme ? control.theme.motionFast : 120
                        easing.type: Easing.OutCubic
                    }
                }

                Behavior on x {
                    NumberAnimation {
                        duration: control.theme ? control.theme.motionSelection : 140
                        easing.type: Easing.OutCubic
                    }
                }
            }
        }
    }
}

import QtQuick
import QtQuick.Controls

// 图标刷新按钮：空闲时是环形箭头，刷新中整圈旋转。
Button {
    id: control

    property var theme
    property bool busy: false
    property bool succeeded: false
    property string subject: "收藏"

    implicitWidth: 32
    implicitHeight: 32
    padding: 0
    focusPolicy: Qt.NoFocus
    hoverEnabled: true

    Accessible.name: control.busy ? "正在刷新" + control.subject
        : control.succeeded ? control.subject + "已更新"
        : "刷新" + control.subject
    Accessible.role: Accessible.Button

    ToolTip.visible: hovered && enabled
    ToolTip.text: control.busy ? "正在刷新" + control.subject + "…"
        : control.succeeded ? control.subject + "已更新"
        : "刷新" + control.subject
    ToolTip.delay: 700

    contentItem: Item {
        Canvas {
            id: glyph
            anchors.centerIn: parent
            width: 18
            height: 18
            opacity: control.enabled || control.busy ? 1.0 : 0.45

            property color strokeColor: control.theme
                ? control.theme.textPrimary
                : control.palette.buttonText
            property color checkColor: control.theme
                ? control.theme.success
                : control.palette.buttonText
            property bool showCheck: control.succeeded

            onStrokeColorChanged: requestPaint()
            onCheckColorChanged: requestPaint()
            onShowCheckChanged: requestPaint()

            onPaint: {
                var ctx = getContext("2d")
                ctx.clearRect(0, 0, width, height)

                var center = width / 2
                var radius = width * 0.34
                var lineWidth = Math.max(1.4, width * 0.095)
                var start = Math.PI * 0.35
                var end = Math.PI * 1.86

                ctx.strokeStyle = glyph.strokeColor
                ctx.fillStyle = glyph.strokeColor
                ctx.lineWidth = lineWidth
                ctx.lineCap = "round"

                ctx.beginPath()
                ctx.arc(center, center, radius, start, end, false)
                ctx.stroke()

                var cos = Math.cos(end)
                var sin = Math.sin(end)
                var tipX = center + cos * radius - sin * lineWidth * 1.55
                var tipY = center + sin * radius + cos * lineWidth * 1.55
                var backX = center + cos * radius + sin * lineWidth * 1.15
                var backY = center + sin * radius - cos * lineWidth * 1.15

                ctx.beginPath()
                ctx.moveTo(tipX, tipY)
                ctx.lineTo(backX + cos * lineWidth * 1.25, backY + sin * lineWidth * 1.25)
                ctx.lineTo(backX - cos * lineWidth * 1.25, backY - sin * lineWidth * 1.25)
                ctx.closePath()
                ctx.fill()

                if (glyph.showCheck) {
                    ctx.strokeStyle = glyph.checkColor
                    ctx.lineWidth = Math.max(1.6, width * 0.1)
                    ctx.lineCap = "round"
                    ctx.lineJoin = "round"
                    ctx.beginPath()
                    ctx.moveTo(center - radius * 0.44, center + radius * 0.02)
                    ctx.lineTo(center - radius * 0.1, center + radius * 0.36)
                    ctx.lineTo(center + radius * 0.5, center - radius * 0.32)
                    ctx.stroke()
                }
            }

            RotationAnimator on rotation {
                from: 0
                to: 360
                duration: 900
                loops: Animation.Infinite
                running: control.busy && !control.succeeded && glyph.visible
                onRunningChanged: {
                    if (!running)
                        glyph.rotation = 0
                }
            }
        }
    }

    background: Rectangle {
        radius: control.theme ? control.theme.radiusControl : 4
        color: control.hovered || control.down
            ? (control.theme ? control.theme.hover : "transparent")
            : "transparent"
    }
}

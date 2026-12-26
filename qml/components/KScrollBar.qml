import QtQuick
import QtQml
import QtQuick.Templates as T

// 统一的细滚动条：无轨道底色、无左侧分隔线，手柄贴着可滚动区域右/下边缘。
// 用 T.ScrollBar 而不是样式里的 ScrollBar，避免 org.kde.desktop 再画一层
// 原生轨道和分隔线。
T.ScrollBar {
    id: control

    property var theme: null
    property color handleColor: theme ? theme.scrollHandle : palette.mid
    property bool autoHide: true

    readonly property int thickness: theme ? theme.scrollBarThickness : 10
    readonly property int handleThickness: Math.max(4, Math.round(control.thickness / 2))

    // 滚动、拖动或悬停时显示；静止后延迟淡出。始终显示模式不参与自动隐藏。
    readonly property bool engaged: !control.autoHide
        || control.policy === T.ScrollBar.AlwaysOn
        || control.active || control.pressed || control.hovered
    property bool revealed: false

    implicitWidth: control.thickness
    implicitHeight: control.thickness
    padding: 0
    topPadding: 0
    bottomPadding: 0
    leftPadding: 0
    rightPadding: 0
    policy: T.ScrollBar.AsNeeded
    hoverEnabled: true
    opacity: (engaged || revealed) ? 1.0 : 0.0

    Behavior on opacity {
        NumberAnimation {
            duration: control.theme ? control.theme.motionFast : 120
            easing.type: Easing.OutQuad
        }
    }

    onEngagedChanged: {
        if (engaged) {
            hideTimer.stop()
            revealed = true
        } else if (revealed) {
            hideTimer.restart()
        }
    }

    Component.onCompleted: {
        if (engaged)
            revealed = true
        else if (revealed)
            hideTimer.restart()
    }

    Timer {
        id: hideTimer
        interval: 450
        repeat: false

        onTriggered: {
            if (!control.engaged)
                control.revealed = false
        }
    }

    // Flickable 的附加逻辑会直接写 visible，普通绑定会被打断；用 delayed
    // Binding 保住“内容超出才显示”的判断。
    Binding on visible {
        delayed: true
        restoreMode: Binding.RestoreBindingOrValue
        value: control.policy !== T.ScrollBar.AlwaysOff
               && (control.size < 1 || control.policy === T.ScrollBar.AlwaysOn)
    }
    minimumSize: control.orientation === Qt.Vertical
        ? control.thickness / Math.max(1, control.height)
        : control.thickness / Math.max(1, control.width)

    background: Item { }

    contentItem: Item {
        Rectangle {
            id: handle

            width: control.orientation === Qt.Vertical
                ? control.handleThickness : parent.width
            height: control.orientation === Qt.Vertical
                ? parent.height : control.handleThickness
            radius: Math.min(width, height) / 2
            color: control.handleColor
            opacity: control.pressed ? 1.0 : (control.hovered ? 0.9 : 0.45)

            anchors.right: control.orientation === Qt.Vertical ? parent.right : undefined
            anchors.left: control.orientation === Qt.Horizontal ? parent.left : undefined
            anchors.top: control.orientation === Qt.Horizontal ? parent.top : undefined
            anchors.bottom: control.orientation === Qt.Vertical ? parent.bottom : undefined

            Behavior on opacity {
                NumberAnimation {
                    duration: control.theme ? control.theme.motionFast : 120
                    easing.type: Easing.OutQuad
                }
            }
        }
    }
}

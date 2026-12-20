import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 倍速面板：0.5×–3× 滑块，拖动实时预览，松手提交。
Rectangle {
    id: panel

    property var backend: null
    property var theme: null
    property bool open: false
    property int current: 100
    property real popupBottom: 0
    property real rightInset: 0

    signal speedEdited(int percent)
    signal speedCommitted(int percent)
    signal hoverChanged(bool hovered)

    readonly property int speedStep: 5
    readonly property bool adjusting: speedSlider.pressed

    anchors.right: parent.right
    anchors.rightMargin: (theme ? theme.gapLg : 16) + rightInset
    y: popupBottom - height
    width: 300
    height: 106
    radius: theme ? theme.mediaRadius : 10
    color: theme ? theme.mediaSurface : "transparent"
    border.width: 1
    border.color: theme ? theme.mediaBorder : "transparent"
    opacity: open ? 1 : 0
    visible: opacity > 0
    Behavior on opacity { NumberAnimation { duration: theme ? theme.motionFast : 120 } }

    function formatSpeed(percent) {
        return (Math.round(percent) / 100) + "×"
    }

    function setSpeed(percent) {
        percent = Math.max(50, Math.min(300, Math.round(percent)))
        speedSlider.value = percent
        speedEdited(percent)
        speedCommitted(percent)
    }

    onOpenChanged: {
        if (open) {
            speedSlider.value = panel.current
        } else if (panel.backend !== null && panel.backend.hasVideo) {
            speedCommitted(Math.round(speedSlider.value))
        }
    }

    onCurrentChanged: {
        if (!speedSlider.pressed)
            speedSlider.value = panel.current
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton
    }

    HoverHandler {
        onHoveredChanged: panel.hoverChanged(hovered)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: theme ? theme.gapMd : 12
        spacing: theme ? theme.gapSm : 8

        RowLayout {
            Layout.fillWidth: true
            spacing: theme ? theme.gapSm : 8

            Label {
                text: qsTr("播放速度")
                color: panel.theme ? panel.theme.mediaText : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                font.weight: Font.Medium
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                id: resetButton

                visible: panel.current !== 100
                implicitWidth: 46
                implicitHeight: 22
                radius: panel.theme ? panel.theme.radiusSmall : 4
                color: resetMouse.containsMouse && panel.theme
                    ? panel.theme.mediaHover : "transparent"

                Label {
                    anchors.centerIn: parent
                    text: qsTr("回 1×")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                }

                MouseArea {
                    id: resetMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: panel.setSpeed(100)
                }
            }

            Label {
                text: panel.formatSpeed(panel.current)
                color: panel.theme ? panel.theme.mediaText : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                font.weight: Font.Medium
            }
        }

        Slider {
            id: speedSlider

            Layout.fillWidth: true
            Layout.preferredHeight: 26
            from: 50
            to: 300
            stepSize: panel.speedStep
            snapMode: Slider.SnapAlways
            focusPolicy: Qt.NoFocus
            value: 100
            onMoved: panel.speedEdited(Math.round(value))
            onPressedChanged: {
                if (!pressed)
                    panel.speedCommitted(Math.round(value))
            }

            background: Rectangle {
                x: speedSlider.leftPadding
                y: speedSlider.topPadding + speedSlider.availableHeight / 2 - height / 2
                width: speedSlider.availableWidth
                height: 4
                radius: 2
                color: panel.theme
                    ? Qt.rgba(panel.theme.mediaText.r, panel.theme.mediaText.g,
                              panel.theme.mediaText.b, 0.24)
                    : "transparent"

                Rectangle {
                    width: speedSlider.visualPosition * parent.width
                    height: parent.height
                    radius: 2
                    color: panel.theme ? panel.theme.mediaText : "transparent"
                }
            }

            handle: Rectangle {
                x: speedSlider.leftPadding
                   + speedSlider.visualPosition * (speedSlider.availableWidth - width)
                y: speedSlider.topPadding + speedSlider.availableHeight / 2 - height / 2
                width: 14
                height: 14
                radius: 7
                color: panel.theme ? panel.theme.mediaText : "transparent"
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: 14

            Repeater {
                model: [50, 100, 150, 200, 250, 300]

                delegate: Label {
                    required property var modelData

                    text: (modelData / 100) + "×"
                    color: panel.current === modelData
                        ? (panel.theme ? panel.theme.mediaText : "transparent")
                        : (panel.theme ? panel.theme.mediaTextMuted : "transparent")
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                    x: Math.max(0, Math.min(parent.width - width,
                                           (modelData - 50) / 250 * parent.width - width / 2))
                }
            }
        }
    }
}

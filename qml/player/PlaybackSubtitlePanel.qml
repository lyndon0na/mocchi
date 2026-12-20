import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 字幕样式面板：字号 / 位置 / 文字颜色 / 描边粗细 / 描边颜色。
Rectangle {
    id: panel

    property var backend: null
    property var theme: null
    property bool open: false
    property Item anchorItem: null
    property real popupBottom: 0
    property real rightInset: 0

    signal closeRequested()

    readonly property int fontSize: backend ? backend.subFontSize : 55
    readonly property int position: backend ? backend.subPosition : 100
    readonly property string textColor: backend ? backend.subColor : "#FFFFFFFF"
    readonly property int outlineSize: backend ? backend.subOutlineSize : 2
    readonly property string outlineColor: backend ? backend.subOutlineColor : "#FF000000"

    readonly property var textColors: [
        { "color": "#FFFFFFFF", "name": qsTr("白色"), "darkText": true },
        { "color": "#FFFFFF00", "name": qsTr("黄色"), "darkText": true },
        { "color": "#FF00FFFF", "name": qsTr("青色"), "darkText": true },
        { "color": "#FF9BE37F", "name": qsTr("绿色"), "darkText": true },
        { "color": "#FFFF9EC9", "name": qsTr("粉色"), "darkText": true },
        { "color": "#FFFFA94D", "name": qsTr("橙色"), "darkText": true }
    ]
    readonly property var outlineColors: [
        { "color": "#FF000000", "name": qsTr("黑色"), "darkText": false },
        { "color": "#FFFFFFFF", "name": qsTr("白色"), "darkText": true },
        { "color": "#FF404040", "name": qsTr("深灰"), "darkText": false },
        { "color": "#FF1A2A4A", "name": qsTr("深蓝"), "darkText": false },
        { "color": "#FF4A1A1A", "name": qsTr("深红"), "darkText": false }
    ]

    anchors.right: parent.right
    anchors.rightMargin: (theme ? theme.gapLg : 16) + rightInset
    y: popupBottom - height
    width: 320
    height: Math.min(body.implicitHeight + (theme ? theme.gapLg : 16) * 2,
                     Math.max(180, parent.height - (anchorItem ? anchorItem.height : 0)
                              - (theme ? theme.gapLg : 16) * 2))
    radius: theme ? theme.mediaRadius : 10
    color: theme ? theme.mediaSurface : "transparent"
    border.width: 1
    border.color: theme ? theme.mediaBorder : "transparent"
    opacity: open ? 1 : 0
    visible: opacity > 0
    Behavior on opacity { NumberAnimation { duration: theme ? theme.motionFast : 120 } }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton
    }

    Flickable {
        id: flick

        anchors.fill: parent
        anchors.margins: theme ? theme.gapLg : 16
        contentHeight: body.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        ColumnLayout {
            id: body

            width: flick.width
            spacing: theme ? theme.gapMd : 12

            RowLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapSm : 8

                Label {
                    Layout.fillWidth: true
                    text: qsTr("字幕样式")
                    color: panel.theme ? panel.theme.mediaText : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                    font.weight: Font.Medium
                }

                PlayerIconButton {
                    theme: panel.theme
                    iconName: "x"
                    iconSize: 14
                    iconOpacity: 0.85
                    implicitWidth: 26
                    implicitHeight: 26
                    Accessible.name: qsTr("关闭字幕样式")
                    onClicked: panel.closeRequested()
                }
            }

            Rectangle {
                Layout.fillWidth: true
                implicitHeight: 46
                radius: panel.theme ? panel.theme.radiusSmall : 4
                color: panel.theme
                    ? Qt.rgba(panel.theme.videoBackdrop.r, panel.theme.videoBackdrop.g,
                              panel.theme.videoBackdrop.b, 0.2)
                    : "transparent"

                Label {
                    anchors.centerIn: parent
                    text: qsTr("字幕预览")
                    color: panel.textColor
                    font.pixelSize: Math.max(12, Math.min(24, Math.round(panel.fontSize * 0.42)))
                    style: Text.Outline
                    styleColor: panel.outlineColor
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapSm : 8

                Label {
                    Layout.fillWidth: true
                    text: qsTr("字号")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.fontSize
                    from: 16
                    to: 100
                    accessibleName: qsTr("字幕字号")
                    onValueEdited: function (value) {
                        if (panel.backend)
                            panel.backend.setSubtitleFontSize(value)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapSm : 8

                Label {
                    Layout.fillWidth: true
                    text: qsTr("位置")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.position
                    from: 0
                    to: 150
                    accessibleName: qsTr("字幕位置")
                    onValueEdited: function (value) {
                        if (panel.backend)
                            panel.backend.setSubtitlePosition(value)
                    }
                }
            }

            Label {
                Layout.fillWidth: true
                text: qsTr("0 = 贴顶部，100 = 底部默认位置，150 = 更靠下。")
                color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                wrapMode: Text.WordWrap
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapXs : 4

                Label {
                    text: qsTr("文字颜色")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                }

                PlayerSwatchRow {
                    theme: panel.theme
                    colors: panel.textColors
                    current: panel.textColor
                    onColorPicked: function (color) {
                        if (panel.backend)
                            panel.backend.setSubtitleColor(color)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapSm : 8

                Label {
                    Layout.fillWidth: true
                    text: qsTr("描边粗细")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.outlineSize
                    from: 0
                    to: 8
                    accessibleName: qsTr("字幕描边粗细")
                    onValueEdited: function (value) {
                        if (panel.backend)
                            panel.backend.setSubtitleOutlineSize(value)
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: theme ? theme.gapXs : 4

                Label {
                    text: qsTr("描边颜色")
                    color: panel.theme ? panel.theme.mediaTextMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                }

                PlayerSwatchRow {
                    theme: panel.theme
                    colors: panel.outlineColors
                    current: panel.outlineColor
                    onColorPicked: function (color) {
                        if (panel.backend)
                            panel.backend.setSubtitleOutlineColor(color)
                    }
                }
            }
        }
    }
}

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: banner

    property var theme
    property string text: ""
    signal dismissed()

    visible: text.length > 0
    implicitHeight: visible ? 42 : 0
    radius: theme.radiusControl
    color: theme.dangerSurface
    border.color: Qt.rgba(theme.danger.r, theme.danger.g, theme.danger.b, 0.35)

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapMd
        anchors.rightMargin: theme.gapSm
        spacing: theme.gapSm

        ElidedLabel {
            Layout.fillWidth: true
            text: banner.text
            color: theme.danger
            font.pixelSize: theme.fontMeta
            elide: Text.ElideRight
        }

        KFlatButton {
            text: "关闭"
            theme: banner.theme
            onClicked: banner.dismissed()
        }
    }
}

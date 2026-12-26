import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root

    property var theme
    property string title: ""
    property string description: ""

    spacing: 3

    Label {
        Layout.fillWidth: true
        visible: root.title.length > 0
        text: root.title
        color: root.theme ? root.theme.textSecondary : palette.windowText
        font.pixelSize: root.theme ? root.theme.fontBody : 13
        font.bold: true
    }

    Label {
        Layout.fillWidth: true
        text: root.description
        color: root.title.length > 0
            ? (root.theme ? root.theme.textMuted : palette.windowText)
            : (root.theme ? root.theme.textSecondary : palette.windowText)
        font.pixelSize: root.title.length > 0
            ? (root.theme ? root.theme.fontMeta : 12)
            : (root.theme ? root.theme.fontBody : 13)
        wrapMode: Text.Wrap
        lineHeight: 1.3
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root

    property var theme
    property string title: ""
    property string description: ""
    property var options: []
    property var value
    property var hint: function () { return "" }
    signal selected(var value)

    spacing: 7

    Label {
        Layout.fillWidth: true
        text: root.title
        color: root.theme ? root.theme.textPrimary : palette.windowText
        font.pixelSize: root.theme ? root.theme.fontBody : 13
    }

    Label {
        Layout.fillWidth: true
        visible: root.description.length > 0
        text: root.description
        color: root.theme ? root.theme.textMuted : palette.windowText
        font.pixelSize: root.theme ? root.theme.fontMeta : 12
        wrapMode: Text.Wrap
        lineHeight: 1.25
    }

    ChipTabBar {
        Layout.alignment: Qt.AlignLeft
        Layout.topMargin: 2
        theme: root.theme
        options: root.options
        currentValue: root.value
        onSelected: function (value) { root.selected(value) }
    }

    Label {
        Layout.fillWidth: true
        visible: text.length > 0
        text: root.hint(root.value)
        color: root.theme ? root.theme.textMuted : palette.windowText
        font.pixelSize: root.theme ? root.theme.fontMeta : 12
        wrapMode: Text.Wrap
    }
}

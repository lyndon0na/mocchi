import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

RowLayout {
    id: root

    property var theme
    property string title: ""
    property string description: ""
    property var options: []
    property var value
    property string textRole: "label"
    property string valueRole: "value"
    signal selected(var value)

    readonly property int valueIndex: {
        var current = value
        for (var i = 0; i < options.length; ++i) {
            if (options[i][valueRole] === current)
                return i
        }
        return 0
    }

    spacing: 14

    ColumnLayout {
        id: labelColumn
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignVCenter
        spacing: 2

        Label {
            Layout.fillWidth: true
            text: root.title
            color: root.theme ? root.theme.textPrimary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontBody : 13
            wrapMode: Text.Wrap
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
    }

    KComboBox {
        id: box
        Layout.alignment: Qt.AlignVCenter
        Layout.preferredWidth: 164
        theme: root.theme
        model: root.options
        textRole: root.textRole
        valueRole: root.valueRole
        onActivated: root.selected(currentValue)
    }

    Binding {
        target: box
        property: "currentIndex"
        value: root.valueIndex
        restoreMode: Binding.RestoreNone
    }
}

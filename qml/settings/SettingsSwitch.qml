import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var theme
    property string title: ""
    property string description: ""
    property bool checked: false
    property bool switchEnabled: true
    signal toggled(bool value)

    implicitHeight: layout.implicitHeight

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 3

        KSwitch {
            id: control
            Layout.fillWidth: true
            theme: root.theme
            text: root.title
            enabled: root.switchEnabled
            onToggled: root.toggled(checked)
        }

        Binding {
            target: control
            property: "checked"
            value: root.checked
            restoreMode: Binding.RestoreNone
        }

        Label {
            Layout.fillWidth: true
            visible: root.description.length > 0
            text: root.description
            color: root.theme ? root.theme.textMuted : palette.windowText
            opacity: root.switchEnabled ? 1 : 0.55
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }
    }
}

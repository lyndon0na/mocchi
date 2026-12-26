import QtQuick
import io.ani 1.0
import QtQuick.Layouts

ColumnLayout {
    id: root

    property var rows: []
    property var catalog
    property var theme

    spacing: 16

    Repeater {
        model: root.rows

        delegate: SettingsRow {
            required property var modelData

            Layout.fillWidth: true
            rowData: modelData
            catalog: root.catalog
            theme: root.theme
        }
    }
}

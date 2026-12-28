import QtQuick
import io.ani 1.0
import QtQuick.Layouts

ColumnLayout {
    id: root

    property var rows: []
    property int columns: 1
    property var catalog
    property var theme

    readonly property int rowCount: rows ? rows.length : 0
    readonly property int effectiveColumns: {
        if (columns <= 1 || rowCount <= 1)
            return 1
        var minimumCellWidth = 150
        var fit = Math.floor((Math.max(0, root.width) + root.spacing)
                             / (minimumCellWidth + root.spacing))
        return Math.max(1, Math.min(columns, rowCount, fit))
    }
    readonly property real cellWidth: {
        var count = Math.max(1, effectiveColumns)
        return Math.max(0, Math.floor(
            (root.width - (count - 1) * root.spacing) / count))
    }

    spacing: 16

    Item {
        Layout.fillWidth: true
        visible: root.effectiveColumns > 1
        implicitHeight: grid.childrenRect.height

        Grid {
            id: grid
            width: parent.width
            columns: root.effectiveColumns
            spacing: root.spacing

            Repeater {
                model: root.effectiveColumns > 1 ? root.rows : []

                delegate: SettingsRow {
                    required property var modelData

                    width: root.cellWidth
                    rowData: modelData
                    catalog: root.catalog
                    theme: root.theme
                }
            }
        }
    }

    Repeater {
        model: root.effectiveColumns > 1 ? [] : root.rows

        delegate: SettingsRow {
            required property var modelData

            Layout.fillWidth: true
            rowData: modelData
            catalog: root.catalog
            theme: root.theme
        }
    }
}

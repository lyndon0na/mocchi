import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: row

    property var item: ({})
    property var theme

    signal activated(var item)

    implicitHeight: 58
    radius: theme.radiusControl
    color: hover.hovered ? theme.hover : "transparent"

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }

    MouseArea {
        anchors.fill: parent
        onClicked: row.activated(row.item)
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapMd
        anchors.rightMargin: theme.gapMd
        spacing: theme.gapMd

        Label {
            Layout.preferredWidth: 40
            text: row.item.type_label + " " + row.item.number
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
            font.family: "monospace"
            horizontalAlignment: Text.AlignRight
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            Label {
                Layout.fillWidth: true
                text: row.item.title || ""
                color: theme.textPrimary
                font.pixelSize: theme.fontBody
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                visible: text.length > 0
                text: row.item.name && row.item.name !== row.item.title
                    ? row.item.name
                    : ""
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
                elide: Text.ElideRight
            }
        }

        Label {
            text: row.item.airdate || ""
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
        }

        Label {
            text: row.item.duration || ""
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
            Layout.preferredWidth: 64
            horizontalAlignment: Text.AlignRight
        }
    }
}

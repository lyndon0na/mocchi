import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: row

    property var item: ({})
    property var theme
    property bool unaired: false
    property bool markable: false
    property bool watched: false
    property bool pending: false
    property bool locked: false

    signal activated(var item)
    signal watchedToggled(var item, bool watched)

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
        spacing: theme.gapSm
        opacity: row.unaired ? 0.45 : 1

        Item {
            Layout.preferredWidth: 22
            Layout.preferredHeight: 22
            visible: row.markable
            opacity: row.pending ? 0.45 : 1

            Accessible.role: Accessible.CheckBox
            Accessible.name: (row.item.type_label || "") + " " + (row.item.number || "")
                + (row.watched ? "，已看" : "，未看")
                + (row.unaired ? "，未开播" : "")
            Accessible.checkable: true
            Accessible.checked: row.watched
            Accessible.onPressAction: row.watchedToggled(row.item, !row.watched)
            Accessible.onToggleAction: row.watchedToggled(row.item, !row.watched)

            Rectangle {
                anchors.centerIn: parent
                width: 18
                height: 18
                radius: 9
                color: row.watched ? row.theme.accent : "transparent"
                border.width: row.watched ? 0 : 1.5
                border.color: checkHover.hovered ? row.theme.accent : row.theme.hairline

                Label {
                    anchors.centerIn: parent
                    visible: row.watched
                    text: "✓"
                    color: row.theme.accentForeground
                    font.pixelSize: 11
                    font.bold: true
                }
            }

            HoverHandler {
                id: checkHover
                cursorShape: Qt.PointingHandCursor
            }

            ToolTip.visible: checkHover.hovered
            ToolTip.text: row.watched ? "取消已看" : "标记为已看"

            MouseArea {
                anchors.fill: parent
                enabled: !row.pending && !row.locked
                onClicked: row.watchedToggled(row.item, !row.watched)
            }
        }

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

    ToolTip.visible: row.unaired && hover.hovered
    ToolTip.text: "未开播"
}

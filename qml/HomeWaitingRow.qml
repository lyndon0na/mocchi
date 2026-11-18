import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 「等更新」窄行：已追平、下一集还没播的番。
Rectangle {
    id: row

    property var item: ({})
    property var theme

    signal openRequested()

    implicitHeight: 72
    radius: theme.radiusSurface
    color: hover.hovered ? theme.hover : "transparent"

    Accessible.name: (row.item.title || "") + " " + (row.item.status_line || "")
        + " " + (row.item.wait_line || "")
    Accessible.role: Accessible.Button
    Accessible.onPressAction: row.openRequested()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: row.openRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapSm
        anchors.rightMargin: theme.gapSm
        spacing: theme.gapMd

        RoundedImage {
            Layout.preferredWidth: 44
            Layout.preferredHeight: 62
            radius: theme.radiusControl
            backgroundColor: theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            source: row.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            Label {
                Layout.fillWidth: true
                text: row.item.title || ""
                color: row.theme.textPrimary
                font.pixelSize: theme.fontSection
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                text: row.item.status_line || ""
                color: row.theme.textMuted
                font.pixelSize: theme.fontMeta
                elide: Text.ElideRight
            }
        }

        Rectangle {
            visible: (row.item.wait_line || "").length > 0
            Layout.preferredWidth: 1
            Layout.preferredHeight: 18
            color: row.theme.hairline
        }

        Label {
            Layout.preferredWidth: 72
            text: row.item.wait_line || ""
            color: row.theme.textMuted
            font.pixelSize: theme.fontMeta
            horizontalAlignment: Text.AlignRight
        }

    }
}

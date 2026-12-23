import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 「等更新」时间轴里的一条：行高 56，封面 34×48，meta 由首页一次算好。
Rectangle {
    id: row

    property var item: ({})
    property var theme

    signal openRequested()

    implicitHeight: 56
    radius: theme.radiusSurface
    color: hover.hovered ? theme.hover : "transparent"

    Accessible.name: (row.item.title || "") + " " + (row.item.timeline_meta || "")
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
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        anchors.topMargin: 5
        anchors.bottomMargin: 5
        spacing: 12

        RoundedImage {
            Layout.preferredWidth: 34
            Layout.preferredHeight: 48
            radius: 6
            backgroundColor: row.theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: row.theme.nsfwBlur && row.item.nsfw === true
            source: row.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 3

            Text {
                Layout.fillWidth: true
                text: row.item.title || ""
                color: row.theme.textPrimary
                font.pixelSize: row.theme.fontHomeBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            Text {
                Layout.fillWidth: true
                text: row.item.timeline_meta || ""
                color: row.theme.textMuted
                font.pixelSize: row.theme.fontHomeMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }
    }
}

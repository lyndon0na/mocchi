import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 首页底部的折叠入口：无卡片底色，展开后显示对应的明细行。
Rectangle {
    id: row

    property var theme
    property string title: ""
    property int count: 0
    property bool expanded: false

    signal toggled()

    implicitHeight: 42
    radius: theme.radiusSurface
    color: hover.hovered ? theme.hover : "transparent"

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: row.toggled()
    }

    Accessible.name: row.title + " " + row.count
        + (row.expanded ? " 已展开" : " 已折叠")
    Accessible.role: Accessible.Button
    Accessible.onPressAction: row.toggled()

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        spacing: 8

        Text {
            text: row.title
            color: hover.hovered ? row.theme.textPrimary
                                 : row.theme.textSecondary
            font.pixelSize: row.theme.fontHomeBody
            font.bold: true
            textFormat: Text.PlainText
        }

        Rectangle {
            visible: row.count > 0
            implicitWidth: countLabel.implicitWidth + 12
            implicitHeight: 18
            radius: 9
            color: row.theme.chipSurface

            Text {
                id: countLabel
                anchors.centerIn: parent
                text: row.count
                color: row.theme.chipText
                font.pixelSize: row.theme.fontCaption
            }
        }

        Item { Layout.fillWidth: true }

        Text {
            text: "›"
            color: row.theme.textMuted
            font.pixelSize: 17
            rotation: row.expanded ? 90 : 0

            Behavior on rotation {
                NumberAnimation {
                    duration: row.theme.motionFast
                    easing.type: Easing.OutQuad
                }
            }
        }
    }
}

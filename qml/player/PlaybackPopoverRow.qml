import QtQuick
import io.mocchi 1.0
import QtQuick.Controls

// 播放浮层里的一行：主文字 + 悬停淡底 + 选中勾。
Item {
    id: row

    property var theme: null
    property string text: ""
    property string badge: ""
    property int position: 0
    property bool showPosition: false
    property bool selected: false
    property bool interactive: true
    property string trailingIcon: ""
    signal clicked()

    implicitWidth: 100
    implicitHeight: 34

    Rectangle {
        anchors.fill: parent
        anchors.margins: 1
        radius: 6
        color: !row.interactive ? "transparent"
             : mouse.pressed ? (row.theme ? row.theme.mediaPressed : "transparent")
             : row.selected ? (row.theme ? row.theme.mediaSelected : "transparent")
             : rowHover.hovered ? (row.theme ? row.theme.mediaHover : "transparent")
             : "transparent"
    }

    HoverHandler {
        id: rowHover
        enabled: row.interactive
        cursorShape: row.interactive ? Qt.PointingHandCursor : Qt.ArrowCursor
    }

    MouseArea {
        id: mouse

        anchors.fill: parent
        enabled: row.interactive
        onClicked: row.clicked()
    }

    Rectangle {
        id: badgeBox

        visible: row.badge.length > 0
        anchors.left: parent.left
        anchors.leftMargin: 7
        anchors.verticalCenter: parent.verticalCenter
        width: badgeLabel.implicitWidth + 10
        height: 20
        radius: 5
        color: row.selected
            ? (row.theme ? Qt.rgba(row.theme.mediaText.r, row.theme.mediaText.g,
                                   row.theme.mediaText.b, 0.2) : "transparent")
            : (row.theme ? Qt.rgba(row.theme.mediaText.r, row.theme.mediaText.g,
                                   row.theme.mediaText.b, 0.15) : "transparent")

        Label {
            id: badgeLabel
            anchors.centerIn: parent
            text: row.badge
            color: row.theme ? row.theme.mediaText : "transparent"
            font.pixelSize: 11
            font.weight: Font.Medium
        }
    }

    ElidedLabel {
        id: label

        anchors.left: badgeBox.visible ? badgeBox.right : parent.left
        anchors.leftMargin: badgeBox.visible ? 8 : 10
        anchors.right: positionLabel.visible ? positionLabel.left : icon.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        text: row.text
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: row.theme ? row.theme.mediaText : "transparent"
        opacity: row.interactive ? 1 : 0.5
        font.pixelSize: 13
    }

    Label {
        id: positionLabel

        visible: row.showPosition && row.position > 0
        anchors.right: icon.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        text: "#" + row.position
        color: row.theme ? row.theme.mediaText : "transparent"
        opacity: 0.4
        font.pixelSize: 11
    }

    NavIcon {
        id: icon

        visible: row.selected || row.trailingIcon.length > 0
        anchors.right: parent.right
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        width: 16
        height: 16
        name: row.selected ? "check" : row.trailingIcon
        color: row.theme ? row.theme.mediaText : "transparent"
        opacity: row.selected ? 1 : 0.75
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls

// 一行圆形色板：点选颜色，选中项加圈 + 对勾。
Item {
    id: row

    property var theme: null
    property var colors: []
    property string current: ""

    signal colorPicked(string color)

    implicitWidth: swatch.implicitWidth
    implicitHeight: 22

    Row {
        id: swatch
        spacing: 8

        Repeater {
            model: row.colors

            delegate: Rectangle {
                required property var modelData

                readonly property bool selected: row.current.toUpperCase()
                                                 === modelData.color.toUpperCase()

                width: 22
                height: 22
                radius: 11
                color: modelData.color
                border.width: selected ? 2 : 1
                border.color: selected
                    ? (row.theme ? row.theme.mediaText : "transparent")
                    : (row.theme ? Qt.rgba(row.theme.mediaText.r, row.theme.mediaText.g,
                                           row.theme.mediaText.b, 0.27) : "transparent")

                NavIcon {
                    anchors.centerIn: parent
                    width: 12
                    height: 12
                    name: "check"
                    visible: parent.selected
                    color: modelData.darkText ? "#FF000000" : "#FFFFFFFF"
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: row.colorPicked(modelData.color)
                }

                ToolTip.visible: hover.hovered
                ToolTip.text: modelData.name
                HoverHandler { id: hover }
            }
        }
    }
}

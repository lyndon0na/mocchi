import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.mocchi 1.0

Rectangle {
    id: root

    property var theme
    property string title: ""
    property string tag: ""
    property string meta: ""
    property string link: ""
    property bool checked: false
    property bool switchEnabled: true
    signal toggled(bool value)

    implicitHeight: layout.implicitHeight + 14
    radius: theme ? theme.radiusButton : 8
    color: theme ? theme.chipSurface : palette.base
    border.width: 1
    border.color: theme ? theme.hairline : palette.mid

    ColumnLayout {
        id: layout
        x: 6
        y: 7
        width: parent.width - 12
        spacing: 4

        RowLayout {
            Layout.fillWidth: true
            spacing: 3

            Rectangle {
                visible: root.tag.length > 0
                Layout.alignment: Qt.AlignVCenter
                implicitWidth: tagLabel.implicitWidth + 6
                implicitHeight: 18
                radius: 4
                color: root.theme ? root.theme.selected : palette.highlight

                Label {
                    id: tagLabel
                    anchors.centerIn: parent
                    text: root.tag
                    color: root.theme
                        ? root.theme.accentText : palette.highlightedText
                    font.pixelSize: root.theme ? root.theme.fontCaption : 11
                    font.bold: true
                }
            }

            Label {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: root.title
                color: root.theme ? root.theme.textPrimary : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontBody : 13
                font.bold: true
                elide: Text.ElideRight
            }

            KSwitch {
                id: toggle
                Layout.preferredWidth: 40
                Layout.preferredHeight: 22
                Layout.alignment: Qt.AlignVCenter
                theme: root.theme
                text: ""
                enabled: root.switchEnabled
                opacity: root.switchEnabled ? 1.0 : 0.55
                Accessible.name: root.title
                onToggled: root.toggled(checked)
            }
        }

        Binding {
            target: toggle
            property: "checked"
            value: root.checked
            restoreMode: Binding.RestoreNone
        }

        Label {
            Layout.fillWidth: true
            visible: root.meta.length > 0
            text: root.meta
            color: root.theme ? root.theme.textSecondary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontCaption : 11
            elide: Text.ElideRight
        }

        RowLayout {
            Layout.fillWidth: true
            visible: root.link.length > 0
            spacing: 4

            Label {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: root.link
                color: root.theme ? root.theme.textMuted : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontCaption : 11
                font.underline: linkMouse.containsMouse
                elide: Text.ElideMiddle

                MouseArea {
                    id: linkMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor

                    onClicked: {
                        if (root.link.length > 0)
                            Qt.openUrlExternally(root.link)
                    }
                }

                ToolTip.visible: linkMouse.containsMouse
                ToolTip.text: root.link
            }

            KFlatButton {
                compact: true
                text: "打开"
                theme: root.theme
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                enabled: root.link.length > 0
                onClicked: Qt.openUrlExternally(root.link)
            }
        }
    }
}

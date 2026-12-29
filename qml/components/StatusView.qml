import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: statusView

    property var theme
    property string title: ""
    property string detail: ""
    property bool busy: false
    property string actionText: ""
    signal action()

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(statusView.width - 64, 420)
        spacing: statusView.theme.gapMd

        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 40
            Layout.preferredHeight: 40
            running: statusView.busy
            visible: statusView.busy
        }

        Label {
            Layout.fillWidth: true
            text: statusView.title
            visible: text.length > 0
            color: statusView.theme.textPrimary
            font.pixelSize: statusView.theme.fontHeading
            font.bold: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            text: statusView.detail
            visible: text.length > 0
            color: statusView.theme.textMuted
            font.pixelSize: statusView.theme.fontBody
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            lineHeight: 1.45
        }

        KFlatButton {
            Layout.alignment: Qt.AlignHCenter
            theme: statusView.theme
            text: statusView.actionText
            variant: "primary"
            visible: statusView.actionText.length > 0
            onClicked: statusView.action()
        }
    }
}

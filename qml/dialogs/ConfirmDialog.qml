import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var theme
    property string message: ""
    property string detail: ""
    property string confirmText: "确定"
    property string cancelText: "取消"
    property bool actionConfirmed: false

    signal confirmed()
    signal canceled()

    title: "请确认"
    modal: true
    width: 440
    padding: dialog.theme ? dialog.theme.gapLg : 16
    standardButtons: Dialog.NoButton

    function confirm() {
        dialog.actionConfirmed = true
        dialog.close()
        dialog.confirmed()
    }

    onOpened: cancelButton.forceActiveFocus()

    onClosed: {
        if (!dialog.actionConfirmed)
            dialog.canceled()
        dialog.actionConfirmed = false
    }

    background: Rectangle {
        color: dialog.theme ? dialog.theme.surfaceRaised : palette.window
        radius: dialog.theme ? dialog.theme.radiusSurface : 0
        border.color: dialog.theme ? dialog.theme.hairline : palette.mid
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme ? dialog.theme.gapMd : 12

        Label {
            Layout.fillWidth: true
            text: dialog.message
            color: dialog.theme ? dialog.theme.textPrimary : palette.windowText
            font.pixelSize: dialog.theme ? dialog.theme.fontBody : 13
            font.bold: true
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.detail.length > 0
            text: dialog.detail
            color: dialog.theme ? dialog.theme.textMuted : palette.windowText
            font.pixelSize: dialog.theme ? dialog.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: dialog.theme ? dialog.theme.gapSm : 8

            Item { Layout.fillWidth: true }

            KFlatButton {
                id: cancelButton
                theme: dialog.theme
                text: dialog.cancelText
                variant: "outline"
                onClicked: dialog.close()
            }

            KFlatButton {
                theme: dialog.theme
                text: dialog.confirmText
                variant: "primary"
                onClicked: dialog.confirm()
            }
        }
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var backend
    property var theme
    property string contextTitle: ""
    property int contextSubjectId: 0
    property int contextEpisode: 0
    property int contextEpisodeType: 0
    property int contextEpisodeId: 0
    property string contextSubjectTitle: ""
    property string contextEpisodeLabel: ""
    property string contextCover: ""

    signal playRequested()

    title: "磁力播放"
    modal: true
    width: 560
    padding: theme.gapLg
    standardButtons: Dialog.NoButton

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusSurface
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme.gapMd

        Label {
            Layout.fillWidth: true
            text: dialog.backend && dialog.backend.pikpakEnabled
                ? "优先 PikPak 秒传，失败回退 BT。"
                : "通过 BT 播放。"
            color: dialog.theme.textSecondary
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
        }

        TextField {
            id: magnetField
            Layout.fillWidth: true
            placeholderText: "magnet:?xt=urn:btih:…"
            selectByMouse: true
            onAccepted: dialog.start()
        }

        Label {
            Layout.fillWidth: true
            text: dialog.backend && dialog.backend.pikpakEnabled
                ? "PikPak 直链不含外挂字幕；BT 会下载匹配字幕。"
                : "BT 会下载匹配字幕。"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: dialog.theme.gapSm

            Item { Layout.fillWidth: true }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "取消"
                focusPolicy: Qt.NoFocus
                onClicked: dialog.close()
            }

            KFlatButton {
                theme: dialog.theme
                variant: "primary"
                text: "开始播放"
                enabled: magnetField.text.trim().length > 0
                focusPolicy: Qt.NoFocus
                onClicked: dialog.start()
            }
        }
    }

    function start() {
        if (magnetField.text.trim().length === 0)
            return
        if (contextTitle.length > 0)
            backend.openMagnetWithContext(magnetField.text, contextTitle,
                                          contextSubjectId, contextEpisode,
                                          contextEpisodeType, contextSubjectTitle,
                                          contextEpisodeLabel, contextCover,
                                          contextEpisodeId)
        else
            backend.openMagnet(magnetField.text)
        magnetField.clear()
        dialog.close()
        dialog.playRequested()
    }
}

pragma ComponentBehavior: Bound

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var backend
    property var theme
    property var episodes: []

    title: "选择集数"
    modal: true
    width: 560
    height: 560
    padding: theme.gapLg
    standardButtons: Dialog.NoButton
    closePolicy: Popup.NoAutoClose
    visible: dialog.backend ? dialog.backend.btPickerVisible : false

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusSurface
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme.gapMd

        ElidedLabel {
            Layout.fillWidth: true
            text: dialog.backend && dialog.backend.title.length > 0
                ? dialog.backend.title
                : "BT 合集"
            color: dialog.theme.textPrimary
            font.pixelSize: dialog.theme.fontHeading
            font.bold: true
            elide: Text.ElideRight
        }

        Label {
            Layout.fillWidth: true
            text: dialog.backend && dialog.backend.btPickerHint > 0
                ? "已定位第 " + dialog.backend.btPickerHint
                    + " 集，可改选；选择后开始播放。"
                : "仅下载并播放所选一集。"
            color: dialog.theme.textSecondary
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
        }

        ListView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: dialog.episodes.length > 0
            clip: true
            spacing: 2
            model: dialog.episodes

            delegate: Rectangle {
                id: row

                required property var modelData

                readonly property bool recommended: dialog.backend
                    && modelData.episode > 0
                    && modelData.episode === dialog.backend.btPickerHint

                width: ListView.view.width
                implicitHeight: 60
                radius: dialog.theme.radiusControl
                color: row.recommended
                    ? dialog.theme.selected
                    : (hover.hovered ? dialog.theme.hover : "transparent")

                HoverHandler {
                    id: hover
                    cursorShape: Qt.PointingHandCursor
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: dialog.backend.chooseBtFile(row.modelData.index)
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: dialog.theme.gapMd
                    anchors.rightMargin: dialog.theme.gapMd
                    spacing: dialog.theme.gapMd

                    ElidedLabel {
                        Layout.preferredWidth: 96
                        text: row.modelData.episode > 0
                            ? "第 " + row.modelData.episode + " 集"
                            : "未识别集数"
                        color: dialog.theme.textPrimary
                        font.pixelSize: dialog.theme.fontBody
                        font.bold: true
                        elide: Text.ElideRight
                    }

                    ElidedLabel {
                        Layout.fillWidth: true
                        text: row.modelData.name
                        color: dialog.theme.textSecondary
                        font.pixelSize: dialog.theme.fontBody
                        elide: Text.ElideRight
                    }

                    Rectangle {
                        visible: row.recommended
                        implicitWidth: badge.implicitWidth + dialog.theme.gapSm * 2
                        implicitHeight: badge.implicitHeight + dialog.theme.gapXs * 2
                        radius: dialog.theme.radiusControl
                        color: dialog.theme.selected

                        Label {
                            id: badge
                            anchors.centerIn: parent
                            text: "本集"
                            color: dialog.theme.accent
                            font.pixelSize: dialog.theme.fontMeta
                        }
                    }

                    Label {
                        Layout.preferredWidth: 76
                        text: dialog.sizeText(row.modelData.bytes)
                        color: dialog.theme.textMuted
                        font.pixelSize: dialog.theme.fontMeta
                        horizontalAlignment: Text.AlignRight
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: dialog.episodes.length === 0
            text: "正在读取种子文件…"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontBody
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: dialog.theme.gapSm

            Item { Layout.fillWidth: true }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "取消播放"
                focusPolicy: Qt.NoFocus
                onClicked: dialog.backend.stop()
            }
        }
    }

    onVisibleChanged: {
        if (visible)
            refresh()
    }

    Connections {
        target: dialog.backend
        function onChanged() {
            if (dialog.visible)
                dialog.refresh()
        }
    }

    function refresh() {
        try {
            var value = JSON.parse((backend && backend.btPickerJson) || "[]")
            episodes = Array.isArray(value) ? value : []
        } catch (error) {
            episodes = []
        }
    }

    function sizeText(bytes) {
        if (!bytes || bytes <= 0)
            return ""
        var gb = bytes / 1073741824
        if (gb >= 1)
            return gb.toFixed(gb >= 10 ? 1 : 2) + " GB"
        return Math.max(1, Math.round(bytes / 1048576)) + " MB"
    }
}

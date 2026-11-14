import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: card

    property var item: ({})
    property var theme

    signal activated()
    signal removeRequested()

    implicitWidth: 272
    implicitHeight: 96
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.color: hover.hovered ? theme.accent : theme.hairline

    Accessible.name: displayTitle() + " " + displaySubtitle()
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.activated()

    function displayTitle() {
        return (card.item.subject_title && card.item.subject_title.length > 0)
            ? card.item.subject_title
            : (card.item.title || "")
    }

    function displaySubtitle() {
        if (card.item.episode_label && card.item.episode_label.length > 0)
            return card.item.episode_label
        if (card.item.source_kind === "magnet")
            return "磁力播放"
        if (card.item.source_kind === "pikpak")
            return "PikPak 秒传"
        if (card.item.source_kind === "torrent")
            return "BT 片源"
        return "本地视频"
    }

    function clockText(seconds) {
        if (!isFinite(seconds) || seconds < 0)
            seconds = 0
        var total = Math.floor(seconds)
        var h = Math.floor(total / 3600)
        var m = Math.floor((total % 3600) / 60)
        var s = total % 60
        var mm = (m < 10 ? "0" : "") + m
        var ss = (s < 10 ? "0" : "") + s
        return h > 0 ? h + ":" + mm + ":" + ss : mm + ":" + ss
    }

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: card.activated()
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: card.theme.gapMd
        spacing: card.theme.gapMd

        Rectangle {
            Layout.preferredWidth: 54
            Layout.preferredHeight: 72
            radius: card.theme.radiusControl
            color: card.theme.base
            clip: true

            Image {
                id: cover
                anchors.fill: parent
                source: card.item.cover || ""
                asynchronous: true
                cache: true
                fillMode: Image.PreserveAspectCrop
                visible: status === Image.Ready
            }

            Text {
                anchors.centerIn: parent
                visible: !cover.visible
                text: card.displayTitle().charAt(0) || "?"
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontTitle
                font.bold: true
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 2

            Label {
                Layout.fillWidth: true
                text: card.displayTitle()
                color: card.theme.textPrimary
                font.pixelSize: card.theme.fontBody
                font.bold: true
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                visible: text.length > 0
                text: card.displaySubtitle()
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontMeta
                elide: Text.ElideRight
            }

            Item { Layout.fillHeight: true }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 3
                radius: 1.5
                color: card.theme.hairline

                Rectangle {
                    width: parent.width * Math.max(0, Math.min(1, card.item.progress || 0))
                    height: parent.height
                    radius: parent.radius
                    color: card.theme.accent
                }
            }

            Label {
                Layout.fillWidth: true
                text: "看到 " + card.clockText(card.item.position)
                    + " / " + card.clockText(card.item.duration)
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontMeta
                font.family: "monospace"
            }
        }
    }

    KFlatButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: theme.gapXs
        z: 2
        width: 48
        height: 26
        text: "移除"
        font.pixelSize: theme.fontMeta
        theme: card.theme
        visible: hover.hovered
        onClicked: card.removeRequested()
    }
}

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: card

    property var item: ({})
    property var theme

    readonly property bool isUpdate: card.item.kind === "update"
    readonly property bool isContinue: card.item.kind === "continue"
    readonly property bool isBangumi: card.isUpdate || card.isContinue
    readonly property bool hasSubject: (card.item.subject_id || 0) > 0

    signal playRequested()
    signal openDetailRequested()
    signal removeRequested()

    implicitWidth: 320
    implicitHeight: 148
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.color: hover.hovered ? theme.accent : theme.hairline

    Accessible.name: displayTitle() + " " + displaySubtitle() + " " + footerText()
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.playRequested()

    function displayTitle() {
        return (card.item.subject_title && card.item.subject_title.length > 0)
            ? card.item.subject_title
            : (card.item.title || "")
    }

    function displaySubtitle() {
        if (isUpdate) {
            var latest = card.item.latest_aired_number || ""
            var text = latest.length > 0 ? "更新至第 " + latest + " 集" : "有更新"
            if (card.item.unwatched > 0)
                text += " · " + card.item.unwatched + " 集未看"
            return text
        }
        if (isContinue) {
            var left = card.item.unwatched > 0
                ? "还有 " + card.item.unwatched + " 集没看"
                : "已追平"
            return "补看 · " + left
        }
        if (card.item.episode_label && card.item.episode_label.length > 0)
            return card.item.episode_label
        if (card.item.source_kind === "magnet")
            return "磁力播放"
        if (card.item.source_kind === "pikpak")
            return "PikPak 秒传"
        if (card.item.source_kind === "torrent")
            return "BT 资源"
        return "本地视频"
    }

    function footerText() {
        if (card.item.duration > 0)
            return "看到 " + card.clockText(card.item.position)
                + " / " + card.clockText(card.item.duration)
        return ""
    }

    function playLabel() {
        if (card.item.episode > 0)
            return "▶ 继续第 " + Math.round(card.item.episode) + " 集"
        return "▶ 继续播放"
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
        onClicked: {
            if (card.hasSubject)
                card.openDetailRequested()
            else
                card.playRequested()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: theme.gapMd
        spacing: theme.gapXs

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: theme.gapMd

            Rectangle {
                Layout.preferredWidth: 60
                Layout.fillHeight: true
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
                    font.pixelSize: card.theme.fontHeading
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
                    font.pixelSize: card.theme.fontTitle
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: card.displaySubtitle()
                    color: card.isBangumi ? card.theme.accent : card.theme.textMuted
                    font.pixelSize: card.theme.fontBody
                    elide: Text.ElideRight
                }

                Item { Layout.fillHeight: true }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 3
                    visible: card.item.progress > 0
                    radius: 1.5
                    color: card.theme.hairline

                    Rectangle {
                        width: parent.width * Math.max(0, Math.min(1, card.item.progress || 0))
                        height: parent.height
                        radius: parent.radius
                        color: card.theme.accent
                    }
                }
            }
        }

        RowLayout {
            id: footer
            Layout.fillWidth: true
            Layout.preferredHeight: 30
            spacing: theme.gapSm

            Label {
                Layout.fillWidth: true
                text: card.footerText()
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontBody
                elide: Text.ElideRight
            }

            Button {
                id: playButton
                Layout.preferredHeight: 30
                Layout.maximumWidth: 160
                leftPadding: 12
                rightPadding: 12
                topPadding: 0
                bottomPadding: 0
                text: card.playLabel()
                focusPolicy: Qt.NoFocus
                hoverEnabled: true
                Accessible.name: text
                onClicked: card.playRequested()

                contentItem: Text {
                    text: playButton.text
                    color: card.theme.accentForeground
                    font.pixelSize: card.theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                }

                background: Rectangle {
                    radius: height / 2
                    color: playButton.hovered || playButton.down
                        ? Qt.lighter(card.theme.accent, 1.08)
                        : card.theme.accent
                }
            }
        }
    }

    KFlatButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: theme.gapXs
        z: 2
        width: 48
        height: 24
        text: "移除"
        font.pixelSize: theme.fontMeta
        theme: card.theme
        visible: hover.hovered && !card.isBangumi
            && card.item.key && card.item.key.length > 0
        onClicked: card.removeRequested()
    }
}

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 首页待看卡：封面通卡高，标题、状态、进度、操作全部落在同一条文字列上，
// 底部不再有横跨整卡的独立条。
Rectangle {
    id: card

    property var item: ({})
    property var theme

    readonly property bool isUpdate: card.item.kind === "update"
    readonly property bool isContinue: card.item.kind === "continue"
    readonly property bool isBangumi: card.isUpdate || card.isContinue
    readonly property bool hasSubject: (card.item.subject_id || 0) > 0
    // 系列进度优先；没有总集数时退回单集播放位置。
    readonly property real lineProgress: {
        var series = card.item.series_progress || 0
        if (series > 0)
            return Math.max(0, Math.min(1, series))
        return Math.max(0, Math.min(1, card.item.progress || 0))
    }

    signal playRequested()
    signal openDetailRequested()
    signal removeRequested()

    implicitWidth: 320
    implicitHeight: 128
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
        if (card.isBangumi)
            return card.item.status_line || ""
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
        return card.item.footer_line || ""
    }

    function playLabel() {
        if (card.item.episode > 0)
            return "▶ 继续第 " + Math.round(card.item.episode) + " 集"
        return "▶ 继续播放"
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

    RowLayout {
        anchors.fill: parent
        anchors.margins: theme.gapMd
        spacing: theme.gapMd

        Item {
            Layout.preferredWidth: 70
            Layout.fillHeight: true

            Rectangle {
                anchors.fill: parent
                radius: card.theme.radiusControl
                color: card.theme.base
                visible: cover.status !== Image.Ready

                Text {
                    anchors.centerIn: parent
                    text: card.displayTitle().charAt(0) || "?"
                    color: card.theme.textMuted
                    font.pixelSize: card.theme.fontHeading
                }
            }

            RoundedImage {
                id: cover
                anchors.fill: parent
                radius: card.theme.radiusControl
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                source: card.item.cover || ""
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 2

            RowLayout {
                Layout.fillWidth: true
                spacing: theme.gapSm

                Label {
                    Layout.fillWidth: true
                    text: card.displayTitle()
                    color: card.theme.textPrimary
                    font.pixelSize: card.theme.fontTitle
                    elide: Text.ElideRight
                }

                Rectangle {
                    readonly property string label: card.item.badge || ""
                    // 悬浮 ✕ 落在同一角落，hover 时让出位置。
                    visible: label.length > 0 && !hover.hovered
                    implicitWidth: badgeLabel.implicitWidth + card.theme.gapSm
                    implicitHeight: 16
                    radius: 8
                    color: card.theme.selected

                    Text {
                        id: badgeLabel
                        anchors.centerIn: parent
                        text: parent.label
                        color: card.theme.accent
                        font.pixelSize: card.theme.fontCaption
                    }
                }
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

            // 底部一行：进度做成药丸，播放位置直接写在条上；右边是继续按钮。
            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: 28
                spacing: theme.gapSm

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 18
                    Layout.alignment: Qt.AlignVCenter
                    visible: card.lineProgress > 0
                    radius: height / 2
                    color: card.theme.hover

                    // 内缩 2px：药丸两端是圆的，贴着矩形左边缘画填充会在
                    // 圆角外露出一条竖线；起步时给一个最小宽度当圆点。
                    Rectangle {
                        x: 2
                        y: 2
                        height: parent.height - 4
                        width: card.lineProgress > 0
                            ? Math.min(parent.width - 4,
                                       Math.max(8, (parent.width - 4) * card.lineProgress))
                            : 0
                        radius: height / 2
                        color: Qt.rgba(card.theme.accent.r, card.theme.accent.g,
                                       card.theme.accent.b, 0.72)
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.leftMargin: card.theme.gapSm
                        anchors.rightMargin: card.theme.gapSm
                        anchors.verticalCenter: parent.verticalCenter
                        text: card.item.bar_text || ""
                        color: card.theme.textPrimary
                        font.pixelSize: card.theme.fontCaption
                        elide: Text.ElideRight
                    }
                }

                Button {
                    id: playButton
                    Layout.preferredHeight: 28
                    Layout.maximumWidth: 160
                    leftPadding: 10
                    rightPadding: 10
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
    }

    HomeRemoveButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: theme.gapXs
        z: 2
        theme: card.theme
        visible: hover.hovered
            && (card.hasSubject || (card.item.key && card.item.key.length > 0))
        onClicked: card.removeRequested()
    }

}

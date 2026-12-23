import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 首页待看卡：封面 56×76，标题一行，meta 只留集数进度，底部 2px 进度条。
// 播放入口是封面右下角的小角标，不再给每张卡一个实心按钮。
Rectangle {
    id: card

    property var item: ({})
    property var theme

    readonly property bool isBangumi: card.item.kind === "update"
        || card.item.kind === "continue"
    readonly property bool hasSubject: (card.item.subject_id || 0) > 0
    readonly property real lineProgress: {
        var series = card.item.series_progress || 0
        if (series > 0)
            return Math.max(0, Math.min(1, series))
        return Math.max(0, Math.min(1, card.item.progress || 0))
    }

    signal playRequested()
    signal openDetailRequested()
    signal removeRequested()

    implicitHeight: 104
    radius: theme.radiusCard
    color: theme.surfaceRaised
    border.width: 1
    border.color: hover.hovered ? theme.accent : theme.hairline

    Accessible.name: displayTitle() + " " + metaText()
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.playRequested()

    function displayTitle() {
        return (card.item.subject_title && card.item.subject_title.length > 0)
            ? card.item.subject_title
            : (card.item.title || "")
    }

    function metaText() {
        var total = card.item.total_episodes || 0
        if (card.isBangumi && total > 0) {
            var watched = Math.max(0, Math.round(card.item.ep_status || 0))
            var remaining = Math.max(0, Math.round(card.item.unwatched || 0))
            var text = watched + " / " + total + " 集"
            if (remaining > 0)
                text += " · 还差 " + remaining + " 集"
            return text
        }
        return card.item.status_line || card.item.footer_line || ""
    }

    function badgeText() {
        return card.item.badge || ""
    }

    function badgeIsToday() {
        return card.item.badge_today === true
    }

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: card.hasSubject
            ? card.openDetailRequested() : card.playRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 12
        spacing: 12

        Item {
            Layout.preferredWidth: 56
            Layout.preferredHeight: 76

            Rectangle {
                anchors.fill: parent
                radius: card.theme.radiusSurface
                color: card.theme.base
                visible: cover.status !== Image.Ready

                Text {
                    anchors.centerIn: parent
                    text: card.displayTitle().charAt(0) || "?"
                    color: card.theme.textMuted
                    font.pixelSize: card.theme.fontSection
                }
            }

            RoundedImage {
                id: cover
                anchors.fill: parent
                radius: card.theme.radiusSurface
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                blur: card.theme.nsfwBlur && card.item.nsfw === true
                source: card.item.cover || ""
            }

            Rectangle {
                id: playBadge
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 4
                width: 18
                height: 18
                radius: 9
                color: playMouse.containsMouse || hover.hovered
                    ? card.theme.accent : card.theme.coverOverlay

                Text {
                    anchors.centerIn: parent
                    text: "▶"
                    color: card.theme.accentForeground
                    font.pixelSize: 6
                    horizontalAlignment: Text.AlignHCenter
                }

                MouseArea {
                    id: playMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: card.playRequested()
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 5

            Text {
                Layout.fillWidth: true
                text: card.displayTitle()
                color: card.theme.textPrimary
                font.pixelSize: card.theme.fontHomeBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            Text {
                Layout.fillWidth: true
                text: card.metaText()
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontHomeMeta
                elide: Text.ElideRight
            }

            Item { Layout.fillHeight: true }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 2
                    radius: 1
                    color: card.theme.chipSurface
                    visible: card.lineProgress > 0

                    Rectangle {
                        width: Math.max(0, parent.width * card.lineProgress)
                        height: parent.height
                        radius: parent.radius
                        color: Qt.rgba(card.theme.accent.r, card.theme.accent.g,
                                       card.theme.accent.b, 0.72)
                    }
                }

                Rectangle {
                    readonly property string label: card.badgeText()
                    visible: label.length > 0
                    implicitWidth: badgeLabel.implicitWidth + 12
                    implicitHeight: 18
                    radius: 9
                    color: card.badgeIsToday()
                        ? card.theme.successSurface : card.theme.chipSurface

                    Text {
                        id: badgeLabel
                        anchors.centerIn: parent
                        text: parent.label
                        color: card.badgeIsToday()
                            ? card.theme.success : card.theme.chipText
                        font.pixelSize: 11
                    }
                }
            }
        }
    }

    HomeRemoveButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 6
        z: 2
        theme: card.theme
        visible: hover.hovered
            && (card.hasSubject || (card.item.key && card.item.key.length > 0))
        onClicked: card.removeRequested()
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: card

    property var item: ({})
    property var theme
    /// 追番页需要展示观看进度；探索 / 搜索保持干净的海报网格。
    property bool showMeta: false
    /// 封面右上角显示放送状态；区块本身已说明状态或已看完时可关闭。
    property bool showAirStatus: true
    property bool moving: false
    property bool moveBusy: false
    signal clicked()
    signal playRequested()
    signal moveRequested()

    implicitHeight: column.implicitHeight
    Accessible.name: item.title || ""
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.clicked()

    readonly property real watchProgress: {
        var total = card.item.eps || 0
        var watched = card.item.ep_status || 0
        if (total > 0)
            return Math.max(0, Math.min(1, watched / total))
        return 0
    }

    readonly property string progressBadge: {
        if (!card.showMeta || card.item.ep_status === undefined)
            return ""
        var total = card.item.eps || 0
        var watched = card.item.ep_status || 0
        if (watched > 0 && total > 0 && watched >= total)
            return "已看完"
        return ""
    }

    readonly property bool canMoveToWatched: card.item.card_move === true
    readonly property bool waitingUpdate: card.item.card_waiting === true
    readonly property string updateHint: card.item.card_wait_text || ""

    readonly property string playActionLabel: {
        var total = card.item.eps || 0
        var watched = card.item.ep_status || 0
        if (watched <= 0)
            return "开始观看"
        if (total > 0 && watched >= total)
            return "重新观看"
        return "继续观看"
    }

    readonly property string infoText: {
        var parts = []
        var date = String(card.item.date || "")
        if (date.length >= 4 && !isNaN(Number(date.slice(0, 4))))
            parts.push(date.slice(0, 4))
        var platform = String(card.item.platform || "")
        if (platform.length > 0)
            parts.push(platform)
        var total = card.item.eps || 0
        if (total > 1 || (total === 1 && platform.length === 0))
            parts.push(total + " 集")
        return parts.join(" · ")
    }

    FontMetrics {
        id: titleMetrics
        font: titleLabel.font
    }

    HoverHandler {
        id: cardHover
    }

    MouseArea {
        id: mouseArea
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: card.clicked()
    }

    Column {
        id: column
        width: parent.width
        spacing: theme.gapSm

        Item {
            id: coverBlock
            width: parent.width
            height: width * 1.42

            RoundedImage {
                id: coverImage
                anchors.fill: parent
                source: card.item.cover || ""
                radius: card.theme.mediaRadius
                borderWidth: 1
                borderColor: card.theme.hairline
                backgroundColor: card.theme.surfaceRaised
                asynchronous: true
                cache: true
                blur: theme.nsfwBlur && card.item.nsfw === true
                fillMode: Image.PreserveAspectCrop
                opacity: cardHover.hovered ? 0.92 : 1
            }

            Text {
                anchors.centerIn: parent
                visible: coverImage.status !== Image.Ready
                text: (card.item.title || "?").charAt(0)
                color: theme.textMuted
                font.pixelSize: 34
                font.bold: true
            }

            Rectangle {
                visible: (card.item.score || 0) > 0 && !card.showMeta
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: theme.gapSm
                width: scoreLabel.implicitWidth + theme.gapSm * 2
                height: scoreLabel.implicitHeight + theme.gapXs * 2
                radius: theme.radiusControl
                color: theme.scrim

                Label {
                    id: scoreLabel
                    anchors.centerIn: parent
                    text: (card.item.score || 0).toFixed(1)
                    color: theme.textPrimary
                    font.pixelSize: theme.fontMeta
                    font.bold: true
                }
            }

            Rectangle {
                visible: card.progressBadge.length > 0
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.margins: theme.gapSm
                width: progressBadgeLabel.implicitWidth + theme.gapSm * 2
                height: progressBadgeLabel.implicitHeight + theme.gapXs * 2
                radius: theme.radiusControl
                color: Qt.rgba(theme.surfaceRaised.r, theme.surfaceRaised.g,
                               theme.surfaceRaised.b, 0.93)
                border.width: 1
                border.color: theme.hairline

                Label {
                    id: progressBadgeLabel
                    anchors.centerIn: parent
                    text: card.progressBadge
                    color: theme.textSecondary
                    font.pixelSize: theme.fontCaption
                    font.bold: true
                }
            }

            AirStatusBadge {
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: theme.gapSm
                z: 2
                status: card.showAirStatus ? (card.item.air_status || "") : ""
                theme: card.theme
            }

            Rectangle {
                anchors.fill: parent
                radius: card.theme.mediaRadius
                color: "transparent"
                border.width: 2
                border.color: Qt.rgba(card.theme.accent.r, card.theme.accent.g,
                                      card.theme.accent.b, 0.85)
                opacity: cardHover.hovered ? 1 : 0
                Behavior on opacity {
                    NumberAnimation { duration: card.theme.motionFast }
                }
            }

            Rectangle {
                visible: card.showMeta && cardHover.hovered
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                height: 92
                gradient: Gradient {
                    GradientStop {
                        position: 0.0
                        color: Qt.rgba(card.theme.videoBackdrop.r,
                                       card.theme.videoBackdrop.g,
                                       card.theme.videoBackdrop.b, 0)
                    }
                    GradientStop {
                        position: 0.5
                        color: Qt.rgba(card.theme.videoBackdrop.r,
                                       card.theme.videoBackdrop.g,
                                       card.theme.videoBackdrop.b, 0.55)
                    }
                    GradientStop {
                        position: 1.0
                        color: Qt.rgba(card.theme.videoBackdrop.r,
                                       card.theme.videoBackdrop.g,
                                       card.theme.videoBackdrop.b, 0.9)
                    }
                }

                Row {
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.rightMargin: theme.gapSm + 2
                    anchors.bottomMargin: theme.gapSm + 2
                    spacing: theme.gapSm

                    Rectangle {
                        visible: card.waitingUpdate
                        height: 28
                        width: updateHintLabel.implicitWidth + theme.gapMd * 2
                        radius: card.theme.radiusButton
                        color: Qt.rgba(card.theme.surfaceRaised.r,
                                       card.theme.surfaceRaised.g,
                                       card.theme.surfaceRaised.b, 0.93)
                        border.width: 1
                        border.color: card.theme.hairline

                        Text {
                            id: updateHintLabel
                            anchors.centerIn: parent
                            text: card.updateHint || "待更新"
                            color: card.theme.textPrimary
                            font.pixelSize: theme.fontMeta
                            font.bold: true
                        }
                    }

                    Rectangle {
                        visible: card.canMoveToWatched
                        height: 28
                        width: moveRow.implicitWidth + theme.gapMd * 2
                        radius: card.theme.radiusButton
                        color: Qt.rgba(card.theme.surfaceRaised.r,
                                       card.theme.surfaceRaised.g,
                                       card.theme.surfaceRaised.b, 0.93)
                        border.width: 1
                        border.color: Qt.rgba(card.theme.accent.r,
                                              card.theme.accent.g,
                                              card.theme.accent.b,
                                              moveArea.hovered && !card.moveBusy
                                                  ? 0.75 : 0.55)
                        opacity: card.moving ? 0.72 : 1

                        Rectangle {
                            anchors.fill: parent
                            anchors.margins: 1
                            radius: Math.max(0, parent.radius - 1)
                            color: moveArea.hovered && !card.moveBusy
                                ? Qt.rgba(card.theme.accent.r,
                                          card.theme.accent.g,
                                          card.theme.accent.b, 0.26)
                                : card.theme.selected

                            Behavior on color {
                                ColorAnimation { duration: card.theme.motionFast }
                            }
                        }

                        Row {
                            id: moveRow
                            anchors.centerIn: parent
                            spacing: 5

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: card.moving ? "移动中…" : "移至看过"
                                color: card.theme.accentText
                                font.pixelSize: theme.fontMeta
                                font.bold: true
                            }
                        }

                        MouseArea {
                            id: moveArea
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: !card.moveBusy
                            cursorShape: enabled
                                ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: card.moveRequested()
                        }
                    }

                    Rectangle {
                        visible: !card.waitingUpdate && !card.canMoveToWatched
                        height: 28
                        width: primaryRow.implicitWidth + theme.gapMd * 2
                        radius: card.theme.radiusButton
                        color: Qt.rgba(card.theme.surfaceRaised.r,
                                       card.theme.surfaceRaised.g,
                                       card.theme.surfaceRaised.b, 0.93)
                        border.width: 1
                        border.color: Qt.rgba(card.theme.accent.r,
                                              card.theme.accent.g,
                                              card.theme.accent.b,
                                              playArea.hovered ? 0.75 : 0.55)

                        Rectangle {
                            anchors.fill: parent
                            anchors.margins: 1
                            radius: Math.max(0, parent.radius - 1)
                            color: playArea.hovered
                                ? Qt.rgba(card.theme.accent.r,
                                          card.theme.accent.g,
                                          card.theme.accent.b, 0.26)
                                : card.theme.selected

                            Behavior on color {
                                ColorAnimation { duration: card.theme.motionFast }
                            }
                        }

                        Row {
                            id: primaryRow
                            anchors.centerIn: parent
                            spacing: 5

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: "▸"
                                color: card.theme.accentText
                                font.pixelSize: theme.fontBody
                                font.bold: true
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: card.playActionLabel
                                color: card.theme.accentText
                                font.pixelSize: theme.fontMeta
                                font.bold: true
                            }
                        }

                        MouseArea {
                            id: playArea
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: card.playRequested()
                        }
                    }
                }
            }
        }

        ElidedLabel {
            id: titleLabel
            width: parent.width
            text: card.item.title || ""
            color: theme.textPrimary
            font.pixelSize: theme.fontBody
            font.bold: true
            height: card.showMeta
                ? Math.ceil(titleMetrics.height * 2 + 2)
                : implicitHeight
            maximumLineCount: 2
            wrapMode: Text.Wrap
            elide: Text.ElideRight
        }

        ElidedLabel {
            width: parent.width
            visible: !card.showMeta && card.infoText.length > 0
            text: card.infoText
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
            maximumLineCount: 1
            elide: Text.ElideRight
        }

        RowLayout {
            width: parent.width
            visible: card.showMeta
            spacing: theme.gapSm

            ElidedLabel {
                Layout.fillWidth: true
                text: {
                    var total = card.item.eps || 0
                    var watched = card.item.ep_status || 0
                    if (card.item.ep_status === undefined)
                        return total > 0 ? total + " 集" : ""
                    if (watched <= 0)
                        return total > 0 ? "未观看 · " + total + " 集" : "未观看"
                    if (total > 0)
                        return "看到 " + watched + " / " + total + " 集"
                    return "看到 " + watched + " 集"
                }
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
                elide: Text.ElideRight
            }

            Label {
                visible: (card.item.score || 0) > 0
                text: (card.item.score || 0).toFixed(1) + " 分"
                color: theme.textSecondary
                font.pixelSize: theme.fontMeta
                font.bold: true
            }
        }

        Rectangle {
            width: parent.width
            height: 3
            radius: 1.5
            color: theme.chipSurface
            visible: card.showMeta && (card.item.eps || 0) > 0

            Rectangle {
                width: Math.max(0, parent.width * card.watchProgress)
                height: parent.height
                radius: parent.radius
                color: Qt.rgba(card.theme.accent.r, card.theme.accent.g,
                               card.theme.accent.b, 0.72)
            }
        }
    }
}

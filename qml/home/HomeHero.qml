import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 首页主推卡：单行横幅，封面左置，右侧只保留「继续第 N 集」和「详情」。
Rectangle {
    id: hero

    property var item: ({})
    property var theme

    readonly property bool hasSubject: (item.subject_id || 0) > 0
    readonly property real lineProgress: {
        var series = item.series_progress || 0
        if (series > 0)
            return Math.max(0, Math.min(1, series))
        return Math.max(0, Math.min(1, item.progress || 0))
    }

    signal playRequested()
    signal detailRequested()
    signal removeRequested()

    implicitHeight: 120
    radius: theme.radiusCard
    color: theme.surfaceRaised
    border.width: 1
    border.color: hover.hovered ? theme.accent : theme.hairline
    clip: true

    function kindLabel() {
        if (hero.item.kind === "update")
            return "待看更新"
        if (hero.item.kind === "continue")
            return "补看"
        if (hero.hasSubject)
            return "本机进度"
        return "本机播放"
    }

    function progressText() {
        if (hero.item.status_line && hero.item.status_line.length > 0)
            return hero.item.status_line
        return hero.item.footer_line || ""
    }

    function playText() {
        if (hero.item.play_label && hero.item.play_label.length > 0)
            return hero.item.play_label.replace("▶", "").trim()
        if ((hero.item.episode || 0) > 0)
            return "继续第 " + Math.round(hero.item.episode) + " 集"
        return "继续播放"
    }

    HoverHandler {
        id: hover
    }

    Rectangle {
        anchors.fill: parent
        radius: hero.radius
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop {
                position: 0.0
                color: Qt.rgba(hero.theme.accent.r, hero.theme.accent.g,
                               hero.theme.accent.b, 0.13)
            }
            GradientStop {
                position: 0.62
                color: "transparent"
            }
        }
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: hero.hasSubject ? hero.detailRequested() : hero.playRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        anchors.topMargin: 16
        anchors.bottomMargin: 16
        spacing: 16

        RoundedImage {
            Layout.preferredWidth: 64
            Layout.preferredHeight: 86
            radius: hero.theme.radiusSurface
            backgroundColor: hero.theme.base
            borderWidth: 1
            borderColor: hero.theme.hairline
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: hero.theme.nsfwBlur && hero.item.nsfw === true
            source: hero.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 3

            RowLayout {
                spacing: 8

                Rectangle {
                    implicitWidth: kindText.implicitWidth + 14
                    implicitHeight: 20
                    radius: 10
                    color: hero.theme.selected

                    Text {
                        id: kindText
                        anchors.centerIn: parent
                        text: hero.kindLabel()
                        color: hero.theme.accentText
                        font.pixelSize: hero.theme.fontHomeMeta
                    }
                }

                Text {
                    Layout.fillWidth: true
                    text: hero.item.footer_line || ""
                    visible: text.length > 0
                    color: hero.theme.textMuted
                    font.pixelSize: hero.theme.fontHomeMeta
                    elide: Text.ElideRight
                }
            }

            Text {
                Layout.fillWidth: true
                text: hero.item.title || ""
                color: hero.theme.textPrimary
                font.pixelSize: hero.theme.fontHomeHeading
                font.bold: true
                elide: Text.ElideRight
            }

            Text {
                Layout.fillWidth: true
                text: hero.progressText()
                color: hero.theme.textMuted
                font.pixelSize: hero.theme.fontHomeMeta
                elide: Text.ElideRight
            }

            Item { Layout.fillHeight: true }

            Rectangle {
                Layout.fillWidth: true
                Layout.maximumWidth: 320
                Layout.preferredHeight: 4
                radius: 2
                color: hero.theme.chipSurface
                visible: hero.lineProgress > 0

                Rectangle {
                    width: Math.max(0, parent.width * hero.lineProgress)
                    height: parent.height
                    radius: parent.radius
                    color: hero.theme.accent
                }
            }
        }

        RowLayout {
            spacing: 8
            Layout.alignment: Qt.AlignVCenter

            Button {
                id: playButton
                Layout.preferredHeight: 32
                leftPadding: 14
                rightPadding: 14
                topPadding: 0
                bottomPadding: 0
                text: "▶ " + hero.playText()
                focusPolicy: Qt.NoFocus
                hoverEnabled: true
                Accessible.name: text
                onClicked: hero.playRequested()

                contentItem: Text {
                    text: playButton.text
                    color: hero.theme.accentForeground
                    font.pixelSize: hero.theme.fontHomeBody
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }

                background: Rectangle {
                    radius: hero.theme.radiusButton
                    color: playButton.hovered || playButton.down
                        ? Qt.lighter(hero.theme.accent, 1.08)
                        : hero.theme.accent
                }
            }

            Button {
                id: detailButton
                visible: hero.hasSubject
                Layout.preferredHeight: 32
                leftPadding: 14
                rightPadding: 14
                topPadding: 0
                bottomPadding: 0
                text: "详情"
                focusPolicy: Qt.NoFocus
                hoverEnabled: true
                Accessible.name: text
                onClicked: hero.detailRequested()

                contentItem: Text {
                    text: detailButton.text
                    color: hero.theme.textSecondary
                    font.pixelSize: hero.theme.fontHomeBody
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }

                background: Rectangle {
                    radius: hero.theme.radiusButton
                    color: detailButton.hovered || detailButton.down
                        ? hero.theme.hover : "transparent"
                    border.width: 1
                    border.color: hero.theme.hairline
                }
            }
        }
    }

    HomeRemoveButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 6
        z: 3
        theme: hero.theme
        visible: hover.hovered
            && (hero.hasSubject || (hero.item.key && hero.item.key.length > 0))
        onClicked: hero.removeRequested()
    }
}

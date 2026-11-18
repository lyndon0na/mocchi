import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 首页主推卡：最近活动的一条，放大成整行横幅。
// 背景只用 palette 高亮色淡染，不放大封面；`cover` 是 ~200px 的
// common 图，撑到整行宽一定会糊。
Rectangle {
    id: hero

    property var item: ({})
    property var theme

    readonly property bool hasSubject: (item.subject_id || 0) > 0
    readonly property bool playable: (item.key && item.key.length > 0)
        || (item.episode || 0) > 0

    signal playRequested()
    signal detailRequested()
    signal removeRequested()

    implicitHeight: 184
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.width: 1
    border.color: hover.hovered ? theme.accent : theme.hairline
    clip: true

    function kindLabel() {
        if (hero.item.kind === "update")
            return "待看更新"
        if (hero.item.kind === "continue")
            return "补看"
        // 有 Bangumi 条目的本机进度卡：角标不能写成「本机播放」，
        // 否则会和「详情」按钮对不上。
        if (hero.hasSubject)
            return "本机进度"
        return "本机播放"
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
                               hero.theme.accent.b, 0.18)
            }
            GradientStop {
                position: 0.7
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
        anchors.margins: theme.gapLg
        spacing: theme.gapLg

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: theme.gapXs

            RowLayout {
                spacing: theme.gapSm

                Rectangle {
                    implicitWidth: kindText.implicitWidth + theme.gapMd
                    implicitHeight: 20
                    radius: 10
                    color: hero.theme.selected

                    Text {
                        id: kindText
                        anchors.centerIn: parent
                        text: hero.kindLabel()
                        color: hero.theme.accent
                        font.pixelSize: hero.theme.fontCaption
                    }
                }

                Rectangle {
                    readonly property string label: hero.item.badge || ""
                    visible: label.length > 0
                    implicitWidth: badgeText.implicitWidth + theme.gapMd
                    implicitHeight: 20
                    radius: 10
                    color: "transparent"
                    border.width: 1
                    border.color: hero.theme.hairline

                    Text {
                        id: badgeText
                        anchors.centerIn: parent
                        text: parent.label
                        color: hero.theme.textMuted
                        font.pixelSize: hero.theme.fontCaption
                    }
                }
            }

            Label {
                Layout.fillWidth: true
                text: hero.item.title || ""
                color: hero.theme.textPrimary
                font.pixelSize: hero.theme.fontDisplay
                font.bold: true
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                text: hero.item.status_line || ""
                color: hero.theme.accent
                font.pixelSize: hero.theme.fontBody
                elide: Text.ElideRight
            }

            Item { Layout.fillHeight: true }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme.gapSm

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 6
                    radius: 3
                    color: hero.theme.hairline
                    visible: hero.lineProgress() > 0

                    Rectangle {
                        width: parent.width * hero.lineProgress()
                        height: parent.height
                        radius: parent.radius
                        color: hero.theme.accent
                    }
                }

                Label {
                    text: hero.item.footer_line || ""
                    visible: text.length > 0
                    color: hero.theme.textMuted
                    font.pixelSize: hero.theme.fontMeta
                }
            }

            RowLayout {
                spacing: theme.gapSm

                Button {
                    id: playButton
                    Layout.preferredHeight: 34
                    leftPadding: 18
                    rightPadding: 18
                    topPadding: 0
                    bottomPadding: 0
                    text: hero.item.play_label || "▶ 继续播放"
                    focusPolicy: Qt.NoFocus
                    hoverEnabled: true
                    Accessible.name: text
                    onClicked: hero.playRequested()

                    contentItem: Text {
                        text: playButton.text
                        color: hero.theme.accentForeground
                        font.pixelSize: hero.theme.fontBody
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                    }

                    background: Rectangle {
                        radius: height / 2
                        color: playButton.hovered || playButton.down
                            ? Qt.lighter(hero.theme.accent, 1.08)
                            : hero.theme.accent
                    }
                }

                KFlatButton {
                    visible: hero.hasSubject
                    Layout.preferredHeight: 34
                    text: "详情"
                    theme: hero.theme
                    onClicked: hero.detailRequested()
                }

            }
        }

        RoundedImage {
            Layout.preferredWidth: 132
            Layout.fillHeight: true
            radius: theme.radiusControl
            backgroundColor: theme.base
            borderWidth: 1
            borderColor: theme.hairline
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            source: hero.item.cover || ""
        }
    }

    function lineProgress() {
        var series = hero.item.series_progress || 0
        if (series > 0)
            return Math.max(0, Math.min(1, series))
        var single = hero.item.progress || 0
        return Math.max(0, Math.min(1, single))
    }

    HomeRemoveButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: theme.gapSm
        z: 3
        theme: hero.theme
        visible: hover.hovered
            && (hero.hasSubject
                || (hero.item.key && hero.item.key.length > 0))
        onClicked: hero.removeRequested()
    }
}

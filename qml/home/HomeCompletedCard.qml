import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 「继续」页已看完分区卡：封面 56×76，右侧标题、已看进度与「移至看过」按钮。
Rectangle {
    id: card

    property var item: ({})
    property var theme
    property bool moving: false
    property bool moveBusy: false

    readonly property string titleText: {
        if (card.item.title && card.item.title.length > 0)
            return card.item.title
        if (card.item.name_cn && card.item.name_cn.length > 0)
            return card.item.name_cn
        return card.item.name || ""
    }
    readonly property string metaText: {
        var total = card.item.total_episodes || 0
        var watched = Math.max(0, Math.round(card.item.ep_status || 0))
        if (total > 0)
            return "已看 " + watched + " / " + total + " 集 · 已看完"
        return "已看完"
    }

    signal openDetailRequested()
    signal moveRequested()

    implicitHeight: 104
    radius: theme.radiusCard
    color: theme.surfaceRaised
    border.width: 1
    border.color: hover.hovered ? theme.accent : theme.hairline

    Accessible.name: card.titleText + " " + card.metaText
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.openDetailRequested()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: card.openDetailRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 12
        spacing: 12

        RoundedImage {
            Layout.preferredWidth: 56
            Layout.preferredHeight: 76
            radius: card.theme.radiusSurface
            backgroundColor: card.theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: card.theme.nsfwBlur && card.item.nsfw === true
            source: card.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 4

            Text {
                Layout.fillWidth: true
                text: card.titleText
                color: card.theme.textPrimary
                font.pixelSize: card.theme.fontHomeBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            Text {
                Layout.fillWidth: true
                text: card.metaText
                color: card.theme.textMuted
                font.pixelSize: card.theme.fontHomeMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            Item { Layout.fillHeight: true }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Rectangle {
                    implicitWidth: doneLabel.implicitWidth + 14
                    implicitHeight: 20
                    radius: 10
                    color: card.theme.successSurface

                    Text {
                        id: doneLabel
                        anchors.centerIn: parent
                        text: "已看完"
                        color: card.theme.success
                        font.pixelSize: card.theme.fontCaption
                        font.bold: true
                    }
                }

                Item { Layout.fillWidth: true }

                Rectangle {
                    id: moveButton
                    implicitWidth: moveLabel.implicitWidth + 20
                    implicitHeight: 28
                    radius: card.theme.radiusControl
                    color: moveMouse.containsMouse
                        ? card.theme.selected : card.theme.chipSurface
                    border.width: 1
                    border.color: card.theme.accent
                    opacity: card.moveBusy && !card.moving ? 0.5 : 1
                    z: 2

                    Accessible.name: "移至看过"
                    Accessible.role: Accessible.Button

                    Text {
                        id: moveLabel
                        anchors.centerIn: parent
                        text: card.moving ? "移动中…" : "移至看过"
                        color: card.theme.accentText
                        font.pixelSize: card.theme.fontHomeMeta
                        font.bold: true
                    }

                    MouseArea {
                        id: moveMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        enabled: !card.moving && !card.moveBusy
                        cursorShape: Qt.PointingHandCursor
                        onClicked: card.moveRequested()
                    }
                }
            }
        }
    }
}

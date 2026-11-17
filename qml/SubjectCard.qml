import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: card

    property var item: ({})
    property var theme
    /// 追番页需要展示观看进度；探索 / 搜索保持干净的海报网格。
    property bool showMeta: false
    signal clicked()

    implicitHeight: column.implicitHeight
    Accessible.name: item.title || ""
    Accessible.role: Accessible.Button
    Accessible.onPressAction: card.clicked()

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
                fillMode: Image.PreserveAspectCrop
                opacity: mouseArea.containsMouse ? 0.92 : 1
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
                visible: (card.item.score || 0) > 0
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
        }

        Label {
            width: parent.width
            text: card.item.title || ""
            color: theme.textPrimary
            font.pixelSize: theme.fontBody
            font.bold: true
            maximumLineCount: 2
            wrapMode: Text.Wrap
            elide: Text.ElideRight
        }

        Label {
            width: parent.width
            visible: card.showMeta
            text: {
                if (card.item.ep_status !== undefined) {
                    var progress = "看到 " + card.item.ep_status
                    if (card.item.eps > 0)
                        progress += " / " + card.item.eps
                    return progress
                }
                var parts = []
                if (card.item.eps > 0)
                    parts.push(card.item.eps + " 集")
                if (card.item.date)
                    parts.push(card.item.date)
                return parts.join(" · ")
            }
            color: theme.textMuted
            font.pixelSize: theme.fontMeta
            elide: Text.ElideRight
        }
    }

    MouseArea {
        id: mouseArea
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: card.clicked()
    }
}

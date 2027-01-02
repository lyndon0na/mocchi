import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 「本机播放」窄行：本地视频 / 磁力 / 秒传记录，和番剧卡分开列，
// 不再跟追番抢大卡位置。
Rectangle {
    id: row

    property var item: ({})
    property var theme

    signal playRequested()
    signal removeRequested()

    implicitHeight: 56
    radius: theme.radiusSurface
    color: hover.hovered ? theme.hover : "transparent"

    Accessible.name: (row.item.title || "") + " " + (row.item.status_line || "")
        + " " + (row.item.footer_line || "")
    Accessible.role: Accessible.Button
    Accessible.onPressAction: row.playRequested()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: row.playRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapSm
        anchors.rightMargin: theme.gapXs
        spacing: theme.gapMd

        RoundedImage {
            Layout.preferredWidth: 38
            Layout.preferredHeight: 38
            radius: theme.radiusControl
            backgroundColor: theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: row.theme.nsfwBlur && row.item.nsfw === true
            source: row.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            ElidedLabel {
                Layout.fillWidth: true
                text: row.item.title || ""
                color: row.theme.textPrimary
                font.pixelSize: theme.fontBody
                elide: Text.ElideRight
            }

            ElidedLabel {
                Layout.fillWidth: true
                text: {
                    var parts = [row.item.status_line || "", row.item.footer_line || ""]
                    return parts.filter(function (part) {
                        return part.length > 0
                    }).join(" · ")
                }
                color: row.theme.textMuted
                font.pixelSize: theme.fontMeta
                elide: Text.ElideRight
            }
        }

        KFlatButton {
            Layout.preferredHeight: 28
            visible: hover.hovered
            text: "移除"
            font.pixelSize: theme.fontMeta
            theme: row.theme
            onClicked: row.removeRequested()
        }

        Button {
            id: playButton
            Layout.preferredHeight: 28
            leftPadding: 14
            rightPadding: 14
            text: "继续"
            focusPolicy: Qt.NoFocus
            hoverEnabled: true
            Accessible.name: "继续播放 " + (row.item.title || "")
            onClicked: row.playRequested()

            contentItem: Text {
                text: playButton.text
                color: row.theme.accent
                font.pixelSize: row.theme.fontMeta
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }

            background: Rectangle {
                radius: height / 2
                color: playButton.hovered || playButton.down
                    ? row.theme.selected
                    : "transparent"
                border.width: 1
                border.color: row.theme.hairline
            }
        }
    }
}

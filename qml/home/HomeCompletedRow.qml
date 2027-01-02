import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 已看完明细行：无卡片外壳，保留封面、进度和「移至看过」操作。
Rectangle {
    id: row

    property var item: ({})
    property var theme
    property bool moving: false
    property bool moveBusy: false

    readonly property string titleText: {
        if (row.item.title && row.item.title.length > 0)
            return row.item.title
        if (row.item.name_cn && row.item.name_cn.length > 0)
            return row.item.name_cn
        return row.item.name || ""
    }
    readonly property string metaText: {
        var total = row.item.total_episodes || 0
        var watched = Math.max(0, Math.round(row.item.ep_status || 0))
        if (total > 0)
            return watched + " / " + total + " 集"
        return "已看完"
    }

    signal openDetailRequested()
    signal moveRequested()

    implicitHeight: 56
    radius: theme.radiusSurface
    color: hover.hovered ? theme.hover : "transparent"

    Accessible.name: row.titleText + " " + row.metaText
    Accessible.role: Accessible.Button
    Accessible.onPressAction: row.openDetailRequested()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: row.openDetailRequested()
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        anchors.topMargin: 5
        anchors.bottomMargin: 5
        spacing: 12

        RoundedImage {
            Layout.preferredWidth: 34
            Layout.preferredHeight: 48
            radius: 6
            backgroundColor: row.theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: row.theme.nsfwBlur && row.item.nsfw === true
            source: row.item.cover || ""
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 3

            ElidedText {
                Layout.fillWidth: true
                text: row.titleText
                color: row.theme.textPrimary
                font.pixelSize: row.theme.fontHomeBody
                font.bold: true
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            ElidedText {
                Layout.fillWidth: true
                text: row.metaText
                color: row.theme.textMuted
                font.pixelSize: row.theme.fontHomeMeta
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }

        Button {
            id: moveButton
            Layout.preferredHeight: 28
            leftPadding: 12
            rightPadding: 12
            topPadding: 0
            bottomPadding: 0
            text: row.moving ? "移动中…" : "移至看过"
            enabled: !row.moving && !row.moveBusy
            focusPolicy: Qt.NoFocus
            hoverEnabled: true
            opacity: row.moveBusy && !row.moving ? 0.5 : 1
            Accessible.name: "移至看过 " + row.titleText
            onClicked: row.moveRequested()

            contentItem: Text {
                text: moveButton.text
                color: row.theme.accentText
                font.pixelSize: row.theme.fontHomeMeta
                font.bold: true
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }

            background: Rectangle {
                radius: row.theme.radiusControl
                color: moveButton.hovered || moveButton.down
                    ? row.theme.selected : "transparent"
                border.width: 1
                border.color: row.theme.accent
            }
        }
    }
}

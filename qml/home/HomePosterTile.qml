import QtQuick
import io.mocchi 1.0

// 海报架单元：只有封面、标题和 meta，不画卡片底与卡片边框。
Item {
    id: tile

    property var item: ({})
    property var theme
    property bool selected: false
    property bool playable: false
    property bool removable: false

    readonly property real coverHeight: Math.round(width / 0.707)
    readonly property string titleText: item.title || ""
    readonly property string metaText: item.poster_meta || ""
    readonly property string badgeText: item.poster_badge || ""

    signal clicked()
    signal playRequested()
    signal removeRequested()

    implicitHeight: coverHeight + 47

    Accessible.name: titleText + " " + metaText
        + (selected ? " 已选中" : "")
    Accessible.role: Accessible.Button
    Accessible.onPressAction: tile.clicked()

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: tile.clicked()
    }

    Item {
        id: coverBox
        width: parent.width
        height: tile.coverHeight

        Rectangle {
            anchors.fill: parent
            radius: tile.theme.radiusSurface
            color: tile.theme.base

            Text {
                anchors.centerIn: parent
                text: tile.titleText.charAt(0) || "?"
                color: tile.theme.textMuted
                font.pixelSize: tile.theme.fontSection
            }
        }

        RoundedImage {
            id: coverImage
            anchors.fill: parent
            radius: tile.theme.radiusSurface
            borderWidth: tile.selected ? 2 : 1
            borderColor: tile.selected || hover.hovered
                ? tile.theme.accent : tile.theme.hairline
            backgroundColor: tile.theme.base
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            blur: tile.theme.nsfwBlur && tile.item.nsfw === true
            source: tile.item.cover || ""
        }

        Rectangle {
            visible: tile.badgeText.length > 0
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.leftMargin: 7
            anchors.topMargin: 7
            height: 20
            width: badgeLabel.implicitWidth + 16
            radius: 10
            color: Qt.rgba(tile.theme.surface.r, tile.theme.surface.g,
                           tile.theme.surface.b, 0.93)
            border.width: 1
            border.color: tile.theme.hairline

            Text {
                id: badgeLabel
                anchors.centerIn: parent
                text: tile.badgeText
                color: tile.item.poster_badge_today === true
                    ? tile.theme.success : tile.theme.accentText
                font.pixelSize: 10
                font.bold: true
                textFormat: Text.PlainText
            }
        }

        AirStatusBadge {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.leftMargin: 7
            anchors.topMargin: 7
            z: 2
            status: tile.badgeText.length === 0
                ? (tile.item.air_status || "") : ""
            theme: tile.theme
        }

        Rectangle {
            id: playButton

            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.rightMargin: 7
            anchors.bottomMargin: 7
            z: 3
            width: 30
            height: 30
            radius: 15
            visible: tile.playable && hover.hovered
            color: Qt.rgba(tile.theme.videoBackdrop.r,
                           tile.theme.videoBackdrop.g,
                           tile.theme.videoBackdrop.b, 0.72)
            border.width: 1
            border.color: Qt.rgba(1, 1, 1, 0.2)

            Accessible.name: "播放 " + tile.titleText
            Accessible.role: Accessible.Button
            Accessible.onPressAction: tile.playRequested()

            Text {
                anchors.centerIn: parent
                anchors.horizontalCenterOffset: 1
                text: "▶"
                color: tile.theme.videoText
                font.pixelSize: 12
                textFormat: Text.PlainText
            }

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: tile.playRequested()
            }
        }

        Rectangle {
            id: removeButton

            anchors.top: parent.top
            anchors.right: parent.right
            anchors.topMargin: 7
            anchors.rightMargin: 7
            z: 3
            width: 24
            height: 24
            radius: 12
            visible: tile.removable && hover.hovered
            color: Qt.rgba(tile.theme.surface.r, tile.theme.surface.g,
                           tile.theme.surface.b, 0.93)
            border.width: 1
            border.color: tile.theme.hairline

            Accessible.name: "移除记录 " + tile.titleText
            Accessible.role: Accessible.Button
            Accessible.onPressAction: tile.removeRequested()

            Text {
                anchors.centerIn: parent
                text: "×"
                color: tile.theme.textPrimary
                font.pixelSize: 15
                textFormat: Text.PlainText
            }

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: tile.removeRequested()
            }
        }
    }

    ElidedText {
        id: titleLabel
        anchors.top: coverBox.bottom
        anchors.topMargin: 7
        width: parent.width
        text: tile.titleText
        color: tile.selected || hover.hovered
            ? tile.theme.accentText : tile.theme.textPrimary
        font.pixelSize: tile.theme.fontBody
        font.bold: true
        textFormat: Text.PlainText
        elide: Text.ElideRight
        maximumLineCount: 1
    }

    ElidedText {
        anchors.top: titleLabel.bottom
        anchors.topMargin: 1
        width: parent.width
        text: tile.metaText
        color: tile.theme.textMuted
        font.pixelSize: tile.theme.fontHomeMeta
        textFormat: Text.PlainText
        elide: Text.ElideRight
        maximumLineCount: 1
    }
}

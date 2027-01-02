import QtQuick
import io.mocchi 1.0
import QtQuick.Controls

Rectangle {
    id: tile

    property var item: ({})
    property var theme
    property bool watched: false
    property bool current: false
    property bool unaired: false
    property bool markable: false
    property bool pending: false
    property bool locked: false
    property real progress: 0
    // 没有分集缩略图的条目回退为只显示文字的小格子。
    property bool compact: false

    signal activated(var item)
    signal watchedToggled(var item, bool watched)
    signal menuRequested(var item, var anchor)

    readonly property real imageHeight: Math.round(width * 9 / 16)
    readonly property bool hovered: hover.hovered

    implicitHeight: compact ? 58 : imageHeight + 48
    radius: theme.radiusControl
    color: current ? theme.selected
        : (hovered ? theme.hover
           : (theme.tileSurface ? theme.tileSurface : theme.surfaceRaised))
    opacity: unaired ? 0.45 : 1

    Accessible.role: Accessible.Button
    Accessible.name: (item.type_label || "") + " " + (item.number || "")
        + (watched ? "，已看" : "，未看") + (unaired ? "，未开播" : "")
    Accessible.description: markable ? "回车播放；右键可标记已看" : "回车播放"
    Accessible.onPressAction: tile.activated(tile.item)

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: function (mouse) {
            if (mouse.button === Qt.RightButton)
                tile.menuRequested(tile.item, tile)
            else
                tile.activated(tile.item)
        }
    }

    // 缩略图。没有图或还在加载时显示集号占位，避免大片空白。
    RoundedImage {
        id: picture
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: tile.imageHeight
        radius: tile.theme.radiusControl
        borderWidth: 0
        backgroundColor: tile.theme.tileSurface ? tile.theme.tileSurface : tile.theme.surfaceRaised
        source: tile.item.thumbnail || ""
        asynchronous: true
        cache: true
        fillMode: Image.PreserveAspectCrop
        visible: !tile.compact
    }

    Text {
        anchors.centerIn: picture
        visible: !tile.compact && picture.status !== Image.Ready
        text: tile.item.number !== undefined ? tile.item.number : "?"
        color: tile.theme.textMuted
        font.pixelSize: Math.max(18, Math.round(tile.width * 0.12))
        font.bold: true
        font.family: "monospace"
    }

    Rectangle {
        anchors.fill: picture
        radius: tile.theme.radiusControl
        color: tile.current ? Qt.rgba(tile.theme.accent.r, tile.theme.accent.g,
                                      tile.theme.accent.b, 0.14)
            : (tile.hovered ? Qt.rgba(tile.theme.accent.r, tile.theme.accent.g,
                                      tile.theme.accent.b, 0.08) : "transparent")
        visible: !tile.compact
    }

    // 边框画在图片之上，悬停/当前状态才不会被缩略图盖住。
    Rectangle {
        anchors.fill: parent
        radius: tile.radius
        color: "transparent"
        border.width: 1
        border.color: tile.current || tile.hovered
            ? tile.theme.accent : tile.theme.hairline
    }

    Text {
        id: numberText
        x: 12
        y: tile.compact ? 8 : tile.imageHeight + 6
        text: tile.item.number !== undefined ? tile.item.number : ""
        color: tile.watched ? tile.theme.textMuted : tile.theme.textPrimary
        font.pixelSize: 15
        font.bold: true
        font.family: "monospace"
    }

    ElidedText {
        id: titleText
        x: 12
        y: tile.compact ? 31 : tile.imageHeight + 25
        width: tile.width - 44
        text: tile.item.title || tile.item.name || ""
        color: tile.watched ? tile.theme.textMuted : tile.theme.textSecondary
        font.pixelSize: 11
        elide: Text.ElideRight
    }

    Rectangle {
        anchors.right: parent.right
        anchors.rightMargin: tile.compact ? 9 : 8
        anchors.top: parent.top
        anchors.topMargin: tile.compact ? 9 : 8
        width: tile.compact ? 16 : 20
        height: width
        radius: width / 2
        color: tile.watched ? tile.theme.accent
            : (tile.compact ? "transparent" : tile.theme.scrim)
        border.width: tile.watched ? 0 : 1.5
        border.color: dotHover.hovered ? tile.theme.accent : tile.theme.hairline
        opacity: !tile.markable ? 0
            : (tile.watched ? (tile.compact ? 0.7 : 0.85) : (tile.compact ? 1 : 0.9))

        Text {
            anchors.centerIn: parent
            visible: tile.watched
            text: "✓"
            color: tile.theme.accentForeground
            font.pixelSize: tile.compact ? 10 : 11
            font.bold: true
        }

        HoverHandler {
            id: dotHover
            cursorShape: Qt.PointingHandCursor
        }

        ToolTip.visible: dotHover.hovered && tile.markable
        ToolTip.text: tile.watched ? "取消已看" : "标记为已看"

        MouseArea {
            anchors.fill: parent
            enabled: tile.markable && !tile.locked && !tile.pending
            onClicked: tile.watchedToggled(tile.item, !tile.watched)
        }
    }

    Rectangle {
        anchors.left: parent.left
        anchors.leftMargin: 10
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 5
        width: parent.width - 20
        height: 2
        radius: 1
        visible: tile.current && tile.progress > 0
        color: Qt.rgba(tile.theme.accent.r, tile.theme.accent.g, tile.theme.accent.b, 0.32)

        Rectangle {
            width: parent.width * Math.max(0, Math.min(1, tile.progress))
            height: parent.height
            radius: 1
            color: tile.theme.accent
        }
    }

    ToolTip.visible: hovered && tile.unaired
        && !(titleText.hovered && titleText.truncated)
    ToolTip.text: "未开播"
}

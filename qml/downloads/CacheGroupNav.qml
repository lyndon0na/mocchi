import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 下载页左侧的番剧入口：封面、集数/大小和做种状态。
Rectangle {
    id: nav

    property var item: null
    property var theme
    property bool selected: false

    signal clicked()

    function formatBytes(value) {
        if (!isFinite(value) || value <= 0)
            return "0 B"
        var units = ["B", "KiB", "MiB", "GiB", "TiB"]
        var amount = value
        var unit = 0
        while (amount >= 1024 && unit < units.length - 1) {
            amount /= 1024
            unit += 1
        }
        var digits = unit === 0 ? 0 : (amount >= 10 ? 0 : 1)
        return amount.toFixed(digits) + " " + units[unit]
    }

    function formatSpeed(value) {
        return nav.formatBytes(value) + "/s"
    }

    function entries() {
        return nav.item && nav.item.items ? nav.item.items : []
    }

    function seedingCount() {
        var count = 0
        var list = nav.entries()
        for (var i = 0; i < list.length; ++i) {
            if (list[i].seeding)
                count += 1
        }
        return count
    }

    function verifyingCount() {
        var count = 0
        var list = nav.entries()
        for (var i = 0; i < list.length; ++i) {
            if (list[i].verifying)
                count += 1
        }
        return count
    }

    function incompleteCount() {
        var count = 0
        var list = nav.entries()
        for (var i = 0; i < list.length; ++i) {
            if (!list[i].complete)
                count += 1
        }
        return count
    }

    function uploadSpeed() {
        var speed = 0
        var list = nav.entries()
        for (var i = 0; i < list.length; ++i) {
            if (list[i].seeding)
                speed += list[i].upload_bytes_per_second || 0
        }
        return speed
    }

    function statusText() {
        var verifying = nav.verifyingCount()
        var seeding = nav.seedingCount()
        var incomplete = nav.incompleteCount()
        if (verifying > 0)
            return "校验中 " + verifying
        if (seeding > 0) {
            var text = "做种中 " + seeding
            var speed = nav.uploadSpeed()
            if (speed > 0)
                text += " · ↑ " + nav.formatSpeed(speed)
            return text
        }
        if (incomplete > 0)
            return "未完成 " + incomplete
        return ""
    }

    function statusColor() {
        if (nav.verifyingCount() > 0)
            return nav.theme.accentText
        if (nav.seedingCount() > 0)
            return nav.theme.success
        if (nav.incompleteCount() > 0)
            return nav.theme.textSecondary
        return nav.theme.textMuted
    }

    width: parent ? parent.width : 0
    implicitHeight: 64
    radius: nav.theme ? nav.theme.radiusControl : 4
    color: nav.selected
           ? nav.theme.selected
           : (hover.hovered ? nav.theme.hover : "transparent")
    border.width: nav.selected ? 1 : 0
    border.color: nav.selected ? nav.theme.accent : "transparent"

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }

    MouseArea {
        id: pointer
        anchors.fill: parent
        onClicked: nav.clicked()
    }

    Behavior on color {
        ColorAnimation {
            duration: nav.theme ? nav.theme.motionFast : 120
            easing.type: Easing.OutQuad
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 6
        spacing: nav.theme.gapSm

        RoundedImage {
            Layout.preferredWidth: 38
            Layout.preferredHeight: 50
            source: nav.item ? nav.item.cover : ""
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            radius: nav.theme.radiusSmall
            backgroundColor: nav.theme.surface
            borderColor: nav.theme.hairline
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1

            ElidedLabel {
                Layout.fillWidth: true
                text: nav.item && nav.item.title ? nav.item.title : "未命名番剧"
                color: nav.theme.textPrimary
                font.pixelSize: nav.theme.fontBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            ElidedLabel {
                Layout.fillWidth: true
                text: nav.item
                      ? nav.entries().length + " 集 · "
                        + nav.formatBytes(nav.item.total_bytes)
                      : ""
                color: nav.theme.textMuted
                font.pixelSize: nav.theme.fontMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            ElidedLabel {
                Layout.fillWidth: true
                text: nav.statusText()
                visible: text.length > 0
                color: nav.statusColor()
                font.pixelSize: nav.theme.fontCaption
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }
    }
}

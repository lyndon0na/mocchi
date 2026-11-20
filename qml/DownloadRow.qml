import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: row

    property var item: null
    property var theme
    property var downloads

    signal playRequested(string id)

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
        return value > 0 ? formatBytes(value) + "/s" : ""
    }

    function progress() {
        if (!item)
            return 0
        if (!item.total_bytes)
            return item.progress ? item.progress : 0
        return Math.max(0, Math.min(1, item.bytes / item.total_bytes))
    }

    function displayTitle() {
        if (!item)
            return ""
        return item.title.length > 0 ? item.title
                                     : (item.file_name.length > 0 ? item.file_name : "未命名资源")
    }

    function subtitleText() {
        if (!item)
            return ""
        var parts = []
        if (item.subject_title && item.subject_title !== item.title)
            parts.push(item.subject_title)
        if (item.episode_label)
            parts.push(item.episode_label)
        if (item.file_name && item.file_name !== item.title)
            parts.push(item.file_name)
        return parts.join(" · ")
    }

    function statusText() {
        if (!item)
            return ""
        switch (item.status) {
        case "preparing":
            return item.note.length > 0 ? item.note : "正在获取种子信息…"
        case "downloading":
            if (item.total_bytes <= 0)
                return item.note.length > 0 ? item.note : "正在准备下载…"
            var parts = [Math.round(progress() * 100) + "%"]
            if (item.bytes_per_second > 0)
                parts.push(formatSpeed(item.bytes_per_second))
            if (item.total_bytes > 0)
                parts.push(formatBytes(item.bytes) + " / " + formatBytes(item.total_bytes))
            return parts.join(" · ")
        case "complete":
            return "已完成 · " + formatBytes(item.total_bytes)
        case "cancelled":
            return item.note.length > 0 ? item.note : "已取消，可继续"
        case "interrupted":
            return item.error.length > 0 ? item.error : "已中断，可继续"
        case "failed":
            return item.error.length > 0 ? item.error : "下载失败"
        default:
            return item.status
        }
    }

    function isActive() {
        return item && (item.status === "preparing" || item.status === "downloading")
    }

    width: parent ? parent.width : 0
    implicitHeight: rowContent.implicitHeight + theme.gapMd * 2
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.width: 1
    border.color: theme.hairline

    RowLayout {
        id: rowContent
        anchors.fill: parent
        anchors.margins: row.theme.gapMd
        spacing: row.theme.gapMd

        RoundedImage {
            Layout.preferredWidth: 54
            Layout.preferredHeight: 72
            Layout.alignment: Qt.AlignTop
            source: row.item ? row.item.cover : ""
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            radius: row.theme.radiusSmall
            backgroundColor: row.theme.surface
            borderColor: row.theme.hairline
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            spacing: 4

            Label {
                Layout.fillWidth: true
                text: row.displayTitle()
                color: row.theme.textPrimary
                font.pixelSize: row.theme.fontBody
                font.bold: true
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            Label {
                Layout.fillWidth: true
                text: row.subtitleText()
                visible: text.length > 0
                color: row.theme.textMuted
                font.pixelSize: row.theme.fontMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            ProgressBar {
                id: itemProgress
                Layout.fillWidth: true
                Layout.preferredHeight: 4
                Layout.topMargin: 2
                visible: row.isActive()
                from: 0
                to: 1
                value: row.progress()

                background: Rectangle {
                    implicitHeight: 4
                    radius: height / 2
                    color: row.theme.surface
                }

                contentItem: Item {
                    Rectangle {
                        width: parent.width * itemProgress.visualPosition
                        height: parent.height
                        radius: height / 2
                        color: row.theme.accent
                    }
                }
            }

            Label {
                Layout.fillWidth: true
                text: row.statusText()
                color: row.item && row.item.status === "failed"
                       ? row.theme.accent : row.theme.textSecondary
                font.pixelSize: row.theme.fontMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }

        ColumnLayout {
            Layout.preferredWidth: 88
            Layout.alignment: Qt.AlignVCenter
            spacing: 2

            KFlatButton {
                Layout.fillWidth: true
                theme: row.theme
                text: row.isActive() ? "取消" : "播放"
                onClicked: {
                    if (row.isActive())
                        row.downloads.cancel(row.item.id)
                    else
                        row.playRequested(row.item.id)
                }
            }

            KFlatButton {
                Layout.fillWidth: true
                theme: row.theme
                visible: row.item && !row.isActive()
                      && (row.item.status === "failed"
                          || row.item.status === "interrupted"
                          || row.item.status === "cancelled")
                text: "继续"
                onClicked: row.downloads.resume(row.item.id)
            }

            KFlatButton {
                Layout.fillWidth: true
                theme: row.theme
                visible: row.item && !row.isActive()
                text: "删除"
                onClicked: row.downloads.remove(row.item.id, true)
            }
        }
    }
}

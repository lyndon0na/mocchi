import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: row

    property var item: null
    property var theme
    property var downloads
    property var groups: []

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
        return formatBytes(value) + "/s"
    }

    function peerText(peers, leechers) {
        var connected = peers || 0
        var downloading = leechers || 0
        if (downloading > 0)
            return downloading + " 个下载者"
        if (connected > 0)
            return connected + " 个 peer"
        return "等待 peer"
    }

    function seedDiagnostics(item) {
        var parts = []
        if (item.listen_port > 0)
            parts.push("端口 " + item.listen_port)
        if (item.tracker_count > 0)
            parts.push(item.tracker_count + " 个 tracker")
        else
            parts.push("无 tracker")
        if (!item.dht_enabled)
            parts.push("DHT 关闭")
        else if (item.dht_nodes > 0)
            parts.push("DHT " + item.dht_nodes + " 节点")
        else
            parts.push("DHT 连接中")
        return parts.join(" · ")
    }

    function progress() {
        if (!item)
            return 0
        if (!item.total_bytes)
            return item.progress ? item.progress : 0
        return Math.max(0, Math.min(1, item.bytes / item.total_bytes))
    }

    function baseName(text) {
        var value = (text || "").toString()
        var slash = Math.max(value.lastIndexOf("/"), value.lastIndexOf("\\"))
        if (slash >= 0)
            value = value.slice(slash + 1)
        return value.replace(/\.[A-Za-z0-9]{2,4}$/, "")
    }

    // 从种子 / 文件名里去掉字幕组、画质标签和集数，只留下番剧名，
    // 用于把没有 Bangumi 上下文的下载关联到同一部番的缓存分组。
    function normalizedRelease(text) {
        var name = baseName(text)
        name = name.replace(/^\s*\[[^\]]*\]\s*/, "")
        name = name.replace(/\[[^\]]*\]/g, " ")
        name = name.replace(/第\s*\d+(?:\.\d+)?\s*[集话話]/g, " ")
        name = name.replace(/[._\s-]+s\d{1,2}e\d{1,4}(?:v\d)?/ig, " ")
        name = name.replace(/[._]+/g, " ")
        name = name.replace(/\s+/g, " ").trim()
        name = name.replace(/[\s._-]+(?:e|ep|episode)?\s*\d{1,4}(?:v\d)?$/i, "")
        name = name.replace(/\s+/g, " ").trim()
        name = name.replace(/(?:[\s._-]+(?:hevc|avc|x26[45]|h26[45]|10bit|8bit|aac|flac|webrip|web-dl|bdrip|bluray|1080p|720p|2160p|4k))+$/i, "")
        return name.replace(/\s+/g, " ").trim()
    }

    function seriesKey(text) {
        var name = normalizedRelease(text)
        return name.toLowerCase()
    }

    function cleanReleaseTitle(text) {
        var name = normalizedRelease(text)
        return name.replace(/[\s\-–—:：·]+$/g, "")
    }

    function looksLikeReleaseName(text) {
        if (!text)
            return false
        return /[\[\]]/.test(text)
               || /\.(mkv|mp4|webm|avi|mov|ts|m2ts|m4v)$/i.test(text)
               || /(?:hevc|avc|x26[45]|1080p|720p|2160p|webrip|bdrip|aac|flac|chs|cht)/i.test(text)
    }

    function groupForItem() {
        if (!item || !groups || groups.length === 0)
            return null
        var key = seriesKey(item.file_name || item.subject_title || item.title)
        if (key.length < 2)
            return null
        var fallback = null
        for (var i = 0; i < groups.length; ++i) {
            var group = groups[i]
            var entries = group && group.items ? group.items : []
            for (var j = 0; j < entries.length; ++j) {
                if (seriesKey(entries[j].file_name || entries[j].title) !== key)
                    continue
                if (group.subject_id > 0)
                    return group
                if (!fallback)
                    fallback = group
                break
            }
        }
        return fallback
    }

    function episodeLabel() {
        if (!item)
            return ""
        if (item.episode_label && item.episode_label.length > 0)
            return item.episode_label
        if (item.episode >= 1)
            return "第 " + Math.round(item.episode) + " 集"
        return ""
    }

    function displaySubjectTitle() {
        if (!item)
            return ""
        var group = groupForItem()
        if (group && group.title && group.title.length > 0
                && !looksLikeReleaseName(group.title))
            return group.title
        var subject = item.subject_title || ""
        if (subject.length > 0 && !looksLikeReleaseName(subject)
                && subject !== baseName(item.file_name))
            return subject
        var cleaned = cleanReleaseTitle(item.title || item.file_name || subject)
        return cleaned.length > 0 ? cleaned : subject
    }

    function displayCover() {
        if (!item)
            return ""
        var group = groupForItem()
        if (group && group.cover && group.cover.length > 0)
            return group.cover
        return item.cover || ""
    }

    function displayTitle() {
        var subject = displaySubjectTitle()
        return subject.length > 0 ? subject : "未命名资源"
    }

    function subtitleText() {
        if (!item)
            return ""
        var parts = []
        if (item.file_name && item.file_name !== displaySubjectTitle())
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
        case "verifying":
            return item.note.length > 0 ? item.note : "校验中…"
        case "seeding":
            return "做种中 · " + peerText(item.peers, item.leechers)
                    + " · ↑ " + formatSpeed(item.upload_bytes_per_second)
        case "complete":
            return "已完成 · " + formatBytes(item.total_bytes)
        case "paused":
            return item.note.length > 0 ? item.note : "已暂停"
        case "cancelled":
            return item.note.length > 0 ? item.note : "已取消"
        case "interrupted":
            return item.error.length > 0 ? item.error : "已中断"
        case "failed":
            return item.error.length > 0 ? item.error : "下载失败"
        default:
            return item.status
        }
    }

    function isActive() {
        return item && (item.status === "preparing" || item.status === "downloading"
                        || item.status === "verifying" || item.status === "seeding")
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
            source: row.displayCover()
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

            RowLayout {
                Layout.fillWidth: true
                spacing: 6

                Rectangle {
                    visible: row.episodeLabel().length > 0
                    implicitWidth: episodeChip.implicitWidth + 10
                    implicitHeight: episodeChip.implicitHeight + 2
                    radius: row.theme.radiusSmall
                    color: row.theme.selected

                    Label {
                        id: episodeChip
                        anchors.centerIn: parent
                        text: row.episodeLabel()
                        color: row.theme.textSecondary
                        font.pixelSize: row.theme.fontCaption
                        font.bold: true
                    }
                }

                Label {
                    Layout.fillWidth: true
                    text: row.displayTitle()
                    color: row.theme.textPrimary
                    font.pixelSize: row.theme.fontBody
                    font.bold: true
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }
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

                HoverHandler {
                    id: statusHover
                }

                ToolTip.text: row.item && row.item.status === "seeding"
                              ? row.seedDiagnostics(row.item) : ""
                ToolTip.delay: 650
                ToolTip.visible: statusHover.hovered
                                 && row.item !== null
                                 && row.item !== undefined
                                 && row.item.status === "seeding"
            }
        }

        RowLayout {
            Layout.alignment: Qt.AlignVCenter
            spacing: row.theme.gapSm

            KFlatButton {
                Layout.preferredWidth: 54
                theme: row.theme
                text: "播放"
                onClicked: row.playRequested(row.item.id)
            }

            KFlatButton {
                Layout.preferredWidth: 54
                theme: row.theme
                enabled: row.item !== null && !row.isActive()
                         && (row.item.status === "paused"
                             || row.item.status === "failed"
                             || row.item.status === "interrupted"
                             || row.item.status === "cancelled")
                visible: enabled
                text: "继续"
                onClicked: row.downloads.resume(row.item.id)
            }

            KFlatButton {
                Layout.preferredWidth: row.item
                                      && (row.item.status === "seeding"
                                          || row.item.status === "verifying") ? 72 : 54
                theme: row.theme
                visible: row.isActive()
                text: row.item
                      && (row.item.status === "seeding"
                          || row.item.status === "verifying") ? "停止做种" : "取消"
                onClicked: row.downloads.cancel(row.item.id)
            }

            KFlatButton {
                Layout.preferredWidth: 54
                theme: row.theme
                visible: row.item !== null && !row.isActive()
                text: "删除"
                onClicked: row.downloads.remove(row.item.id, true)
            }
        }
    }
}

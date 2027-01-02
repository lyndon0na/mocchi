import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 继续页开放预览：不套卡片外壳，大封面在左，右侧是标题、进度、
// 简介和操作；固定展示主推条目，点下方海报直接播放或打开详情。
Item {
    id: hero

    property var item: ({})
    property var detail: null
    property var theme

    readonly property bool hasItem: item !== null && item !== undefined
        && ((item.subject_id || 0) > 0 || (item.title || "").length > 0)
    readonly property bool hasSubject: (item.subject_id || 0) > 0
    readonly property bool hasRemove: hasSubject
        ? item.kind !== "completed" : ((item.key || "").length > 0)
    readonly property bool canPlay: {
        if (!hasItem)
            return false
        if (item.kind === "waiting" || item.kind === "timeline"
                || item.kind === "completed")
            return false
        if (item.kind === "history")
            return true
        if ((item.key || "").length > 0 || (item.episode_id || 0) > 0)
            return true
        return (item.episode || 0) > 0
    }
    readonly property string coverSource: detail && detail.cover
        && detail.cover.length > 0 ? detail.cover : (item.cover || "")
    readonly property string titleText: detail && detail.title
        && detail.title.length > 0 ? detail.title : (item.title || "")
    readonly property string primaryText: canPlay
        ? "▶ " + hero.playText() : "查看详情"
    readonly property string summaryText: detail && detail.summary
        ? String(detail.summary).trim() : ""
    readonly property real lineProgress: hero.buildProgress()
    readonly property var tagItems: hero.buildTags()
    readonly property string metaText: hero.buildMeta()
    readonly property real coverWidth: width >= 880 ? 202 : 170
    readonly property real coverHeight: width >= 880 ? 286 : 240
    readonly property real infoGap: width >= 880 ? 26 : 18

    signal playRequested()
    signal detailRequested()
    signal removeRequested()

    implicitHeight: Math.max(coverHeight, infoColumn.implicitHeight)

    function clamp01(value) {
        if (!isFinite(value))
            return 0
        return Math.max(0, Math.min(1, value))
    }

    function playText() {
        if (hero.item.play_label && hero.item.play_label.length > 0)
            return String(hero.item.play_label).replace("▶", "").trim()
        if ((hero.item.episode || 0) > 0)
            return "继续第 " + Math.round(hero.item.episode) + " 集"
        return "继续播放"
    }

    function buildMeta() {
        if (!hasItem)
            return ""
        var parts = []
        var kind = item.kind || ""
        if (kind === "waiting" || kind === "timeline") {
            if (item.day_label)
                parts.push(item.day_label)
            if (item.wait_time)
                parts.push(item.wait_time)
            if (item.wait_line)
                parts.push(item.wait_line)
            if (item.status_line)
                parts.push(item.status_line)
        } else if (kind === "history") {
            if (item.footer_line)
                parts.push(item.footer_line)
            if (item.status_line)
                parts.push(item.status_line)
        } else if ((item.footer_line || "").length > 0) {
            parts.push(item.footer_line)
            if (item.episode_label)
                parts.push(item.episode_label)
            var total = item.total_episodes
                || (detail ? detail.total_episodes : 0) || 0
            if (total > 0)
                parts.push("全 " + total + " 集")
        } else if (kind === "continue") {
            if (item.status_line)
                parts.push(item.status_line)
        } else {
            if (item.episode_label)
                parts.push(item.episode_label)
            if (item.status_line)
                parts.push(item.status_line)
        }
        var score = detail && detail.score ? detail.score : 0
        if (score > 0)
            parts.push(score.toFixed(1) + " 分")
        return parts.join(" · ")
    }

    function buildProgress() {
        if (!hasItem)
            return 0
        var kind = item.kind || ""
        if ((kind === "update" || kind === "history")
                && (item.progress || 0) > 0)
            return clamp01(item.progress)
        if ((item.series_progress || 0) > 0)
            return clamp01(item.series_progress)
        var total = item.total_episodes
            || (detail ? detail.total_episodes : 0) || 0
        if (total > 0)
            return clamp01((item.ep_status || 0) / total)
        return 0
    }

    function seasonLabel(dateText) {
        var match = /^(\d{4})-(\d{2})/.exec(String(dateText || ""))
        if (!match)
            return ""
        var month = Number(match[2])
        if (!(month >= 1 && month <= 12))
            return ""
        var season = month <= 3 ? "冬"
            : month <= 6 ? "春" : month <= 9 ? "夏" : "秋"
        return match[1] + " " + season
    }

    function buildTags() {
        if (!detail)
            return []
        var result = []
        var meta = Array.isArray(detail.meta_tags) ? detail.meta_tags : []
        var platform = detail.platform || ""
        var region = /^(日本|中国|中国大陆|美国|韩国|日本动画)$/
        for (var i = 0; i < meta.length; i++) {
            var tag = String(meta[i] || "").trim()
            if (tag.length === 0 || tag === platform
                    || region.test(tag) || /^\d{4}/.test(tag))
                continue
            if (result.indexOf(tag) < 0)
                result.push(tag)
        }
        var season = seasonLabel(detail.date)
        if (season.length > 0 && result.indexOf(season) < 0)
            result.push(season)
        if (platform.length > 0 && result.indexOf(platform) < 0)
            result.push(platform)
        if (result.length === 0 && Array.isArray(detail.tags)) {
            for (var j = 0; j < detail.tags.length && result.length < 5; j++) {
                var fallback = String(detail.tags[j] || "").trim()
                if (fallback.length > 0 && result.indexOf(fallback) < 0)
                    result.push(fallback)
            }
        }
        return result.slice(0, 6)
    }

    HoverHandler {
        id: hover
    }

    RowLayout {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        spacing: hero.infoGap

        Item {
            Layout.preferredWidth: hero.coverWidth
            Layout.preferredHeight: hero.coverHeight
            Layout.alignment: Qt.AlignTop

            Rectangle {
                anchors.fill: parent
                radius: hero.theme.mediaRadius
                color: hero.theme.base
                border.width: 1
                border.color: hero.theme.hairline

                Text {
                    anchors.centerIn: parent
                    text: hero.titleText.charAt(0) || "?"
                    color: hero.theme.textMuted
                    font.pixelSize: hero.theme.fontHeading
                }
            }

            RoundedImage {
                anchors.fill: parent
                radius: hero.theme.mediaRadius
                borderWidth: 1
                borderColor: hero.theme.coverBorder
                backgroundColor: hero.theme.base
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                blur: hero.theme.nsfwBlur
                    && (hero.detail ? hero.detail.nsfw === true
                                    : hero.item.nsfw === true)
                source: hero.coverSource
            }
        }

        ColumnLayout {
            id: infoColumn
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            spacing: 0

            ElidedText {
                Layout.fillWidth: true
                text: hero.titleText
                color: hero.theme.textPrimary
                font.pixelSize: hero.theme.fontHomeTitle
                font.bold: true
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
            }

            Text {
                Layout.fillWidth: true
                Layout.topMargin: 8
                visible: text.length > 0
                text: hero.metaText
                color: hero.theme.textMuted
                font.pixelSize: hero.theme.fontHomeBody
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
            }

            Flow {
                Layout.fillWidth: true
                Layout.topMargin: 10
                Layout.preferredHeight: childrenRect.height
                visible: hero.tagItems.length > 0
                spacing: 6

                Repeater {
                    model: hero.tagItems

                    delegate: Rectangle {
                        height: 22
                        width: tagText.implicitWidth + 18
                        radius: 11
                        color: hero.theme.chipSurface

                        Text {
                            id: tagText
                            anchors.centerIn: parent
                            text: modelData
                            color: hero.theme.chipText
                            font.pixelSize: hero.theme.fontCaption
                            textFormat: Text.PlainText
                        }
                    }
                }
            }

            Item {
                Layout.fillWidth: true
                Layout.topMargin: 11
                Layout.preferredHeight: summaryLabel.implicitHeight
                visible: hero.summaryText.length > 0

                Text {
                    id: summaryLabel
                    width: parent.width
                    text: hero.summaryText
                    color: hero.theme.textSecondary
                    font.pixelSize: hero.theme.fontBody
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    maximumLineCount: 3
                    elide: Text.ElideRight
                }
            }

            Item {
                Layout.fillWidth: true
                Layout.topMargin: 16
                Layout.preferredHeight: 4
                visible: hero.lineProgress > 0

                Rectangle {
                    width: parent.width
                    height: 4
                    radius: 2
                    color: hero.theme.chipSurface

                    Rectangle {
                        width: Math.max(0, parent.width * hero.lineProgress)
                        height: parent.height
                        radius: parent.radius
                        color: hero.theme.accent
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 17
                spacing: 10

                KFlatButton {
                    Layout.preferredHeight: 40
                    leftPadding: 20
                    rightPadding: 20
                    text: hero.primaryText
                    variant: "primary"
                    theme: hero.theme
                    font.pixelSize: hero.theme.fontHomeBody
                    font.bold: true
                    Accessible.name: text
                    onClicked: hero.canPlay ? hero.playRequested()
                                            : hero.detailRequested()
                }

                KFlatButton {
                    visible: hero.canPlay && hero.hasSubject
                    Layout.preferredHeight: 40
                    leftPadding: 20
                    rightPadding: 20
                    text: "详情"
                    variant: "outline"
                    theme: hero.theme
                    font.pixelSize: hero.theme.fontHomeBody
                    Accessible.name: text
                    onClicked: hero.detailRequested()
                }

                Item { Layout.fillWidth: true }
            }
        }
    }

    HomeRemoveButton {
        anchors.top: parent.top
        anchors.right: parent.right
        z: 3
        theme: hero.theme
        visible: hover.hovered && hero.hasRemove
        onClicked: hero.removeRequested()
    }
}

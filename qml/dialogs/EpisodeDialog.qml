pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts

Dialog {
    id: dialog

    property var source
    property var backend
    property var theme
    property int subjectId: 0
    property string subjectTitle: ""
    property string subjectCover: ""
    property int episodeNumber: 0
    property int sourceEpisode: 0
    property string episodeLabel: ""
    property int episodeType: 0
    property int episodeId: 0
    property var titles: []
    property var releases: []
    property bool searchOnOpen: true

    signal playRequested()

    readonly property string playTitle: subjectTitle.length > 0
        ? subjectTitle + (episodeLabel.length > 0 ? " · " + episodeLabel : "")
        : episodeLabel

    title: "选择资源"
    modal: true
    width: 720
    height: 600
    padding: theme.gapLg
    standardButtons: Dialog.NoButton

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusSurface
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme.gapMd

        Label {
            Layout.fillWidth: true
            text: dialog.playTitle
            color: dialog.theme.textPrimary
            font.pixelSize: dialog.theme.fontHeading
            font.bold: true
            elide: Text.ElideRight
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.episodeType !== 0
            text: "自动搜源目前只支持本篇；SP / OP / ED 请用本地文件或粘贴磁力。"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
        }

        RowLayout {
            Layout.fillWidth: true
            visible: dialog.episodeType === 0
            spacing: dialog.theme.gapSm

            Button {
                text: "自动播放最佳"
                highlighted: true
                enabled: dialog.releases.length > 0
                    && dialog.source
                    && !dialog.source.busy
                onClicked: dialog.autoPlay()
            }

            Label {
                Layout.fillWidth: true
                text: dialog.backend && dialog.backend.pikpakEnabled
                    ? "按现有排序选一条；先查 PikPak 缓存，启动失败最多自动换一条"
                    : "按现有排序选一条；PikPak 已关闭，直接通过 BT 播放"
                color: dialog.theme.textMuted
                font.pixelSize: dialog.theme.fontMeta
                elide: Text.ElideRight
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: dialog.episodeType === 0
            spacing: dialog.theme.gapSm

            Label {
                text: dialog.source
                    ? (dialog.source.busy ? "正在搜索资源…" : dialog.source.status)
                    : ""
                color: dialog.theme.textMuted
                font.pixelSize: dialog.theme.fontMeta
                elide: Text.ElideRight
                Layout.fillWidth: true
            }

            BusyIndicator {
                Layout.preferredWidth: 24
                Layout.preferredHeight: 24
                running: dialog.source ? dialog.source.busy : false
                visible: running
            }

            Button {
                text: "重新搜索"
                enabled: dialog.source && !dialog.source.busy
                focusPolicy: Qt.NoFocus
                onClicked: dialog.search()
            }
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.source && dialog.source.note.length > 0
            text: dialog.source ? dialog.source.note : ""
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: dialog.source && dialog.source.error.length > 0
            color: dialog.theme.dangerSurface
            radius: dialog.theme.radiusControl

            Label {
                anchors.fill: parent
                anchors.margins: dialog.theme.gapMd
                text: dialog.source ? dialog.source.error : ""
                color: dialog.theme.danger
                font.pixelSize: dialog.theme.fontBody
                wrapMode: Text.Wrap
                verticalAlignment: Text.AlignVCenter
            }
        }

        ListView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: dialog.episodeType === 0
                && dialog.source
                && !dialog.source.busy
                && dialog.source.error.length === 0
                && dialog.releases.length > 0
            clip: true
            spacing: 2
            model: dialog.releases

            delegate: Rectangle {
                id: row

                required property var modelData

                width: ListView.view.width
                implicitHeight: 72
                radius: dialog.theme.radiusControl
                color: hover.hovered ? dialog.theme.hover : "transparent"

                HoverHandler {
                    id: hover
                    cursorShape: Qt.PointingHandCursor
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: dialog.play(row.modelData)
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: dialog.theme.gapMd
                    anchors.rightMargin: dialog.theme.gapMd
                    spacing: dialog.theme.gapMd

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: dialog.theme.gapSm

                            Label {
                                text: row.modelData.group || "未知字幕组"
                                color: dialog.theme.textPrimary
                                font.pixelSize: dialog.theme.fontBody
                                font.bold: true
                                elide: Text.ElideRight
                            }

                            Label {
                                text: [
                                    row.modelData.resolution,
                                    dialog.subtitleLabel(row.modelData.subtitle),
                                    row.modelData.episode_key.indexOf("-") >= 0
                                        ? "合集 " + row.modelData.episode_key
                                        : ""
                                ].filter(function (item) { return item && item.length > 0 }).join(" · ")
                                color: dialog.theme.textMuted
                                font.pixelSize: dialog.theme.fontMeta
                                elide: Text.ElideRight
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: row.modelData.title
                            color: dialog.theme.textSecondary
                            font.pixelSize: dialog.theme.fontMeta
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            text: [
                                row.modelData.languages.join("/"),
                                row.modelData.format,
                                dialog.formatSize(row.modelData.file_size),
                                row.modelData.source,
                                row.modelData.published_at
                            ].filter(function (item) { return item && item.length > 0 }).join(" · ")
                            color: dialog.theme.textMuted
                            font.pixelSize: dialog.theme.fontMeta
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        text: "播放"
                        color: dialog.theme.accent
                        font.pixelSize: dialog.theme.fontBody
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: dialog.episodeType === 0
                && dialog.source
                && !dialog.source.busy
                && dialog.source.error.length === 0
                && dialog.releases.length === 0
            text: dialog.source && dialog.source.note.length > 0
                ? dialog.source.note
                : "没有找到本集资源。可以换一个字幕组标题重试，或直接粘贴磁力。"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: dialog.theme.gapSm

            Button {
                text: "本地文件…"
                focusPolicy: Qt.NoFocus
                onClicked: fileDialog.open()
            }

            Button {
                text: "粘贴磁力…"
                focusPolicy: Qt.NoFocus
                onClicked: btDialog.open()
            }

            Item { Layout.fillWidth: true }

            Button {
                text: "关闭"
                focusPolicy: Qt.NoFocus
                onClicked: dialog.close()
            }
        }
    }

    FileDialog {
        id: fileDialog
        title: "选择本集视频"
        nameFilters: [
            "视频文件 (*.mkv *.mp4 *.webm *.avi *.ts *.m2ts)",
            "所有文件 (*)"
        ]
        onAccepted: {
            if (dialog.backend) {
                dialog.backend.openFileWithContext(
                    dialog.localPath(selectedFile), "",
                    dialog.playTitle, dialog.subjectId, dialog.episodeNumber,
                    dialog.episodeType, dialog.subjectTitle,
                    dialog.episodeLabel, dialog.subjectCover, dialog.episodeId)
                dialog.close()
                dialog.playRequested()
            }
        }
    }

    BtDialog {
        id: btDialog
        backend: dialog.backend
        theme: dialog.theme
        contextTitle: dialog.playTitle
        contextSubjectId: dialog.subjectId
        contextEpisode: dialog.episodeNumber
        contextEpisodeType: dialog.episodeType
        contextEpisodeId: dialog.episodeId
        contextSubjectTitle: dialog.subjectTitle
        contextEpisodeLabel: dialog.episodeLabel
        contextCover: dialog.subjectCover
        onPlayRequested: {
            dialog.close()
            dialog.playRequested()
        }
    }

    onOpened: {
        refresh()
        if (episodeType === 0 && searchOnOpen)
            search()
    }

    Connections {
        target: dialog.source
        function onChanged() {
            dialog.refresh()
        }
    }

    function refresh() {
        if (!source || source.subjectId !== subjectId
                || source.episode !== episodeNumber) {
            releases = []
            return
        }
        try {
            var value = JSON.parse((source && source.releasesJson) || "[]")
            releases = Array.isArray(value) ? value : []
        } catch (error) {
            releases = []
        }
    }

    function effectiveSourceEpisode() {
        return sourceEpisode > 0 ? sourceEpisode : episodeNumber
    }

    function search() {
        if (!source || subjectId <= 0 || episodeNumber <= 0)
            return
        var sourceNumber = effectiveSourceEpisode()
        source.search(subjectId, episodeNumber, sourceNumber, JSON.stringify(titles || []))
    }

    function play(release) {
        if (!backend || !release)
            return
        // 外挂字幕候选继续走 BT，避免 PikPak 直链静默丢掉字幕文件。
        var preferPikPak = release.subtitle !== "EXTERNAL"
        var playEpisode = release.source_episode > 0
            ? release.source_episode : effectiveSourceEpisode()
        backend.openRelease(release.infohash || "", release.torrent_url || "",
                            preferPikPak, playTitle, subjectId, episodeNumber, playEpisode,
                            episodeType, subjectTitle, episodeLabel, subjectCover,
                            episodeId, release.title || "")
        close()
        playRequested()
    }

    function autoPlay() {
        if (!backend || releases.length === 0)
            return
        var sourceNumber = effectiveSourceEpisode()
        backend.playBest(JSON.stringify(releases), playTitle, subjectId,
                         episodeNumber, sourceNumber, episodeType, subjectTitle,
                         episodeLabel, subjectCover, episodeId)
        close()
        playRequested()
    }

    function subtitleLabel(kind) {
        if (kind === "INTERNAL")
            return "内封"
        if (kind === "EMBEDDED" || kind === "HARDSUB" || kind === "BURNED")
            return "内嵌"
        if (kind === "EXTERNAL")
            return "外挂"
        if (kind === "NONE")
            return "无字幕"
        return kind || ""
    }

    function formatSize(bytes) {
        if (!bytes || bytes <= 0)
            return ""
        var gb = bytes / 1073741824
        if (gb >= 1)
            return gb.toFixed(gb >= 10 ? 1 : 2) + " GB"
        return Math.max(1, Math.round(bytes / 1048576)) + " MB"
    }

    function localPath(url) {
        var text = url.toString()
        if (text.indexOf("file://") === 0)
            text = text.substring(7)
        return decodeURIComponent(text)
    }
}

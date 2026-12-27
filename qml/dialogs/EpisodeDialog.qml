pragma ComponentBehavior: Bound

import QtQuick
import io.ani 1.0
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
    readonly property bool isMainEpisode: episodeType === 0
    readonly property bool busy: !!(source && source.busy)
    readonly property string errorText: source && source.error
        ? String(source.error) : ""
    readonly property string noteText: source && source.note
        ? String(source.note) : ""
    readonly property string statusText: {
        if (!source)
            return ""
        if (source.busy)
            return "正在搜索资源…"
        return String(source.status || "")
    }
    readonly property bool hasCandidates: releases.length > 0
    readonly property bool showBusy: isMainEpisode && !!source && busy
    readonly property bool showError: isMainEpisode && !!source && !busy
        && errorText.length > 0
    readonly property bool showEmpty: isMainEpisode && !!source && !busy
        && errorText.length === 0 && releases.length === 0
    readonly property bool showList: isMainEpisode && !!source && !busy
        && errorText.length === 0 && releases.length > 0
    readonly property bool showRestricted: !isMainEpisode
    readonly property string subtitleTitle: playTitle.length > 0
        ? playTitle : "选择本集要使用的播放资源"
    readonly property string emptyTitle: noteText.length > 0
        ? noteText : "没有找到本集资源"
    readonly property string toolbarHint: {
        if (!isMainEpisode || !source)
            return ""
        if (busy)
            return "正在查询已启用的资源站"
        if (errorText.length > 0)
            return ""
        if (hasCandidates)
            return "按当前排序自动选择"
        return "可从本地文件或磁力继续"
    }
    readonly property color statusPillColor: showError
        ? theme.dangerSurface
        : (hasCandidates ? theme.selected : theme.chipSurface)
    readonly property color statusTextColor: showError
        ? theme.danger
        : (hasCandidates ? theme.accentText : theme.textSecondary)

    title: "选择资源"
    modal: true
    width: 760
    height: 600
    padding: 0
    header: null
    standardButtons: Dialog.NoButton

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusCard
        border.width: 1
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.theme.gapLg + 4
            Layout.rightMargin: dialog.theme.gapMd
            Layout.topMargin: dialog.theme.gapMd + 2
            Layout.bottomMargin: dialog.theme.gapMd
            spacing: dialog.theme.gapMd

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1

                Label {
                    Layout.fillWidth: true
                    text: "选择资源"
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontTitle
                    font.bold: true
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    text: dialog.subtitleTitle
                    color: dialog.theme.textSecondary
                    font.pixelSize: dialog.theme.fontMeta
                    elide: Text.ElideRight
                }
            }

            KFlatButton {
                id: closeButton
                Layout.preferredWidth: 32
                Layout.preferredHeight: 32
                padding: 0
                theme: dialog.theme
                variant: "flat"
                focusPolicy: Qt.NoFocus

                Accessible.name: "关闭选择资源窗口"
                ToolTip.visible: hovered
                ToolTip.text: "关闭"
                ToolTip.delay: 500
                onClicked: dialog.close()

                contentItem: Item {
                    NavIcon {
                        anchors.centerIn: parent
                        width: 17
                        height: 17
                        name: "x"
                        color: closeButton.hovered
                            ? dialog.theme.textPrimary
                            : dialog.theme.textMuted

                        Behavior on color {
                            ColorAnimation { duration: dialog.theme.motionFast }
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: dialog.isMainEpisode
            Layout.leftMargin: dialog.theme.gapLg + 4
            Layout.rightMargin: dialog.theme.gapLg + 4
            Layout.topMargin: dialog.theme.gapMd
            Layout.bottomMargin: dialog.theme.gapSm
            spacing: dialog.theme.gapSm

            Rectangle {
                Layout.preferredHeight: 28
                Layout.maximumWidth: Math.max(140, dialog.width - 390)
                implicitWidth: Math.min(statusLabel.implicitWidth + 24,
                                        Math.max(140, dialog.width - 390))
                radius: 14
                color: dialog.statusPillColor

                Label {
                    id: statusLabel
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: dialog.statusText.length > 0
                        ? dialog.statusText : "等待搜索"
                    color: dialog.statusTextColor
                    font.pixelSize: dialog.theme.fontMeta
                    font.bold: dialog.hasCandidates
                    elide: Text.ElideRight
                }

                Behavior on color {
                    ColorAnimation { duration: dialog.theme.motionFast }
                }
            }

            Label {
                visible: dialog.toolbarHint.length > 0
                text: dialog.toolbarHint
                color: dialog.theme.textMuted
                font.pixelSize: dialog.theme.fontCaption
                elide: Text.ElideRight
            }

            Item { Layout.fillWidth: true }

            KFlatButton {
                visible: dialog.hasCandidates
                theme: dialog.theme
                variant: "primary"
                text: "自动播放最佳"
                enabled: dialog.hasCandidates && dialog.source && !dialog.busy
                focusPolicy: Qt.NoFocus
                onClicked: dialog.autoPlay()
            }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "重新搜索"
                enabled: dialog.source && !dialog.busy
                focusPolicy: Qt.NoFocus
                onClicked: dialog.search()
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: dialog.theme.gapLg + 4
            Layout.rightMargin: dialog.theme.gapLg + 4
            Layout.bottomMargin: dialog.theme.gapMd

            ListView {
                anchors.fill: parent
                visible: dialog.showList
                clip: true
                spacing: 8
                model: dialog.releases
                boundsBehavior: Flickable.StopAtBounds

                ScrollBar.vertical: KScrollBar { theme: dialog.theme }

                delegate: Rectangle {
                    id: releaseRow

                    required property var modelData
                    required property int index

                    readonly property bool externalSubtitle:
                        dialog.isExternalSubtitle(modelData)
                    readonly property bool batch: dialog.isBatch(modelData)
                    readonly property string resolutionText:
                        String(modelData.resolution || "").trim()
                    readonly property string subtitleText:
                        dialog.subtitleLabel(modelData.subtitle)

                    width: ListView.view.width
                    implicitHeight: 80
                    radius: dialog.theme.radiusButton
                    color: hover.hovered
                        ? dialog.theme.selected : dialog.theme.chipSurface
                    border.width: 1
                    border.color: hover.hovered
                        ? Qt.rgba(dialog.theme.accent.r,
                                  dialog.theme.accent.g,
                                  dialog.theme.accent.b, 0.38)
                        : dialog.theme.hairline

                    Behavior on color {
                        ColorAnimation { duration: dialog.theme.motionFast }
                    }

                    Behavior on border.color {
                        ColorAnimation { duration: dialog.theme.motionFast }
                    }

                    HoverHandler {
                        id: hover
                        cursorShape: Qt.PointingHandCursor
                    }

                    TapHandler {
                        onTapped: dialog.play(releaseRow.modelData)
                    }

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: dialog.theme.gapMd
                        anchors.rightMargin: dialog.theme.gapMd
                        spacing: dialog.theme.gapMd

                        Rectangle {
                            Layout.preferredWidth: 34
                            Layout.preferredHeight: 34
                            Layout.alignment: Qt.AlignVCenter
                            radius: 10
                            color: releaseRow.index === 0
                                ? dialog.theme.selected : dialog.theme.chipSurface
                            border.width: 1
                            border.color: releaseRow.index === 0
                                ? Qt.rgba(dialog.theme.accent.r,
                                          dialog.theme.accent.g,
                                          dialog.theme.accent.b, 0.32)
                                : dialog.theme.hairline

                            Label {
                                anchors.centerIn: parent
                                text: releaseRow.index + 1
                                color: releaseRow.index === 0
                                    ? dialog.theme.accentText
                                    : dialog.theme.textSecondary
                                font.pixelSize: dialog.theme.fontBody
                                font.bold: true
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 6

                                Item {
                                    Layout.fillWidth: true
                                    Layout.fillHeight: true

                                    Label {
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: releaseRow.modelData.group || "未知字幕组"
                                        color: dialog.theme.textPrimary
                                        font.pixelSize: dialog.theme.fontBody
                                        font.bold: true
                                        elide: Text.ElideRight
                                    }
                                }

                                RowLayout {
                                    Layout.alignment: Qt.AlignVCenter
                                    spacing: 6

                                    Rectangle {
                                        visible: releaseRow.resolutionText.length > 0
                                        implicitWidth: resolutionBadgeText.implicitWidth + 14
                                        implicitHeight: 20
                                        radius: 6
                                        color: dialog.theme.chipSurface
                                        border.width: 1
                                        border.color: dialog.theme.hairline

                                        Label {
                                            id: resolutionBadgeText
                                            anchors.centerIn: parent
                                            text: releaseRow.resolutionText
                                            color: dialog.theme.textSecondary
                                            font.pixelSize: dialog.theme.fontCaption
                                        }
                                    }

                                    Rectangle {
                                        visible: releaseRow.subtitleText.length > 0
                                        implicitWidth: subtitleBadgeText.implicitWidth + 14
                                        implicitHeight: 20
                                        radius: 6
                                        color: releaseRow.externalSubtitle
                                            ? dialog.theme.selected : dialog.theme.chipSurface
                                        border.width: 1
                                        border.color: releaseRow.externalSubtitle
                                            ? Qt.rgba(dialog.theme.accent.r,
                                                      dialog.theme.accent.g,
                                                      dialog.theme.accent.b, 0.32)
                                            : dialog.theme.hairline

                                        Label {
                                            id: subtitleBadgeText
                                            anchors.centerIn: parent
                                            text: releaseRow.subtitleText
                                            color: releaseRow.externalSubtitle
                                                ? dialog.theme.accentText
                                                : dialog.theme.textSecondary
                                            font.pixelSize: dialog.theme.fontCaption
                                            font.bold: releaseRow.externalSubtitle
                                        }
                                    }

                                    Rectangle {
                                        visible: releaseRow.batch
                                        implicitWidth: batchBadgeText.implicitWidth + 14
                                        implicitHeight: 20
                                        radius: 6
                                        color: dialog.theme.chipSurface
                                        border.width: 1
                                        border.color: dialog.theme.hairline

                                        Label {
                                            id: batchBadgeText
                                            anchors.centerIn: parent
                                            text: dialog.batchLabel(releaseRow.modelData)
                                            color: dialog.theme.textSecondary
                                            font.pixelSize: dialog.theme.fontCaption
                                        }
                                    }
                                }

                                Item {
                                    Layout.fillWidth: true
                                    Layout.fillHeight: true
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                text: releaseRow.modelData.title || "未命名资源"
                                color: dialog.theme.textSecondary
                                font.pixelSize: dialog.theme.fontMeta
                                elide: Text.ElideRight
                            }

                            Label {
                                Layout.fillWidth: true
                                text: dialog.metaText(releaseRow.modelData)
                                color: dialog.theme.textMuted
                                font.pixelSize: dialog.theme.fontCaption
                                elide: Text.ElideRight
                            }
                        }

                        Rectangle {
                            Layout.preferredWidth: 68
                            Layout.preferredHeight: 30
                            Layout.alignment: Qt.AlignVCenter
                            radius: 8
                            color: hover.hovered
                                ? dialog.theme.accent : dialog.theme.selected
                            border.width: hover.hovered ? 0 : 1
                            border.color: Qt.rgba(dialog.theme.accent.r,
                                                  dialog.theme.accent.g,
                                                  dialog.theme.accent.b, 0.28)

                            RowLayout {
                                anchors.centerIn: parent
                                spacing: 4

                                NavIcon {
                                    Layout.preferredWidth: 13
                                    Layout.preferredHeight: 13
                                    name: "play"
                                    filled: true
                                    color: hover.hovered
                                        ? dialog.theme.accentForeground
                                        : dialog.theme.accentText
                                }

                                Label {
                                    text: "播放"
                                    color: hover.hovered
                                        ? dialog.theme.accentForeground
                                        : dialog.theme.accentText
                                    font.pixelSize: dialog.theme.fontMeta
                                    font.bold: true
                                }
                            }

                            Behavior on color {
                                ColorAnimation { duration: dialog.theme.motionFast }
                            }
                        }
                    }
                }
            }

            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 32, 420)
                visible: dialog.showEmpty
                spacing: dialog.theme.gapSm

                Label {
                    Layout.fillWidth: true
                    text: dialog.emptyTitle
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontSectionLarge
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                }

                Label {
                    Layout.fillWidth: true
                    text: "可以重新搜索，或从下方选择本地文件 / 粘贴磁力链接继续播放。"
                    color: dialog.theme.textMuted
                    font.pixelSize: dialog.theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    lineHeight: 1.4
                }
            }

            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 32, 460)
                visible: dialog.showError
                spacing: dialog.theme.gapSm

                Label {
                    Layout.fillWidth: true
                    text: "无法完成搜索"
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontSectionLarge
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                }

                Label {
                    Layout.fillWidth: true
                    text: dialog.errorText
                    color: dialog.theme.textSecondary
                    font.pixelSize: dialog.theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    lineHeight: 1.4
                }

                Label {
                    Layout.fillWidth: true
                    text: "可以重新搜索，或使用下方入口手动播放。"
                    color: dialog.theme.textMuted
                    font.pixelSize: dialog.theme.fontMeta
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                }
            }

            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 32, 420)
                visible: dialog.showBusy
                spacing: dialog.theme.gapSm

                BusyIndicator {
                    Layout.alignment: Qt.AlignHCenter
                    Layout.preferredWidth: 36
                    Layout.preferredHeight: 36
                    running: dialog.showBusy
                }

                Label {
                    Layout.fillWidth: true
                    text: "正在搜索本集资源…"
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontSectionLarge
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                }

                Label {
                    Layout.fillWidth: true
                    text: "找到候选后会立刻显示在这里。"
                    color: dialog.theme.textMuted
                    font.pixelSize: dialog.theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                }
            }

            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 32, 420)
                visible: dialog.showRestricted
                spacing: dialog.theme.gapSm

                Label {
                    Layout.fillWidth: true
                    text: "当前集数不支持自动搜源"
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontSectionLarge
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                }

                Label {
                    Layout.fillWidth: true
                    text: "SP / OP / ED 请使用本地文件或粘贴磁力播放。"
                    color: dialog.theme.textMuted
                    font.pixelSize: dialog.theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    lineHeight: 1.4
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.theme.gapLg + 4
            Layout.rightMargin: dialog.theme.gapLg + 4
            Layout.topMargin: dialog.theme.gapMd
            Layout.bottomMargin: dialog.theme.gapMd
            spacing: dialog.theme.gapSm

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "本地文件…"
                focusPolicy: Qt.NoFocus
                onClicked: fileDialog.open()
            }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "粘贴磁力…"
                focusPolicy: Qt.NoFocus
                onClicked: btDialog.open()
            }

            Item { Layout.fillWidth: true }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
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

    function isExternalSubtitle(release) {
        return !!release
            && String(release.subtitle || "").toUpperCase() === "EXTERNAL"
    }

    function isBatch(release) {
        if (!release)
            return false
        var key = String(release.episode_key || "")
        return release.full_collection === true
            || key.indexOf("-") >= 0 || key.indexOf("+") >= 0
    }

    function batchLabel(release) {
        var key = release && release.episode_key
            ? String(release.episode_key).trim() : ""
        return key.length > 0 ? "合集 " + key : "合集"
    }

    function metaText(release) {
        if (!release)
            return ""
        var parts = []
        if (Array.isArray(release.languages) && release.languages.length > 0)
            parts.push(release.languages.join("/"))
        if (release.format)
            parts.push(release.format)
        var size = formatSize(release.file_size)
        if (size.length > 0)
            parts.push(size)
        if (release.source)
            parts.push(release.source)
        if (release.published_at)
            parts.push(release.published_at)
        return parts.join(" · ")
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

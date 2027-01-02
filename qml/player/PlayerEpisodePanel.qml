pragma ComponentBehavior: Bound

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 播放器右侧常驻面板：当前剧集信息（含换源入口）、本篇选集、临时资源模式、本集吐槽。
// 只负责展示和发信号，选源 / 开播仍由详情页和播放器后端处理。
Rectangle {
    id: panel

    property var theme
    property var backend
    property var episodePage
    property var playContext: null
    property bool usePlayContext: false
    property var bangumi: null
    property var sources: []
    property var sourceStatuses: []
    property bool searchBusy: false
    property bool searchFailed: false
    property string searchMessage: ""
    property bool commentsMode: false
    // 资源模式：选集列表临时被候选资源列表覆盖，选完自动回到选集。
    property bool sourceMode: false
    readonly property bool gridMode: backend ? !!backend.episodeGrid : false
    readonly property var sourceIssueRows: buildSourceIssues(sourceStatuses)
    readonly property int sourceIssueCount: sourceIssueRows.length
    readonly property var sourceRows: buildSourceRows(sources, sourceIssueRows)
    readonly property var activeSource: {
        if (!Array.isArray(sources))
            return null
        for (var i = 0; i < sources.length; ++i) {
            if (sources[i] && sources[i].active)
                return sources[i]
        }
        return null
    }
    readonly property string currentSourceText: {
        if (!activeSource)
            return "尚未选择线路"
        var groupKey = String(activeSource.groupKey || "").trim()
        var channel = channelName(activeSource.channel || activeSource.label || "")
        var unavailable = activeSource.failed ? "（不可用）" : ""
        if (groupKey.length === 0)
            return channel + unavailable
        var group = String(activeSource.groupLabel || "").trim() || "流媒体源"
        return (channel.length > 0 ? group + " / " + channel : group) + unavailable
    }
    readonly property string sourceCountText: {
        if ((!Array.isArray(sources) || sources.length === 0)
                && sourceIssueRows.length === 0)
            return ""
        var seen = {}
        var seenNames = {}
        var sourceCount = 0
        var lineCount = 0
        if (Array.isArray(sources)) {
            for (var i = 0; i < sources.length; ++i) {
                var item = sources[i]
                if (!item)
                    continue
                lineCount++
                var groupKey = String(item.groupKey || "").trim()
                var name = String(item.groupLabel || item.label || "").trim()
                if (groupKey.length === 0) {
                    sourceCount++
                    if (name.length > 0)
                        seenNames[name] = true
                } else if (!seen[groupKey]) {
                    seen[groupKey] = true
                    sourceCount++
                    if (name.length > 0)
                        seenNames[name] = true
                }
            }
        }
        for (var j = 0; j < sourceIssueRows.length; ++j) {
            var issueName = String(sourceIssueRows[j].label || "").trim()
            if (issueName.length === 0 || seenNames[issueName])
                continue
            seenNames[issueName] = true
            sourceCount++
        }
        return lineCount > 0
            ? sourceCount + " 个来源 · " + lineCount + " 条线路"
            : sourceCount + " 个来源"
    }
    readonly property color sourceCardBg: theme
        ? Qt.rgba(theme.textPrimary.r, theme.textPrimary.g,
                  theme.textPrimary.b, 0.035)
        : "transparent"
    readonly property color sourceGroupCurrentBg: theme
        ? Qt.rgba(theme.accent.r, theme.accent.g, theme.accent.b, 0.085)
        : "transparent"
    readonly property color sourceChipBg: theme
        ? Qt.rgba(theme.textPrimary.r, theme.textPrimary.g,
                  theme.textPrimary.b, 0.075)
        : "transparent"
    readonly property color sourceChipHoverBg: theme
        ? Qt.rgba(theme.textPrimary.r, theme.textPrimary.g,
                  theme.textPrimary.b, 0.12)
        : "transparent"

    signal episodeRequested(var item)
    signal sourceRequested(int index)
    signal sourcesRequested()

    color: theme ? theme.surface : "transparent"

    readonly property var watchedStates: episodePage
        ? (episodePage.episodeStates || ({})) : ({})
    readonly property var subject: episodePage && episodePage.subject
        && (!episodePage.subject.id || episodePage.subject.id === episodePage.subjectId)
        ? episodePage.subject : null
    // 搜源期间后端还停在上一条上下文，先用播放请求；开播后以后端为准。
    readonly property var activeContext: usePlayContext ? playContext : null
    readonly property int contextEpisode: activeContext
        ? (activeContext.episode || 0)
        : (backend ? backend.contextEpisode : 0)
    readonly property int contextEpisodeType: activeContext
        ? (activeContext.episodeType || 0)
        : (backend ? backend.contextEpisodeType : 0)
    readonly property int contextEpisodeId: activeContext
        ? (activeContext.episodeId || 0)
        : (backend ? backend.contextEpisodeId : 0)
    readonly property string contextEpisodeLabel: activeContext
        ? (activeContext.episodeLabel || "")
        : (backend ? backend.contextEpisodeLabel : "")

    readonly property var mainEpisodes: {
        if (!episodePage || !Array.isArray(episodePage.episodes))
            return []
        var list = []
        for (var i = 0; i < episodePage.episodes.length; ++i) {
            var item = episodePage.episodes[i]
            if (item.ep_type === 0 && (item.ep > 0 || item.sort > 0))
                list.push(item)
        }
        list.sort(function (left, right) {
            var leftSort = left.sort > 0 ? left.sort : left.ep
            var rightSort = right.sort > 0 ? right.sort : right.ep
            return leftSort - rightSort
        })
        return list
    }

    readonly property int currentIndex: {
        if (contextEpisodeType !== 0 || contextEpisode <= 0)
            return -1
        var list = mainEpisodes
        for (var i = 0; i < list.length; ++i) {
            if (Math.abs(episodeNumber(list[i]) - contextEpisode) < 0.01)
                return i
        }
        return -1
    }

    readonly property var currentEpisode: currentIndex >= 0
        ? mainEpisodes[currentIndex] : null

    readonly property int watchedCount: {
        var count = 0
        var list = mainEpisodes
        for (var i = 0; i < list.length; ++i) {
            if (watchedStates[list[i].id] === 2)
                count++
        }
        return count
    }

    readonly property string subjectTitle: {
        if (subject && subject.title)
            return subject.title
        if (activeContext && activeContext.subjectTitle)
            return activeContext.subjectTitle
        if (backend && backend.title) {
            var split = backend.title.indexOf(" · ")
            return split > 0 ? backend.title.slice(0, split) : backend.title
        }
        return "剧集"
    }

    readonly property string subjectCover: subject && subject.cover
        ? subject.cover
        : (activeContext && activeContext.cover ? activeContext.cover : "")

    readonly property string subjectMeta: {
        if (!subject)
            return ""
        var parts = []
        if (subject.total_episodes > 0)
            parts.push(subject.total_episodes + " 集")
        if (subject.date)
            parts.push(subject.date)
        if (subject.platform)
            parts.push(subject.platform)
        return parts.join(" · ")
    }

    readonly property string currentLabel: {
        if (currentEpisode && episodePage)
            return episodePage.episodeLabel(currentEpisode)
        if (contextEpisodeLabel.length > 0)
            return contextEpisodeLabel
        if (contextEpisode > 0)
            return "第 " + Math.round(contextEpisode) + " 集"
        return ""
    }

    readonly property string currentTitle: currentEpisode
        ? episodeTitle(currentEpisode) : ""

    readonly property string currentMeta: {
        if (!currentEpisode) {
            var extra = []
            if (contextEpisodeType !== 0)
                extra.push("非本篇")
            if (searchBusy && searchMessage.length > 0)
                extra.push(searchMessage)
            return extra.join(" · ")
        }
        var parts = []
        if (currentEpisode.airdate)
            parts.push(currentEpisode.airdate)
        if (currentEpisode.duration)
            parts.push(currentEpisode.duration)
        if (isUnaired(currentEpisode))
            parts.push("未开播")
        else if (watchedStates[currentEpisode.id] === 2)
            parts.push("已看")
        return parts.join(" · ")
    }

    readonly property int commentEpisodeId: contextEpisodeId

    readonly property var comments: {
        if (!bangumi || commentEpisodeId <= 0
                || bangumi.episodeCommentsEpisodeId !== commentEpisodeId)
            return []
        try {
            var parsed = JSON.parse(bangumi.episodeCommentsJson)
            return Array.isArray(parsed) ? parsed.slice().reverse() : []
        } catch (error) {
            return []
        }
    }

    readonly property bool commentsLoading: !!bangumi
        && bangumi.episodeCommentsEpisodeId === commentEpisodeId
        && bangumi.episodeCommentsLoading

    readonly property string commentsError: bangumi
        && bangumi.episodeCommentsEpisodeId === commentEpisodeId
        ? bangumi.episodeCommentsError : ""

    function ensureComments(force) {
        if (!panel.bangumi || panel.commentEpisodeId <= 0)
            return
        if (!force
                && panel.bangumi.episodeCommentsEpisodeId === panel.commentEpisodeId
                && (panel.commentsLoading || panel.comments.length > 0))
            return
        panel.bangumi.loadEpisodeComments(panel.commentEpisodeId)
    }

    onCommentsModeChanged: {
        if (commentsMode)
            ensureComments(false)
    }

    onSourceModeChanged: {
        if (sourceMode) {
            commentsMode = false
            Qt.callLater(ensureActiveSourceVisible)
        }
    }

    onSourcesChanged: {
        if (sourceMode)
            Qt.callLater(ensureActiveSourceVisible)
    }

    onCommentEpisodeIdChanged: {
        if (commentsMode)
            ensureComments(false)
    }

    onVisibleChanged: {
        if (!visible)
            sourceMode = false
        if (visible && commentsMode)
            ensureComments(false)
    }

    function episodeNumber(item) {
        return item.ep > 0 ? Math.round(item.ep) : Math.round(item.sort || 0)
    }

    function episodeTitle(item) {
        return item.title || item.name_cn || item.name || "未命名剧集"
    }

    function isUnaired(item) {
        return !!item.airdate
            && item.airdate > Qt.formatDate(new Date(), "yyyy-MM-dd")
    }

    function sourceIconUrl(url) {
        var text = String(url || "").trim()
        return text.length > 0
            ? "image://sourceicon/" + encodeURIComponent(text) : ""
    }

    function sourcePageUrl(url) {
        var text = String(url || "").trim()
        return /^https?:\/\//i.test(text) ? text : ""
    }

    function openSourcePage(url) {
        var target = sourcePageUrl(url)
        if (target.length > 0)
            Qt.openUrlExternally(target)
    }

    function channelName(value) {
        var text = String(value || "").trim()
        if (text.length === 0)
            return ""
        if (text.toLowerCase() === "chs")
            return "简体中文"
        if (text.toLowerCase() === "cht")
            return "繁体中文"
        var match = /^(?:播放)?线路\s*(\d+)$/.exec(text)
        if (match)
            return "线路 " + match[1]
        return text
    }

    function ensureActiveSourceVisible() {
        if (!sourceMode || sourceList.height <= 0)
            return
        var target = -1
        var rows = sourceRows
        for (var i = 0; i < rows.length; ++i) {
            var row = rows[i]
            if (!row)
                continue
            if (row.rowType === "group" ? !!row.activeGroup : !!row.active) {
                target = i
                break
            }
        }
        if (target < 0)
            return
        Qt.callLater(function () {
            if (sourceList.count > target)
                sourceList.positionViewAtIndex(target, ListView.Center)
        })
    }

    function ensureCurrentVisible() {
        if (currentIndex < 0)
            return
        Qt.callLater(function () {
            if (panel.gridMode) {
                if (episodeGrid.height > 0
                        && episodeGrid.count > panel.currentIndex)
                    episodeGrid.positionViewAtIndex(panel.currentIndex,
                                                    GridView.Center)
            } else if (episodeList.height > 0
                       && episodeList.count > panel.currentIndex) {
                episodeList.positionViewAtIndex(panel.currentIndex, ListView.Center)
            }
        })
    }

    onCurrentIndexChanged: ensureCurrentVisible()
    onGridModeChanged: ensureCurrentVisible()
    Component.onCompleted: ensureCurrentVisible()

    Rectangle {
        width: 1
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        color: panel.theme ? panel.theme.hairline : "transparent"
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: panel.theme ? panel.theme.gapMd : 12
        anchors.topMargin: panel.theme ? panel.theme.gapMd : 12
        anchors.bottomMargin: panel.theme ? panel.theme.gapMd : 12
        spacing: panel.theme ? panel.theme.gapMd : 12

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: !panel.sourceMode
            spacing: panel.theme ? panel.theme.gapSm : 8

            Item {
                Layout.preferredWidth: 48
                Layout.preferredHeight: 68

                RoundedImage {
                    id: cover
                    anchors.fill: parent
                    radius: panel.theme ? panel.theme.radiusControl : 5
                    backgroundColor: panel.theme ? panel.theme.base : "transparent"
                    source: panel.subjectCover
                    asynchronous: true
                    cache: true
                    fillMode: Image.PreserveAspectCrop
                    blur: panel.theme
                        ? panel.theme.nsfwBlur
                            && (panel.subject ? panel.subject.nsfw === true : false)
                        : false
                }

                Label {
                    anchors.centerIn: parent
                    visible: cover.status !== Image.Ready
                    text: panel.subjectTitle.charAt(0) || "?"
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontHeading : 20
                    font.bold: true
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 3

                ElidedLabel {
                    Layout.fillWidth: true
                    text: panel.subjectTitle
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                    font.bold: true
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    text: panel.subjectMeta
                    visible: text.length > 0
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                    elide: Text.ElideRight
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: !panel.sourceMode
            implicitHeight: currentColumn.implicitHeight
                + (panel.theme ? panel.theme.gapSm * 2 : 16)
            radius: panel.theme ? panel.theme.radiusControl : 5
            color: panel.theme ? panel.theme.selected : "transparent"

            ColumnLayout {
                id: currentColumn
                anchors.fill: parent
                anchors.leftMargin: panel.theme ? panel.theme.gapMd : 12
                anchors.rightMargin: (panel.theme ? panel.theme.gapMd : 12) + 40
                anchors.topMargin: panel.theme ? panel.theme.gapSm : 8
                anchors.bottomMargin: panel.theme ? panel.theme.gapSm : 8
                spacing: 3

                Label {
                    Layout.fillWidth: true
                    text: panel.currentLabel.length > 0
                        ? panel.currentLabel : "当前剧集"
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                    font.bold: true
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    text: panel.currentTitle.length > 0
                        ? panel.currentTitle : (panel.searchBusy ? "正在搜索本集资源…" : "暂无剧集标题")
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    text: panel.currentMeta
                    visible: text.length > 0
                    color: panel.searchFailed && panel.theme
                        ? panel.theme.danger
                        : (panel.theme ? panel.theme.textMuted : "transparent")
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }
            }

            PlayerIconButton {
                id: switchSourceButton
                anchors.right: parent.right
                anchors.rightMargin: panel.theme ? panel.theme.gapSm : 8
                anchors.verticalCenter: parent.verticalCenter
                selected: panel.sourceMode
                theme: panel.theme
                iconName: "switch-horizontal"
                iconSize: 16
                iconColor: panel.theme ? panel.theme.textPrimary : "transparent"
                hoverColor: panel.theme ? panel.theme.hover : "transparent"
                pressedColor: panel.theme ? panel.theme.selected : "transparent"
                selectedColor: panel.theme ? panel.theme.selected : "transparent"
                Accessible.name: qsTr("切换资源")
                onClicked: {
                    panel.sourceMode = !panel.sourceMode
                    if (panel.sourceMode && panel.sources.length <= 1)
                        panel.sourcesRequested()
                }
            }
        }

        Rectangle {
            id: modeBar
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: !panel.sourceMode
            implicitHeight: 30
            radius: panel.theme ? panel.theme.radiusControl : 5
            color: panel.theme ? panel.theme.base : "transparent"

            RowLayout {
                anchors.fill: parent
                anchors.margins: 3
                spacing: 3

                Repeater {
                    model: [
                        { "label": "选集", "mode": false },
                        {
                            "label": panel.comments.length > 0
                                ? "评论 " + panel.comments.length : "评论",
                            "mode": true
                        }
                    ]

                    delegate: Rectangle {
                        id: modeTab

                        required property var modelData

                        readonly property bool active: panel.commentsMode === modelData.mode

                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        radius: panel.theme ? panel.theme.radiusControl - 1 : 4
                        color: active
                            ? (panel.theme ? panel.theme.selected : "transparent")
                            : "transparent"

                        HoverHandler { cursorShape: Qt.PointingHandCursor }

                        TapHandler {
                            onTapped: panel.commentsMode = modeTab.modelData.mode
                        }

                        Label {
                            anchors.centerIn: parent
                            text: modeTab.modelData.label
                            color: panel.theme
                                ? (modeTab.active ? panel.theme.textPrimary : panel.theme.textMuted)
                                : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                            font.bold: modeTab.active
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: panel.commentsMode
            spacing: panel.theme ? panel.theme.gapSm : 8

            Label {
                text: panel.comments.length > 0 ? panel.comments.length + " 条" : ""
                color: panel.theme ? panel.theme.textMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            Item { Layout.fillWidth: true }

            BusyIndicator {
                Layout.preferredWidth: 18
                Layout.preferredHeight: 18
                running: panel.commentsLoading && panel.comments.length > 0
                visible: running
            }

            PlayerIconButton {
                theme: panel.theme
                iconName: "refresh"
                iconSize: 16
                iconColor: panel.theme ? panel.theme.textPrimary : "transparent"
                hoverColor: panel.theme ? panel.theme.hover : "transparent"
                pressedColor: panel.theme ? panel.theme.selected : "transparent"
                enabled: panel.commentEpisodeId > 0 && !panel.commentsLoading
                Accessible.name: qsTr("刷新吐槽")
                onClicked: panel.ensureComments(true)
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: panel.commentsMode && panel.comments.length === 0
            spacing: panel.theme ? panel.theme.gapSm : 8

            Item { Layout.fillHeight: true }

            BusyIndicator {
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: 24
                Layout.preferredHeight: 24
                running: panel.commentsLoading
                visible: running
            }

            Label {
                Layout.fillWidth: true
                Layout.leftMargin: panel.theme ? panel.theme.gapSm : 8
                Layout.rightMargin: panel.theme ? panel.theme.gapSm : 8
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: {
                    if (panel.commentEpisodeId <= 0)
                        return "当前播放没有关联剧集"
                    if (panel.commentsLoading)
                        return "正在读取吐槽…"
                    if (panel.commentsError.length > 0)
                        return panel.commentsError
                    return "还没有人吐槽"
                }
                color: panel.commentsError.length > 0 && !panel.commentsLoading && panel.theme
                    ? panel.theme.danger
                    : (panel.theme ? panel.theme.textMuted : "transparent")
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            KFlatButton {
                Layout.alignment: Qt.AlignHCenter
                theme: panel.theme
                text: "重试"
                visible: panel.commentsError.length > 0 && !panel.commentsLoading
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                onClicked: panel.ensureComments(true)
            }

            Item { Layout.fillHeight: true }
        }

        ListView {
            id: commentList
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: panel.commentsMode && panel.comments.length > 0
            clip: true
            spacing: 8
            model: panel.comments
            boundsBehavior: Flickable.StopAtBounds

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Item {
                id: commentRow

                required property var modelData

                readonly property var replies: modelData.replies || []

                width: ListView.view.width
                implicitHeight: commentColumn.implicitHeight

                ColumnLayout {
                    id: commentColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.rightMargin: panel.theme ? panel.theme.gapMd : 12
                    spacing: 4

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: panel.theme ? panel.theme.gapSm : 8

                        Rectangle {
                            Layout.preferredWidth: 24
                            Layout.preferredHeight: 24
                            radius: 12
                            color: panel.theme ? panel.theme.base : "transparent"
                            clip: true

                            Image {
                                id: commentAvatar
                                anchors.fill: parent
                                source: commentRow.modelData.avatar || ""
                                asynchronous: true
                                cache: true
                                fillMode: Image.PreserveAspectCrop
                                smooth: true
                                mipmap: true
                                sourceSize.width: width > 0
                                    ? Math.ceil(width * Screen.devicePixelRatio) : 0
                                sourceSize.height: 0
                                visible: status === Image.Ready
                            }

                            Label {
                                anchors.centerIn: parent
                                visible: !commentAvatar.visible
                                text: (commentRow.modelData.nickname || "?").charAt(0)
                                color: panel.theme ? panel.theme.textMuted : "transparent"
                                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                            }
                        }

                        ElidedLabel {
                            Layout.fillWidth: true
                            text: commentRow.modelData.nickname || ""
                            color: panel.theme ? panel.theme.textPrimary : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                            font.bold: true
                            elide: Text.ElideRight
                        }

                        Label {
                            text: commentRow.modelData.date || ""
                            color: panel.theme ? panel.theme.textMuted : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        Layout.leftMargin: 32
                        text: commentRow.modelData.content || ""
                        color: panel.theme ? panel.theme.textPrimary : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                    }

                    Label {
                        Layout.leftMargin: 32
                        visible: (commentRow.modelData.likes || 0) > 0
                        text: "♥ " + (commentRow.modelData.likes || 0)
                        color: panel.theme ? panel.theme.textMuted : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.leftMargin: 32
                        visible: commentRow.replies.length > 0
                        implicitHeight: replyColumn.implicitHeight
                            + (panel.theme ? panel.theme.gapSm * 2 : 16)
                        radius: panel.theme ? panel.theme.radiusControl : 5
                        color: panel.theme ? panel.theme.base : "transparent"

                        ColumnLayout {
                            id: replyColumn
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: panel.theme ? panel.theme.gapSm : 8
                            spacing: 4

                            Repeater {
                                model: commentRow.replies

                                delegate: Label {
                                    required property var modelData

                                    Layout.fillWidth: true
                                    text: (modelData.nickname || "匿名") + "：" + (modelData.content || "")
                                    color: panel.theme ? panel.theme.textSecondary : "transparent"
                                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                                    wrapMode: Text.Wrap
                                    textFormat: Text.PlainText
                                }
                            }
                        }
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: panel.commentsMode && panel.commentEpisodeId > 0
            text: "查看 bgm.tv 评论"
            horizontalAlignment: Text.AlignHCenter
            color: panel.theme ? panel.theme.accent : "transparent"
            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11

            HoverHandler { cursorShape: Qt.PointingHandCursor }

            TapHandler {
                onTapped: Qt.openUrlExternally("https://bgm.tv/ep/" + panel.commentEpisodeId)
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: !panel.commentsMode && !panel.sourceMode
            spacing: panel.theme ? panel.theme.gapSm : 8

            Label {
                text: panel.mainEpisodes.length > 0
                    ? "已看 " + panel.watchedCount + " / " + panel.mainEpisodes.length : ""
                color: panel.theme ? panel.theme.textMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            BusyIndicator {
                Layout.preferredWidth: 18
                Layout.preferredHeight: 18
                running: panel.searchBusy
                visible: running
            }

            Item { Layout.fillWidth: true }

            PlayerIconButton {
                Layout.preferredWidth: 26
                Layout.preferredHeight: 26
                Layout.alignment: Qt.AlignVCenter
                theme: panel.theme
                iconName: panel.gridMode ? "list" : "layout-grid"
                iconSize: 15
                iconColor: panel.theme ? panel.theme.textSecondary : "transparent"
                hoverColor: panel.theme ? panel.theme.hover : "transparent"
                pressedColor: panel.theme ? panel.theme.selected : "transparent"
                Accessible.name: panel.gridMode
                    ? qsTr("切换为列表视图") : qsTr("切换为网格视图")
                ToolTip.visible: hovered
                ToolTip.text: panel.gridMode
                    ? qsTr("切换为列表视图") : qsTr("切换为网格视图")
                onClicked: if (panel.backend) {
                    panel.backend.setEpisodeGrid(!panel.gridMode)
                }
            }
        }

        ListView {
            id: episodeList
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !panel.commentsMode && !panel.sourceMode && !panel.gridMode
            clip: true
            spacing: 2
            model: panel.mainEpisodes
            boundsBehavior: Flickable.StopAtBounds

            onHeightChanged: panel.ensureCurrentVisible()
            onVisibleChanged: if (visible) panel.ensureCurrentVisible()

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Rectangle {
                id: episodeRow

                required property var modelData

                readonly property bool current: panel.currentEpisode !== null
                    && modelData.id === panel.currentEpisode.id
                readonly property bool watched: panel.watchedStates[modelData.id] === 2
                readonly property bool unaired: panel.isUnaired(modelData)

                width: ListView.view.width
                height: 50
                radius: panel.theme ? panel.theme.radiusControl : 5
                color: current
                    ? (panel.theme ? panel.theme.selected : "transparent")
                    : (episodeHover.hovered && !unaired && panel.theme
                        ? panel.theme.hover : "transparent")
                opacity: unaired ? 0.45 : 1

                Accessible.role: Accessible.Button
                Accessible.name: "第 " + modelData.number + " 集 "
                    + panel.episodeTitle(modelData)
                    + (watched ? "，已看" : "") + (unaired ? "，未开播" : "")
                Accessible.onPressAction: if (!unaired && !current)
                    panel.episodeRequested(modelData)

                HoverHandler {
                    id: episodeHover
                    cursorShape: episodeRow.unaired
                        || episodeRow.current
                        ? Qt.ArrowCursor : Qt.PointingHandCursor
                }

                TapHandler {
                    enabled: !episodeRow.unaired && !episodeRow.current
                    onTapped: panel.episodeRequested(episodeRow.modelData)
                }

                Rectangle {
                    width: 2
                    height: 24
                    radius: 1
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    color: panel.theme ? panel.theme.accent : "transparent"
                    visible: episodeRow.current
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: panel.theme ? panel.theme.gapSm : 8
                    anchors.rightMargin: panel.theme
                        ? panel.theme.gapSm + panel.theme.gapMd : 20
                    spacing: panel.theme ? panel.theme.gapSm : 8

                    Label {
                        Layout.preferredWidth: 28
                        horizontalAlignment: Text.AlignRight
                        text: episodeRow.modelData.number
                        color: episodeRow.current && panel.theme
                            ? panel.theme.textPrimary
                            : (panel.theme ? panel.theme.textMuted : "transparent")
                        font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                        font.bold: episodeRow.current
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 1

                        ElidedLabel {
                            Layout.fillWidth: true
                            text: panel.episodeTitle(episodeRow.modelData)
                            color: panel.theme ? panel.theme.textPrimary : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                            font.bold: episodeRow.current
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: episodeRow.unaired
                            text: "未开播"
                            color: panel.theme ? panel.theme.textMuted : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                        }
                    }

                    Label {
                        text: episodeRow.watched ? "✓" : ""
                        color: panel.theme ? panel.theme.textMuted : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        visible: episodeRow.watched
                    }
                }
            }
        }

        GridView {
            id: episodeGrid
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: !panel.commentsMode && !panel.sourceMode && panel.gridMode
            clip: true
            model: panel.mainEpisodes
            boundsBehavior: Flickable.StopAtBounds
            readonly property real gridGap: panel.theme ? panel.theme.gapXs + 2 : 6
            readonly property int gridColumns: Math.max(4, Math.min(6,
                Math.floor(width / 54)))
            readonly property real columnWidth:
                Math.max(1, Math.floor(width / gridColumns))
            readonly property real tileWidth:
                Math.max(0, columnWidth - gridGap)
            readonly property real tileHeight: 40
            cellWidth: columnWidth
            cellHeight: tileHeight + gridGap

            onHeightChanged: panel.ensureCurrentVisible()
            onVisibleChanged: if (visible) panel.ensureCurrentVisible()

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Rectangle {
                id: episodeTile

                required property var modelData

                readonly property bool current: panel.currentEpisode !== null
                    && modelData.id === panel.currentEpisode.id
                readonly property bool watched: panel.watchedStates[modelData.id] === 2
                readonly property bool unaired: panel.isUnaired(modelData)

                width: episodeGrid.tileWidth
                height: episodeGrid.tileHeight
                radius: panel.theme ? panel.theme.radiusControl : 5
                color: current
                    ? (panel.theme ? panel.theme.selected : "transparent")
                    : (episodeHover.hovered && !unaired && panel.theme
                        ? panel.theme.chipSurface
                        : (panel.theme ? panel.theme.base : "transparent"))
                border.width: 1
                border.color: current || (episodeHover.hovered && !unaired)
                    ? (panel.theme ? panel.theme.accent : "transparent")
                    : (panel.theme ? panel.theme.hairline : "transparent")
                opacity: unaired ? 0.45 : 1

                Accessible.role: Accessible.Button
                Accessible.name: "第 " + modelData.number + " 集 "
                    + panel.episodeTitle(modelData)
                    + (watched ? "，已看" : "") + (unaired ? "，未开播" : "")
                Accessible.onPressAction: if (!unaired && !current)
                    panel.episodeRequested(modelData)

                HoverHandler {
                    id: episodeHover
                    cursorShape: episodeTile.unaired || episodeTile.current
                        ? Qt.ArrowCursor : Qt.PointingHandCursor
                }

                TapHandler {
                    enabled: !episodeTile.unaired && !episodeTile.current
                    onTapped: panel.episodeRequested(episodeTile.modelData)
                }

                Label {
                    anchors.centerIn: parent
                    width: parent.width - 8
                    horizontalAlignment: Text.AlignHCenter
                    text: episodeTile.modelData.number
                    color: episodeTile.current && panel.theme
                        ? panel.theme.textPrimary
                        : (episodeTile.watched && panel.theme
                            ? panel.theme.textMuted
                            : (panel.theme ? panel.theme.textSecondary : "transparent"))
                    font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                    font.bold: episodeTile.current
                    elide: Text.ElideRight
                }

                Label {
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.topMargin: 2
                    anchors.rightMargin: 4
                    visible: episodeTile.watched
                    text: "✓"
                    color: panel.theme ? panel.theme.accent : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontCaption - 1 : 10
                    font.bold: true
                }

                ToolTip.visible: episodeHover.hovered
                ToolTip.delay: 350
                ToolTip.text: panel.episodeTitle(episodeTile.modelData)
                    + (episodeTile.unaired ? " · 未开播" : "")
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: panel.sourceMode
            spacing: panel.theme ? panel.theme.gapSm : 8

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
                spacing: panel.theme ? panel.theme.gapSm : 8

                PlayerIconButton {
                    Layout.preferredWidth: 26
                    Layout.preferredHeight: 26
                    Layout.alignment: Qt.AlignVCenter
                    theme: panel.theme
                    iconName: "chevron-left"
                    iconSize: 16
                    iconColor: panel.theme ? panel.theme.textSecondary : "transparent"
                    hoverColor: panel.theme ? panel.theme.hover : "transparent"
                    pressedColor: panel.theme ? panel.theme.selected : "transparent"
                    Accessible.name: qsTr("返回选集")
                    onClicked: panel.sourceMode = false
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    text: qsTr("选择播放线路")
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                    font.bold: true
                    elide: Text.ElideRight
                }

                PlayerIconButton {
                    Layout.preferredWidth: 26
                    Layout.preferredHeight: 26
                    Layout.alignment: Qt.AlignVCenter
                    theme: panel.theme
                    iconName: "refresh"
                    iconSize: 16
                    iconColor: panel.theme ? panel.theme.textSecondary : "transparent"
                    hoverColor: panel.theme ? panel.theme.hover : "transparent"
                    pressedColor: panel.theme ? panel.theme.selected : "transparent"
                    enabled: !panel.searchBusy
                    Accessible.name: qsTr("重新搜索本集资源")
                    onClicked: panel.sourcesRequested()
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
                spacing: panel.theme ? panel.theme.gapSm : 8

                Rectangle {
                    Layout.preferredWidth: 6
                    Layout.preferredHeight: 6
                    Layout.alignment: Qt.AlignVCenter
                    radius: 3
                    color: panel.theme ? panel.theme.accent : "transparent"
                }

                Label {
                    Layout.alignment: Qt.AlignVCenter
                    text: qsTr("当前线路")
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    text: panel.currentSourceText
                    color: panel.theme ? panel.theme.textSecondary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                    elide: Text.ElideRight
                }

                Label {
                    Layout.alignment: Qt.AlignVCenter
                    visible: text.length > 0
                    text: panel.sourceCountText
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
                Layout.preferredHeight: 1
                color: panel.theme ? panel.theme.hairline : "transparent"
            }

            Label {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
                visible: panel.searchBusy
                    || (panel.sources.length === 0 && panel.sourceIssueCount === 0)
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
                text: panel.searchBusy
                    ? "正在搜索本集资源…"
                    : (panel.backend && panel.backend.resolving
                        ? "正在解析资源…"
                        : (panel.searchFailed && panel.searchMessage.length > 0
                            ? panel.searchMessage : "暂无可用资源"))
                color: panel.searchFailed && panel.searchMessage.length > 0
                    ? (panel.theme ? panel.theme.danger : "transparent")
                    : (panel.theme ? panel.theme.textMuted : "transparent")
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                wrapMode: Text.Wrap
            }

            Rectangle {
                id: sourceCard
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
                visible: (panel.sources.length > 0 || panel.sourceIssueCount > 0)
                    && !panel.searchBusy
                color: panel.sourceCardBg
                radius: panel.theme ? panel.theme.radiusSurface : 8
                border.width: 1
                border.color: panel.theme ? panel.theme.hairline : "transparent"
                clip: true

                onVisibleChanged: {
                    if (visible)
                        Qt.callLater(panel.ensureActiveSourceVisible)
                }

                ListView {
                    id: sourceList
                    anchors.fill: parent
                    anchors.margins: 1
                    clip: true
                    spacing: 0
                    model: panel.sourceRows
                    boundsBehavior: Flickable.StopAtBounds

                    onHeightChanged: panel.ensureActiveSourceVisible()

                    ScrollBar.vertical: KScrollBar { theme: panel.theme }

                    delegate: Item {
                        id: sourceRow

                        required property var modelData

                        readonly property bool group: modelData.rowType === "group"
                        readonly property bool issue: modelData.rowType === "issue"
                        readonly property bool activeGroup: group
                            && !!modelData.activeGroup
                        readonly property string subjectUrl: group
                            ? panel.sourcePageUrl(modelData.subjectUrl) : ""
                        readonly property bool hasSubjectUrl: subjectUrl.length > 0
                        readonly property bool active: !group && !issue
                            && !!modelData.active
                        readonly property bool failed: !group && !issue
                            && !!modelData.failed
                        readonly property bool showDivider: !!modelData.divider
                        readonly property real groupHeight:
                            10 + groupHeader.height + 7 + lineFlow.height + 10
                        readonly property real contentHeight:
                            group ? groupHeight : (issue ? 58 : 54)
                        readonly property real chipMaxWidth:
                            Math.max(0, width - 38 - 12)

                        width: ListView.view.width
                        height: contentHeight + (showDivider ? 1 : 0)
                        opacity: failed ? 0.45 : 1

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            height: sourceRow.groupHeight
                            visible: sourceRow.activeGroup
                            color: panel.sourceGroupCurrentBg
                        }

                        Item {
                            id: groupContent
                            width: parent.width
                            height: sourceRow.groupHeight
                            visible: sourceRow.group

                            RowLayout {
                                id: groupHeader
                                objectName: "sourceGroupHeader"
                                x: 10
                                y: 10
                                width: parent.width - 22
                                height: 24
                                spacing: 8

                                Accessible.role: sourceRow.hasSubjectUrl
                                    ? Accessible.Button : Accessible.StaticText
                                Accessible.name: sourceRow.hasSubjectUrl
                                    ? qsTr("打开来源页 ") + String(
                                        sourceRow.modelData.label || "")
                                    : String(sourceRow.modelData.label || "")
                                Accessible.onPressAction: {
                                    if (sourceRow.hasSubjectUrl)
                                        panel.openSourcePage(sourceRow.subjectUrl)
                                }

                                HoverHandler {
                                    id: groupHeaderHover
                                    enabled: sourceRow.hasSubjectUrl
                                    cursorShape: Qt.PointingHandCursor
                                }

                                TapHandler {
                                    enabled: sourceRow.hasSubjectUrl
                                    onTapped: panel.openSourcePage(
                                        sourceRow.subjectUrl)
                                }

                                Rectangle {
                                    id: sourceIconChip
                                    readonly property bool hasIcon:
                                        sourceIcon.status === Image.Ready
                                        && sourceIcon.implicitWidth > 1
                                        && sourceIcon.implicitHeight > 1

                                    Layout.preferredWidth: 20
                                    Layout.preferredHeight: 20
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: 5
                                    color: panel.theme
                                        ? panel.theme.chipSurface : "transparent"
                                    border.width: 1
                                    border.color: sourceRow.activeGroup
                                        && panel.theme
                                        ? Qt.rgba(panel.theme.accent.r,
                                                  panel.theme.accent.g,
                                                  panel.theme.accent.b, 0.36)
                                        : (panel.theme
                                            ? panel.theme.hairline : "transparent")
                                    clip: true

                                    Image {
                                        id: sourceIcon
                                        anchors.fill: parent
                                        source: panel.sourceIconUrl(
                                            sourceRow.modelData.iconUrl)
                                        fillMode: Image.PreserveAspectFit
                                        sourceSize.width: 40
                                        sourceSize.height: 40
                                        asynchronous: true
                                        cache: true
                                        visible: sourceIconChip.hasIcon
                                    }

                                    Label {
                                        anchors.centerIn: parent
                                        visible: !sourceIconChip.hasIcon
                                        text: String(
                                            sourceRow.modelData.label
                                                || "")
                                            .trim().slice(0, 1).toUpperCase()
                                        color: panel.theme
                                            ? panel.theme.textSecondary
                                            : "transparent"
                                        font.pixelSize: panel.theme
                                            ? panel.theme.fontCaption : 11
                                        font.bold: true
                                    }
                                }

                                ElidedLabel {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    text: sourceRow.modelData.label || ""
                                    color: panel.theme
                                        ? panel.theme.textPrimary : "transparent"
                                    opacity: sourceRow.activeGroup ? 1 : 0.86
                                    font.pixelSize: panel.theme
                                        ? panel.theme.fontMeta : 12
                                    font.bold: true
                                    elide: Text.ElideRight
                                }

                                Label {
                                    Layout.alignment: Qt.AlignVCenter
                                    visible: sourceRow.activeGroup
                                    text: qsTr("当前")
                                    color: panel.theme
                                        ? panel.theme.accent : "transparent"
                                    font.pixelSize: panel.theme
                                        ? panel.theme.fontCaption : 11
                                    font.bold: true
                                }

                                Label {
                                    Layout.alignment: Qt.AlignVCenter
                                    visible: !sourceRow.activeGroup
                                    text: (sourceRow.modelData.count || 0) + " 条"
                                    color: panel.theme
                                        ? panel.theme.textMuted : "transparent"
                                    font.pixelSize: panel.theme
                                        ? panel.theme.fontCaption : 11
                                }

                                NavIcon {
                                    Layout.preferredWidth: 12
                                    Layout.preferredHeight: 12
                                    Layout.alignment: Qt.AlignVCenter
                                    visible: sourceRow.hasSubjectUrl
                                    name: "external-link"
                                    color: panel.theme
                                        ? (groupHeaderHover.hovered
                                            ? panel.theme.accent
                                            : panel.theme.textMuted)
                                        : "transparent"
                                }
                            }

                            Flow {
                                id: lineFlow
                                x: 38
                                y: groupHeader.y + groupHeader.height + 7
                                width: parent.width - 38 - 12
                                height: childrenRect.height
                                spacing: 6

                                Repeater {
                                    model: sourceRow.modelData.children || []

                                    delegate: Rectangle {
                                        id: lineChip

                                        required property var modelData

                                        readonly property bool selected:
                                            !!modelData.active
                                            && !modelData.failed
                                        readonly property bool failed:
                                            !!modelData.failed

                                        TextMetrics {
                                            id: chipTextMetrics
                                            font.pixelSize: panel.theme
                                                ? panel.theme.fontMeta : 12
                                            font.bold: lineChip.selected
                                            text: String(
                                                lineChip.modelData.label || "")
                                        }

                                        TextMetrics {
                                            id: chipFailedMetrics
                                            font.pixelSize: panel.theme
                                                ? panel.theme.fontCaption : 11
                                            text: qsTr("不可用")
                                        }

                                        readonly property int hPadding: 10
                                        readonly property int checkSize: 10
                                        readonly property int itemGap: 5
                                        readonly property real idealWidth:
                                            hPadding * 2
                                            + (selected
                                                ? checkSize + itemGap : 0)
                                            + Math.ceil(chipTextMetrics.width) + 4
                                            + (failed
                                                ? itemGap + Math.ceil(
                                                    chipFailedMetrics.width)
                                                : 0)

                                        width: Math.min(
                                            idealWidth, sourceRow.chipMaxWidth)
                                        height: 26
                                        radius: panel.theme
                                            ? panel.theme.radiusButton : 8
                                        opacity: failed ? 0.45 : 1
                                        color: failed
                                            ? "transparent"
                                            : (selected
                                                ? (panel.theme
                                                    ? panel.theme.selected
                                                    : "transparent")
                                                : (chipHover.hovered
                                                    ? panel.sourceChipHoverBg
                                                    : panel.sourceChipBg))
                                        border.width: selected ? 1 : 0
                                        border.color: panel.theme
                                            ? Qt.rgba(
                                                panel.theme.accent.r,
                                                panel.theme.accent.g,
                                                panel.theme.accent.b, 0.58)
                                            : "transparent"

                                        Behavior on color {
                                            ColorAnimation {
                                                duration: panel.theme
                                                    ? panel.theme.motionFast
                                                    : 120
                                            }
                                        }

                                        HoverHandler {
                                            id: chipHover
                                            cursorShape: lineChip.failed
                                                ? Qt.ArrowCursor
                                                : Qt.PointingHandCursor
                                        }

                                        TapHandler {
                                            enabled: !lineChip.failed
                                            onTapped: {
                                                if (lineChip.selected) {
                                                    panel.sourceMode = false
                                                } else {
                                                    panel.sourceRequested(
                                                        lineChip.modelData.index)
                                                }
                                            }
                                        }

                                        RowLayout {
                                            anchors.fill: parent
                                            anchors.leftMargin: lineChip.hPadding
                                            anchors.rightMargin: lineChip.hPadding
                                            spacing: lineChip.itemGap

                                            NavIcon {
                                                Layout.preferredWidth:
                                                    lineChip.checkSize
                                                Layout.preferredHeight:
                                                    lineChip.checkSize
                                                Layout.alignment:
                                                    Qt.AlignVCenter
                                                visible: lineChip.selected
                                                name: "check"
                                                color: panel.theme
                                                    ? panel.theme.accent
                                                    : "transparent"
                                            }

                                            ElidedLabel {
                                                Layout.fillWidth: true
                                                Layout.alignment:
                                                    Qt.AlignVCenter
                                                text: String(
                                                    lineChip.modelData.label
                                                        || "")
                                                color: panel.theme
                                                    ? panel.theme.textPrimary
                                                    : "transparent"
                                                opacity: lineChip.selected
                                                    ? 1 : 0.88
                                                font.pixelSize: panel.theme
                                                    ? panel.theme.fontMeta : 12
                                                font.bold: lineChip.selected
                                                elide: Text.ElideRight
                                            }

                                            Label {
                                                Layout.alignment:
                                                    Qt.AlignVCenter
                                                visible: lineChip.failed
                                                text: qsTr("不可用")
                                                color: panel.theme
                                                    ? panel.theme.textMuted
                                                    : "transparent"
                                                font.pixelSize: panel.theme
                                                    ? panel.theme.fontCaption
                                                    : 11
                                            }
                                        }

                                        Accessible.role: Accessible.RadioButton
                                        Accessible.checkable: true
                                        Accessible.checked: lineChip.selected
                                        Accessible.name: String(
                                            lineChip.modelData.groupLabel || "")
                                            + " / " + String(
                                                lineChip.modelData.label || "")
                                            + (lineChip.failed ? "，不可用" : "")
                                        Accessible.onPressAction: {
                                            if (lineChip.failed)
                                                return
                                            if (lineChip.selected) {
                                                panel.sourceMode = false
                                            } else {
                                                panel.sourceRequested(
                                                    lineChip.modelData.index)
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        Item {
                            id: issueRow
                            objectName: sourceRow.issue ? "sourceIssueRow" : ""
                            width: parent.width
                            height: sourceRow.contentHeight
                            visible: sourceRow.issue

                            Accessible.role: Accessible.StaticText
                            Accessible.name: sourceRow.issue
                                ? String(sourceRow.modelData.label || "")
                                    + "，" + String(
                                        sourceRow.modelData.statusText || "")
                                : ""

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 18
                                anchors.rightMargin: 12
                                spacing: 8

                                Rectangle {
                                    Layout.preferredWidth: 6
                                    Layout.preferredHeight: 6
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: 3
                                    color: !panel.theme ? "transparent"
                                        : (sourceRow.modelData.kind
                                                === "needsVerification"
                                            ? panel.theme.accent
                                            : (sourceRow.modelData.kind
                                                    === "empty"
                                                ? panel.theme.textMuted
                                                : panel.theme.danger))
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    spacing: 1

                                    ElidedLabel {
                                        Layout.fillWidth: true
                                        text: sourceRow.modelData.label || ""
                                        color: panel.theme
                                            ? panel.theme.textSecondary
                                            : "transparent"
                                        font.pixelSize: panel.theme
                                            ? panel.theme.fontMeta : 12
                                        elide: Text.ElideRight
                                    }

                                    ElidedLabel {
                                        Layout.fillWidth: true
                                        visible: text.length > 0
                                        text: sourceRow.modelData.detail || ""
                                        color: panel.theme
                                            ? panel.theme.textMuted
                                            : "transparent"
                                        font.pixelSize: panel.theme
                                            ? panel.theme.fontCaption : 11
                                        elide: Text.ElideRight
                                    }
                                }

                                Rectangle {
                                    Layout.alignment: Qt.AlignVCenter
                                    implicitWidth: issueBadgeText.implicitWidth + 14
                                    implicitHeight: 22
                                    radius: 6
                                    color: sourceRow.modelData.kind
                                            === "needsVerification"
                                        ? (panel.theme
                                            ? panel.theme.selected : "transparent")
                                        : (panel.theme
                                            ? panel.theme.chipSurface : "transparent")
                                    border.width: 1
                                    border.color: sourceRow.modelData.kind
                                            === "needsVerification"
                                        ? (panel.theme ? Qt.rgba(
                                            panel.theme.accent.r,
                                            panel.theme.accent.g,
                                            panel.theme.accent.b, 0.36)
                                            : "transparent")
                                        : (panel.theme
                                            ? panel.theme.hairline : "transparent")

                                    Label {
                                        id: issueBadgeText
                                        anchors.centerIn: parent
                                        text: sourceRow.modelData.statusText || ""
                                        color: sourceRow.modelData.kind
                                                === "needsVerification"
                                            ? (panel.theme
                                                ? panel.theme.accentText
                                                : "transparent")
                                            : (panel.theme
                                                ? panel.theme.textSecondary
                                                : "transparent")
                                        font.pixelSize: panel.theme
                                            ? panel.theme.fontCaption : 11
                                        font.bold: sourceRow.modelData.kind
                                            === "needsVerification"
                                    }
                                }
                            }
                        }

                        Item {
                            id: flatRow
                            width: parent.width
                            height: 54
                            visible: !sourceRow.group && !sourceRow.issue

                            Rectangle {
                                anchors.fill: parent
                                anchors.leftMargin: 5
                                anchors.rightMargin: 5
                                anchors.topMargin: 1
                                anchors.bottomMargin: 1
                                radius: panel.theme
                                    ? panel.theme.radiusControl : 5
                                color: sourceRow.failed
                                    ? "transparent"
                                    : (sourceRow.active
                                        ? (panel.theme
                                            ? panel.theme.selected
                                            : "transparent")
                                        : (flatHover.hovered && panel.theme
                                            ? panel.theme.hover
                                            : "transparent"))

                                Behavior on color {
                                    ColorAnimation {
                                        duration: panel.theme
                                            ? panel.theme.motionFast : 120
                                    }
                                }
                            }

                            Rectangle {
                                visible: sourceRow.active && !sourceRow.failed
                                width: 3
                                height: 24
                                radius: 1.5
                                anchors.left: parent.left
                                anchors.leftMargin: 8
                                anchors.verticalCenter: parent.verticalCenter
                                color: panel.theme
                                    ? panel.theme.accent : "transparent"
                            }

                            HoverHandler {
                                id: flatHover
                                cursorShape: sourceRow.failed
                                    ? Qt.ArrowCursor : Qt.PointingHandCursor
                            }

                            TapHandler {
                                enabled: !sourceRow.failed
                                onTapped: {
                                    if (sourceRow.active) {
                                        panel.sourceMode = false
                                    } else {
                                        panel.sourceRequested(
                                            sourceRow.modelData.index)
                                    }
                                }
                            }

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 18
                                anchors.rightMargin: 12
                                spacing: 8

                                Rectangle {
                                    Layout.preferredWidth: 14
                                    Layout.preferredHeight: 14
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: 7
                                    color: "transparent"
                                    border.width: sourceRow.active
                                        && !sourceRow.failed ? 1.8 : 1.3
                                    border.color: panel.theme
                                        ? (sourceRow.active
                                                && !sourceRow.failed
                                            ? panel.theme.accent
                                            : Qt.rgba(
                                                panel.theme.textPrimary.r,
                                                panel.theme.textPrimary.g,
                                                panel.theme.textPrimary.b,
                                                sourceRow.failed
                                                    ? 0.18 : 0.30))
                                        : "transparent"

                                    Rectangle {
                                        anchors.centerIn: parent
                                        width: 6
                                        height: 6
                                        radius: 3
                                        visible: sourceRow.active
                                            && !sourceRow.failed
                                        color: panel.theme
                                            ? panel.theme.accent : "transparent"
                                    }
                                }

                                ElidedLabel {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    text: sourceRow.modelData.label || ""
                                    color: panel.theme
                                        ? panel.theme.textPrimary
                                        : "transparent"
                                    opacity: sourceRow.active ? 1 : 0.88
                                    font.pixelSize: panel.theme
                                        ? panel.theme.fontMeta : 12
                                    font.bold: sourceRow.active
                                    wrapMode: Text.Wrap
                                    maximumLineCount: 2
                                    elide: Text.ElideRight
                                }

                                Label {
                                    Layout.alignment: Qt.AlignVCenter
                                    visible: sourceRow.failed
                                    text: qsTr("不可用")
                                    color: panel.theme
                                        ? panel.theme.textMuted : "transparent"
                                    font.pixelSize: panel.theme
                                        ? panel.theme.fontCaption : 11
                                }
                            }
                        }

                        Rectangle {
                            visible: sourceRow.showDivider
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: panel.theme
                                ? panel.theme.hairline : "transparent"
                        }
                    }
                }
            }
        }
    }

    function sourceStatusLabel(kind) {
        if (kind === "needsVerification")
            return "需验证"
        if (kind === "empty")
            return "未找到"
        if (kind === "timeout")
            return "超时"
        return "失败"
    }

    function buildSourceIssues(statuses) {
        if (!Array.isArray(statuses))
            return []
        var issues = []
        for (var i = 0; i < statuses.length; ++i) {
            var item = statuses[i]
            if (!item)
                continue
            var kind = String(item.kind || "")
            var name = String(item.name || "").trim()
            if (kind.length === 0 || kind === "found" || name.length === 0)
                continue
            issues.push({
                rowType: "issue",
                rowKey: "issue:" + name,
                label: name,
                kind: kind,
                detail: String(item.detail || ""),
                statusText: sourceStatusLabel(kind),
                active: false,
                failed: false,
                index: -1
            })
        }
        return issues
    }

    function buildSourceRows(items, issues) {
        if (!Array.isArray(items))
            items = []
        var entries = []
        var groups = {}
        for (var i = 0; i < items.length; ++i) {
            var item = items[i]
            if (!item)
                continue
            var groupKey = String(item.groupKey || "").trim()
            var index = item.index !== undefined ? item.index : i
            if (groupKey.length === 0) {
                entries.push({
                    rowType: "item",
                    flat: true,
                    label: String(item.label || ""),
                    active: !!item.active,
                    failed: !!item.failed,
                    index: index
                })
                continue
            }
            var slot = "g:" + groupKey
            var group = groups[slot]
            if (!group) {
                group = {
                    rowType: "group",
                    groupKey: groupKey,
                    label: String(item.groupLabel || "").trim() || "流媒体源",
                    iconUrl: String(item.iconUrl || ""),
                    subjectUrl: "",
                    activeGroup: false,
                    children: []
                }
                groups[slot] = group
                entries.push(group)
            }
            if (group.iconUrl.length === 0 && item.iconUrl)
                group.iconUrl = String(item.iconUrl)
            if (group.subjectUrl.length === 0) {
                var subjectUrl = sourcePageUrl(item.subjectUrl)
                if (subjectUrl.length > 0)
                    group.subjectUrl = subjectUrl
            }
            var active = !!item.active
            var failed = !!item.failed
            if (active && !failed)
                group.activeGroup = true
            group.children.push({
                groupLabel: String(item.groupLabel || "").trim() || "流媒体源",
                label: channelName(item.channel || item.label || ""),
                active: active,
                failed: failed,
                index: index
            })
        }
        var rows = []
        for (var e = 0; e < entries.length; ++e) {
            var entry = entries[e]
            if (entry.rowType === "group")
                entry.count = entry.children.length
            entry.divider = e < entries.length - 1
            rows.push(entry)
        }
        if (Array.isArray(issues)) {
            for (var issueIndex = 0; issueIndex < issues.length; ++issueIndex) {
                var issue = issues[issueIndex]
                if (!issue)
                    continue
                issue.divider = issueIndex < issues.length - 1
                rows.push(issue)
            }
        }
        return rows
    }
}

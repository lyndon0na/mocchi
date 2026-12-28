pragma ComponentBehavior: Bound

import QtQuick
import io.ani 1.0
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
    property bool searchBusy: false
    property bool searchFailed: false
    property string searchMessage: ""
    property bool commentsMode: false
    // 资源模式：选集列表临时被候选资源列表覆盖，选完自动回到选集。
    property bool sourceMode: false
    readonly property var sourceRows: buildSourceRows(sources)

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
        if (sourceMode)
            commentsMode = false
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

    function ensureCurrentVisible() {
        if (currentIndex < 0 || episodeList.height <= 0)
            return
        Qt.callLater(function () {
            episodeList.positionViewAtIndex(currentIndex, ListView.Center)
        })
    }

    onCurrentIndexChanged: ensureCurrentVisible()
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

                Label {
                    Layout.fillWidth: true
                    text: panel.subjectTitle
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                    font.bold: true
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                Label {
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

                Label {
                    Layout.fillWidth: true
                    text: panel.currentTitle.length > 0
                        ? panel.currentTitle : (panel.searchBusy ? "正在搜索本集资源…" : "暂无剧集标题")
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                Label {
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

                        Label {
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

            Item { Layout.fillWidth: true }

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
        }

        ListView {
            id: episodeList
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !panel.commentsMode && !panel.sourceMode
            clip: true
            spacing: 2
            model: panel.mainEpisodes
            boundsBehavior: Flickable.StopAtBounds

            onHeightChanged: panel.ensureCurrentVisible()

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

                        Label {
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

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: panel.sourceMode
            spacing: panel.theme ? panel.theme.gapSm : 8

            Label {
                text: "选择资源"
                color: panel.theme ? panel.theme.textPrimary : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                font.bold: true
            }

            Label {
                text: panel.sources.length > 0
                    ? panel.sources.length + " 条" : ""
                color: panel.theme ? panel.theme.textMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            Item { Layout.fillWidth: true }
        }

        Label {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: panel.sourceMode
                && (panel.sources.length === 0 || panel.searchBusy)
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

        ListView {
            id: sourceList
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: panel.sourceMode && panel.sources.length > 0
                && !panel.searchBusy
            clip: true
            spacing: 2
            model: panel.sourceRows
            boundsBehavior: Flickable.StopAtBounds

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Rectangle {
                id: sourceRow

                required property var modelData

                readonly property bool header: modelData.rowType === "group"
                readonly property bool active: !header && !!modelData.active

                width: ListView.view.width
                height: header ? 26 : 40
                radius: header ? 0 : (panel.theme ? panel.theme.radiusControl : 5)
                color: header
                    ? "transparent"
                    : (active
                        ? (panel.theme ? panel.theme.selected : "transparent")
                        : (sourceHover.hovered && panel.theme
                            ? panel.theme.hover : "transparent"))

                HoverHandler {
                    id: sourceHover
                    cursorShape: sourceRow.header
                        ? Qt.ArrowCursor : Qt.PointingHandCursor
                }

                TapHandler {
                    enabled: !sourceRow.header
                    onTapped: {
                        if (sourceRow.active) {
                            panel.sourceMode = false
                        } else {
                            panel.sourceRequested(sourceRow.modelData.index)
                        }
                    }
                }

                RowLayout {
                    anchors.left: parent.left
                    anchors.leftMargin: panel.theme ? panel.theme.gapSm : 8
                    anchors.right: parent.right
                    anchors.rightMargin: panel.theme
                        ? panel.theme.gapSm + panel.theme.gapMd : 20
                    anchors.verticalCenter: parent.verticalCenter
                    visible: sourceRow.header
                    spacing: 6

                    Rectangle {
                        id: sourceIconChip
                        readonly property bool hasIcon:
                            sourceIcon.status === Image.Ready
                            && sourceIcon.implicitWidth > 1
                            && sourceIcon.implicitHeight > 1

                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        Layout.alignment: Qt.AlignVCenter
                        radius: 4
                        color: panel.theme ? panel.theme.chipSurface : "transparent"
                        clip: true

                        Image {
                            id: sourceIcon
                            anchors.fill: parent
                            source: panel.sourceIconUrl(modelData.iconUrl)
                            fillMode: Image.PreserveAspectFit
                            sourceSize.width: 32
                            sourceSize.height: 32
                            asynchronous: true
                            cache: true
                            visible: sourceIconChip.hasIcon
                        }

                        Label {
                            anchors.centerIn: parent
                            visible: !sourceIconChip.hasIcon
                            text: String(modelData.label || "").trim().slice(0, 1).toUpperCase()
                            color: panel.theme ? panel.theme.textSecondary : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                            font.bold: true
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        text: modelData.label
                        color: panel.theme ? panel.theme.textMuted : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                        font.bold: true
                        elide: Text.ElideRight
                    }
                }

                RowLayout {
                    visible: !sourceRow.header
                    anchors.fill: parent
                    anchors.leftMargin: (panel.theme ? panel.theme.gapSm : 8)
                        + (modelData.indent ? 14 : 0)
                    anchors.rightMargin: panel.theme
                        ? panel.theme.gapSm + panel.theme.gapMd : 20
                    spacing: panel.theme ? panel.theme.gapSm : 8

                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 1

                        Label {
                            Layout.fillWidth: true
                            text: sourceRow.modelData.label
                            color: panel.theme ? panel.theme.textPrimary : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: String(sourceRow.modelData.detail || "").length > 0
                            text: String(sourceRow.modelData.detail || "")
                            color: panel.theme ? panel.theme.textMuted : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        text: sourceRow.active ? "✓" : ""
                        color: panel.theme ? panel.theme.accent : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        visible: sourceRow.active
                    }
                }
            }
        }
    }

    function buildSourceRows(items) {
        if (!Array.isArray(items))
            return []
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
                    label: String(item.label || ""),
                    detail: "",
                    active: !!item.active,
                    index: index,
                    indent: false
                })
                continue
            }
            var slot = "g:" + groupKey
            var group = groups[slot]
            if (!group) {
                group = {
                    rowType: "group",
                    label: String(item.groupLabel || "流媒体源"),
                    iconUrl: String(item.iconUrl || ""),
                    children: []
                }
                groups[slot] = group
                entries.push(group)
            }
            group.children.push({
                rowType: "item",
                label: String(item.channel || item.label || ""),
                detail: String(item.detail || ""),
                active: !!item.active,
                index: index,
                indent: true
            })
        }
        var rows = []
        for (var e = 0; e < entries.length; ++e) {
            var entry = entries[e]
            if (entry.rowType === "group") {
                rows.push({
                    rowType: "group",
                    label: entry.label,
                    iconUrl: entry.iconUrl
                })
                for (var c = 0; c < entry.children.length; ++c)
                    rows.push(entry.children[c])
            } else {
                rows.push(entry)
            }
        }
        return rows
    }
}

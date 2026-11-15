import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var theme
    property var source
    property var backend
    property int subjectId: 0
    property var subject: null
    property var episodes: []
    property var shownEpisodes: []
    property var episodeStates: ({})
    property var metaItems: []
    property var tagItems: []
    property int activeType: 0
    property string lastSubjectJson: ""
    property string lastEpisodesJson: ""
    property string lastEpisodeStatesJson: ""
    property string commentDraft: ""
    property string lastComment: ""
    property var batchOptions: []
    property int batchIndex: 0
    property var episodeRequest: null
    property bool autoPlayPending: false
    property bool episodeSearchBusy: false
    property bool episodeSearchFailed: false
    property string episodeSearchMessage: ""
    signal back()
    signal playRequested()
    signal nextEpisodeReady(var item)

    readonly property var tabs: [
        { label: "本篇", value: 0 },
        { label: "SP", value: 1 },
        { label: "OP", value: 2 },
        { label: "ED", value: 3 },
        { label: "其他", value: -1 }
    ]

    readonly property var collectionTypes: [
        { label: "想看", value: 1 },
        { label: "在看", value: 3 },
        { label: "看过", value: 2 },
        { label: "搁置", value: 4 },
        { label: "抛弃", value: 5 }
    ]

    function parseObject(text) {
        try {
            var value = JSON.parse(text || "null")
            return value && typeof value === "object" ? value : null
        } catch (error) {
            return null
        }
    }

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function refreshSubject() {
        subject = parseObject(bangumi.subjectJson)
        if (!subject) {
            metaItems = []
            tagItems = []
            return
        }
        var meta = []
        if (subject.total_episodes > 0)
            meta.push(subject.total_episodes + " 集")
        if (subject.date)
            meta.push(subject.date)
        if (subject.platform)
            meta.push(subject.platform)
        if (subject.score > 0)
            meta.push(subject.score.toFixed(1) + " 分")
        if (subject.rank > 0)
            meta.push("排名 " + subject.rank)
        metaItems = meta

        var tags = []
        if (Array.isArray(subject.tags))
            tags = tags.concat(subject.tags)
        if (Array.isArray(subject.meta_tags))
            tags = tags.concat(subject.meta_tags)
        tagItems = tags.slice(0, 24)
    }

    function refreshEpisodes() {
        episodes = parseItems(bangumi.episodesJson)
        refreshShown()
    }

    function refreshEpisodeStates() {
        var value = parseObject(bangumi.episodeStatesJson)
        episodeStates = value || ({})
        refreshBatchOptions()
    }

    function refreshShown() {
        if (activeType === -1) {
            shownEpisodes = episodes.filter(function (item) {
                return item.ep_type >= 4
            })
        } else {
            shownEpisodes = episodes.filter(function (item) {
                return item.ep_type === activeType
            })
        }
        refreshBatchOptions()
    }

    function refreshBatchOptions() {
        var options = []
        if (activeType === 0) {
            for (var i = 0; i < shownEpisodes.length; i++) {
                var item = shownEpisodes[i]
                if (item.ep_type !== 0)
                    continue
                options.push({
                    label: "第 " + item.number + " 集",
                    id: item.id,
                    watched: page.episodeStates[item.id] === 2
                })
            }
        }
        var previousId = batchIndex >= 0 && batchIndex < batchOptions.length
            ? batchOptions[batchIndex].id : 0
        var nextIndex = 0
        if (previousId > 0) {
            for (var j = 0; j < options.length; j++) {
                if (options[j].id === previousId)
                    nextIndex = j
            }
        } else {
            for (var k = 0; k < options.length; k++) {
                if (!options[k].watched) {
                    nextIndex = k
                    break
                }
            }
        }
        batchOptions = options
        batchIndex = options.length > 0
            ? Math.max(0, Math.min(nextIndex, options.length - 1)) : 0
    }

    function moveBatch(delta) {
        if (batchOptions.length === 0)
            return
        batchIndex = Math.max(0, Math.min(batchIndex + delta, batchOptions.length - 1))
    }

    function load() {
        if (subjectId <= 0)
            return
        bangumi.loadSubject(subjectId)
        bangumi.loadEpisodes(subjectId, 0)
    }

    function syncFromBackend() {
        if (bangumi.subjectJson !== lastSubjectJson) {
            lastSubjectJson = bangumi.subjectJson
            refreshSubject()
        }
        if (bangumi.episodesJson !== lastEpisodesJson) {
            lastEpisodesJson = bangumi.episodesJson
            refreshEpisodes()
        }
        if (bangumi.episodeStatesJson !== lastEpisodeStatesJson) {
            lastEpisodeStatesJson = bangumi.episodeStatesJson
            refreshEpisodeStates()
        }
        if (bangumi.subjectComment !== lastComment) {
            lastComment = bangumi.subjectComment
            commentDraft = bangumi.subjectComment
            if (commentField)
                commentField.text = bangumi.subjectComment
        }
    }

    function saveComment() {
        var text = commentDraft.trim()
        if (text === bangumi.subjectComment)
            return
        bangumi.setSubjectComment(text)
    }

    function episodeNumber(item) {
        return item.ep > 0 ? Math.round(item.ep) : Math.round(item.sort || 0)
    }

    function isUnaired(item) {
        return !!item.airdate
            && item.airdate > Qt.formatDate(new Date(), "yyyy-MM-dd")
    }

    function episodeLabel(item) {
        return item.type_label === "本篇"
            ? "第 " + item.number + " 集"
            : item.type_label + " " + item.number
    }

    function subjectTitles() {
        var titles = []
        if (subject) {
            if (subject.title)
                titles.push(subject.title)
            if (subject.name && titles.indexOf(subject.name) < 0)
                titles.push(subject.name)
            if (subject.name_cn && titles.indexOf(subject.name_cn) < 0)
                titles.push(subject.name_cn)
        }
        return titles
    }

    function openEpisode(item) {
        if (!item)
            return
        var number = episodeNumber(item)
        episodeDialog.subjectId = subjectId
        episodeDialog.subjectTitle = subject ? subject.title : ""
        episodeDialog.subjectCover = subject ? subject.cover : ""
        episodeDialog.episodeNumber = number
        episodeDialog.episodeType = item.ep_type
        episodeDialog.episodeId = item.id
        episodeDialog.episodeLabel = episodeLabel(item)
        episodeDialog.titles = subjectTitles()
        if (item.ep_type !== 0) {
            episodeDialog.searchOnOpen = true
            episodeDialog.open()
            return
        }
        startAutoPlay(number, episodeDialog.episodeLabel, episodeDialog.titles, item.id)
    }

    function startAutoPlay(number, label, titles, episodeId) {
        var title = subject ? subject.title : ""
        var playTitle = title.length > 0 ? title + " · " + label : label
        episodeRequest = {
            subjectId: subjectId,
            episode: number,
            episodeId: episodeId === undefined ? 0 : episodeId,
            subjectTitle: title,
            episodeLabel: label,
            cover: subject ? subject.cover : "",
            titles: titles,
            playTitle: playTitle
        }
        autoPlayPending = true
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集片源…"
        source.search(subjectId, number, JSON.stringify(titles))
        playRequested()
    }

    function finishAutoPlay() {
        if (!autoPlayPending || !source || source.busy)
            return
        if (!episodeRequest
                || source.subjectId !== episodeRequest.subjectId
                || source.episode !== episodeRequest.episode)
            return
        var request = episodeRequest
        autoPlayPending = false
        episodeSearchBusy = false
        if (source.error.length > 0) {
            episodeSearchFailed = true
            episodeSearchMessage = source.error
            return
        }
        var candidates = parseItems(source.releasesJson)
        if (candidates.length === 0) {
            episodeSearchFailed = true
            episodeSearchMessage = source.note.length > 0
                ? source.note
                : "没有找到本集资源"
            return
        }
        episodeSearchFailed = false
        episodeSearchMessage = ""
        backend.playBest(source.releasesJson, request.playTitle, request.subjectId,
                         request.episode, 0, request.subjectTitle,
                         request.episodeLabel, request.cover, request.episodeId)
    }

    function retryEpisodePlay() {
        if (!episodeRequest || !source || source.busy)
            return
        var request = episodeRequest
        autoPlayPending = true
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集片源…"
        source.search(request.subjectId, request.episode, JSON.stringify(request.titles))
    }

    function cancelAutoPlay() {
        var pending = autoPlayPending
        autoPlayPending = false
        episodeSearchBusy = false
        episodeSearchFailed = false
        episodeSearchMessage = ""
        if (pending && source)
            source.clear()
    }

    function openEpisodeSourceDialog() {
        if (!episodeRequest)
            return
        episodeDialog.subjectId = episodeRequest.subjectId
        episodeDialog.subjectTitle = episodeRequest.subjectTitle
        episodeDialog.subjectCover = episodeRequest.cover
        episodeDialog.episodeNumber = episodeRequest.episode
        episodeDialog.episodeType = 0
        episodeDialog.episodeId = episodeRequest.episodeId || 0
        episodeDialog.episodeLabel = episodeRequest.episodeLabel
        episodeDialog.titles = episodeRequest.titles
        episodeDialog.searchOnOpen = false
        episodeDialog.open()
    }

    function markPlaybackWatched(targetSubjectId, episodeId) {
        if (!backend.autoMarkWatched || targetSubjectId <= 0 || episodeId <= 0)
            return
        if (targetSubjectId === page.subjectId && page.episodeStates[episodeId] === 2)
            return
        bangumi.markEpisodeWatched(targetSubjectId, episodeId)
    }

    function nextEpisodeFor(targetSubjectId, episode, episodeType) {
        if (targetSubjectId !== page.subjectId || episodeType !== 0)
            return null
        var main = episodes.filter(function (item) {
            return item.ep_type === 0 && (item.ep > 0 || item.sort > 0)
        })
        main.sort(function (left, right) {
            var leftSort = left.sort > 0 ? left.sort : left.ep
            var rightSort = right.sort > 0 ? right.sort : right.ep
            return leftSort - rightSort
        })
        var index = -1
        for (var i = 0; i < main.length; i++) {
            if (Math.abs(episodeNumber(main[i]) - episode) < 0.01) {
                index = i
                break
            }
        }
        if (index < 0 || index + 1 >= main.length)
            return null
        var next = main[index + 1]
        if (next.airdate && next.airdate > Qt.formatDate(new Date(), "yyyy-MM-dd"))
            return null
        return next
    }

    function handlePlaybackEnded(targetSubjectId, episode, episodeType) {
        if (!backend.autoPlayNext)
            return
        var next = nextEpisodeFor(targetSubjectId, episode, episodeType)
        if (!next)
            return
        nextEpisodeReady({ item: next, label: episodeLabel(next) })
    }

    function playNextEpisode(item) {
        if (!item)
            return
        startAutoPlay(episodeNumber(item), episodeLabel(item), subjectTitles(), item.id)
    }

    onSubjectIdChanged: load()
    onActiveTypeChanged: refreshShown()

    Connections {
        target: bangumi
        function onChanged() {
            page.syncFromBackend()
        }
    }

    Connections {
        target: page.source
        function onChanged() {
            page.finishAutoPlay()
        }
    }

    Component.onCompleted: {
        lastSubjectJson = bangumi.subjectJson
        lastEpisodesJson = bangumi.episodesJson
        lastEpisodeStatesJson = bangumi.episodeStatesJson
        lastComment = bangumi.subjectComment
        commentDraft = bangumi.subjectComment
        refreshSubject()
        refreshEpisodes()
        refreshEpisodeStates()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true

            KFlatButton {
                text: "← 返回"
                theme: page.theme
                onClicked: page.back()
            }

            Label {
                Layout.fillWidth: true
                text: page.subject ? page.subject.title : "番剧详情"
                color: theme.textPrimary
                font.pixelSize: theme.fontHeading
                font.bold: true
                elide: Text.ElideRight
            }

            Label {
                text: bangumi.status
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }
        }

        ErrorBanner {
            Layout.fillWidth: true
            theme: page.theme
            text: bangumi.error
            onDismissed: bangumi.clearError()
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: !page.subject && bangumi.busy
                detail: "正在读取番剧详情…"
                busy: true
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: !page.subject && !bangumi.busy
                title: "没有找到这个条目"
                detail: "可能是网络问题，或条目已不可见。"
                actionText: "重试"
                onAction: page.load()
            }

            Flickable {
                id: flick
                anchors.fill: parent
                visible: page.subject !== null
                clip: true
                contentWidth: width
                contentHeight: content.implicitHeight + 40
                ScrollBar.vertical: ScrollBar { }

                ColumnLayout {
                    id: content
                    x: 28
                    y: 20
                    width: flick.width - 56
                    spacing: theme.gapLg

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: theme.gapLg

                        Rectangle {
                            Layout.preferredWidth: 180
                            Layout.preferredHeight: 256
                            radius: theme.radiusSurface
                            color: theme.base
                            clip: true

                            Image {
                                id: detailCover
                                anchors.fill: parent
                                source: page.subject ? page.subject.cover : ""
                                asynchronous: true
                                cache: true
                                fillMode: Image.PreserveAspectCrop
                                visible: status === Image.Ready
                            }

                            Text {
                                anchors.centerIn: parent
                                visible: !detailCover.visible
                                text: page.subject ? page.subject.title.charAt(0) : "?"
                                color: theme.textMuted
                                font.pixelSize: 44
                                font.bold: true
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: theme.gapSm

                            Label {
                                Layout.fillWidth: true
                                text: page.subject ? page.subject.name_cn || page.subject.name : ""
                                color: theme.textPrimary
                                font.pixelSize: theme.fontDisplay
                                font.bold: true
                                wrapMode: Text.Wrap
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: text.length > 0
                                text: page.subject ? page.subject.name : ""
                                color: theme.textSecondary
                                font.pixelSize: theme.fontSection
                                wrapMode: Text.Wrap
                            }

                            Flow {
                                Layout.fillWidth: true
                                spacing: theme.gapSm

                                Repeater {
                                    model: page.metaItems

                                    delegate: Rectangle {
                                        height: 26
                                        width: metaLabel.implicitWidth + theme.gapMd
                                        radius: 13
                                        color: theme.surfaceRaised

                                        Label {
                                            id: metaLabel
                                            anchors.centerIn: parent
                                            text: modelData
                                            color: theme.textSecondary
                                            font.pixelSize: theme.fontMeta
                                        }
                                    }
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapXs
                                visible: bangumi.loggedIn

                                Label {
                                    text: "收藏"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    Layout.rightMargin: theme.gapXs
                                }

                                Repeater {
                                    model: page.collectionTypes

                                    delegate: Button {
                                        text: modelData.label
                                        Accessible.name: "收藏状态 " + modelData.label
                                        checkable: true
                                        checked: bangumi.subjectCollectionType === modelData.value
                                        enabled: !bangumi.collectionPending
                                        focusPolicy: Qt.NoFocus
                                        font.pixelSize: theme.fontMeta
                                        onClicked: bangumi.setSubjectCollection(modelData.value)
                                    }
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapXs
                                visible: bangumi.loggedIn && bangumi.subjectCollectionType > 0

                                Label {
                                    text: "评分"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    Layout.rightMargin: theme.gapXs
                                }

                                Repeater {
                                    model: 10

                                    delegate: Item {
                                        required property int index

                                        Layout.preferredWidth: 20
                                        Layout.preferredHeight: 20

                                        Accessible.role: Accessible.RadioButton
                                        Accessible.name: "评分 " + (index + 1) + " 分"
                                        Accessible.checkable: true
                                        Accessible.checked: bangumi.subjectRate === index + 1
                                        Accessible.onPressAction: bangumi.setSubjectRating(index + 1)

                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: 14
                                            height: 14
                                            radius: 7
                                            color: (index + 1) <= bangumi.subjectRate
                                                ? theme.accent
                                                : "transparent"
                                            border.width: (index + 1) <= bangumi.subjectRate ? 0 : 1
                                            border.color: dotHover.hovered
                                                ? theme.accent
                                                : theme.hairline
                                        }

                                        HoverHandler {
                                            id: dotHover
                                            cursorShape: Qt.PointingHandCursor
                                        }

                                        ToolTip.visible: dotHover.hovered
                                        ToolTip.text: (index + 1) + " 分"

                                        MouseArea {
                                            anchors.fill: parent
                                            enabled: !bangumi.collectionPending
                                            onClicked: bangumi.setSubjectRating(index + 1)
                                        }
                                    }
                                }

                                Label {
                                    text: bangumi.subjectRate > 0
                                        ? bangumi.subjectRate + " 分"
                                        : "未评分"
                                    color: theme.textSecondary
                                    font.pixelSize: theme.fontMeta
                                    Layout.leftMargin: theme.gapXs
                                }

                                KFlatButton {
                                    visible: bangumi.subjectRate > 0
                                    text: "清除"
                                    Accessible.name: "清除评分"
                                    theme: page.theme
                                    enabled: !bangumi.collectionPending
                                    onClicked: bangumi.setSubjectRating(0)
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapXs
                                visible: bangumi.loggedIn && bangumi.subjectCollectionType > 0

                                Label {
                                    text: "短评"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    Layout.rightMargin: theme.gapXs
                                }

                                TextField {
                                    id: commentField
                                    Layout.fillWidth: true
                                    text: page.commentDraft
                                    placeholderText: "写点短评（最多 380 字）"
                                    maximumLength: 380
                                    selectByMouse: true
                                    enabled: !bangumi.collectionPending
                                    Accessible.name: "短评"
                                    onTextEdited: page.commentDraft = text
                                    onAccepted: page.saveComment()
                                }

                                KFlatButton {
                                    text: "保存"
                                    Accessible.name: "保存短评"
                                    theme: page.theme
                                    enabled: !bangumi.collectionPending
                                             && page.commentDraft.trim() !== bangumi.subjectComment
                                    onClicked: page.saveComment()
                                }
                            }
                        }
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: theme.gapSm

                        Repeater {
                            model: page.tagItems

                            delegate: Rectangle {
                                height: 24
                                width: tagLabel.implicitWidth + theme.gapMd
                                radius: theme.radiusControl
                                color: theme.selected

                                Label {
                                    id: tagLabel
                                    anchors.centerIn: parent
                                    text: modelData
                                    color: theme.accent
                                    font.pixelSize: theme.fontMeta
                                }
                            }
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        text: page.subject ? page.subject.summary || "暂无简介" : ""
                        color: theme.textSecondary
                        font.pixelSize: theme.fontBody
                        wrapMode: Text.Wrap
                        lineHeight: 1.5
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 1
                        color: theme.hairline
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: theme.gapMd

                        Label {
                            text: "剧集"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontHeading
                            font.bold: true
                        }

                        Label {
                            visible: bangumi.episodeStatesReady
                                && page.subject !== null
                                && page.subject.total_episodes > 0
                            text: page.subject
                                ? "已看 " + bangumi.episodeWatchedTotal
                                    + " / " + page.subject.total_episodes
                                : ""
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                        }

                        Item { Layout.fillWidth: true }

                        Label {
                            visible: bangumi.episodesTotal > 0
                            text: bangumi.episodesTotal + " 集"
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 40
                        spacing: theme.gapXs

                        Button {
                            text: "本篇"
                            checkable: true
                            checked: page.activeType === 0
                            focusPolicy: Qt.NoFocus
                            onClicked: page.activeType = 0
                        }
                        Button {
                            text: "SP"
                            checkable: true
                            checked: page.activeType === 1
                            focusPolicy: Qt.NoFocus
                            onClicked: page.activeType = 1
                        }
                        Button {
                            text: "OP"
                            checkable: true
                            checked: page.activeType === 2
                            focusPolicy: Qt.NoFocus
                            onClicked: page.activeType = 2
                        }
                        Button {
                            text: "ED"
                            checkable: true
                            checked: page.activeType === 3
                            focusPolicy: Qt.NoFocus
                            onClicked: page.activeType = 3
                        }
                        Button {
                            text: "其他"
                            checkable: true
                            checked: page.activeType === -1
                            focusPolicy: Qt.NoFocus
                            onClicked: page.activeType = -1
                        }
                        Item { Layout.fillWidth: true }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: theme.gapXs
                        visible: bangumi.episodeStatesReady
                                 && page.activeType === 0
                                 && page.batchOptions.length > 0

                        Label {
                            text: "批量"
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                            Layout.rightMargin: theme.gapXs
                        }

                        KFlatButton {
                            text: "‹"
                            Accessible.name: "上一集"
                            theme: page.theme
                            enabled: !bangumi.episodeBatchPending
                                     && bangumi.episodeStatePendingId === 0
                                     && page.batchIndex > 0
                            onClicked: page.moveBatch(-1)
                        }

                        Label {
                            Layout.preferredWidth: 76
                            text: page.batchOptions.length > 0
                                ? page.batchOptions[page.batchIndex].label
                                : ""
                            color: theme.textSecondary
                            font.pixelSize: theme.fontBody
                            horizontalAlignment: Text.AlignHCenter
                        }

                        KFlatButton {
                            text: "›"
                            Accessible.name: "下一集"
                            theme: page.theme
                            enabled: !bangumi.episodeBatchPending
                                     && bangumi.episodeStatePendingId === 0
                                     && page.batchIndex < page.batchOptions.length - 1
                            onClicked: page.moveBatch(1)
                        }

                        Button {
                            text: "标记到本集"
                            Accessible.name: "标记到本集"
                            enabled: !bangumi.episodeBatchPending
                                     && bangumi.episodeStatePendingId === 0
                                     && !bangumi.collectionPending
                            onClicked: {
                                var option = page.batchOptions[page.batchIndex]
                                if (option)
                                    bangumi.markEpisodesThrough(option.id)
                            }
                        }

                        Label {
                            text: "把所选集及之前的本篇都标为已看"
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                        }

                        Item { Layout.fillWidth: true }
                    }

                    Column {
                        Layout.fillWidth: true
                        spacing: 2

                        Repeater {
                            model: page.shownEpisodes

                            delegate: EpisodeRow {
                                width: content.width
                                item: modelData
                                theme: page.theme
                                unaired: page.isUnaired(modelData)
                                markable: bangumi.episodeStatesReady
                                watched: page.episodeStates[modelData.id] === 2
                                pending: bangumi.episodeStatePendingId === modelData.id
                                locked: bangumi.episodeStatePendingId !== 0
                                        || bangumi.episodeBatchPending
                                onActivated: function (item) { page.openEpisode(item) }
                                onWatchedToggled: function (item, watched) {
                                    bangumi.toggleEpisodeWatched(item.id, watched)
                                }
                            }
                        }
                    }

                    StatusView {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 150
                        theme: page.theme
                        visible: page.shownEpisodes.length === 0 && !bangumi.busy
                        title: "这个分类还没有剧集"
                        detail: "换一个剧集分类看看，或稍后刷新。"
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        visible: bangumi.episodesHasMore

                        Item { Layout.fillWidth: true }

                        Button {
                            text: "加载更多剧集"
                            enabled: !bangumi.busy
                            onClicked: bangumi.loadEpisodes(page.subjectId, bangumi.episodesOffset)
                        }
                    }
                }
            }
        }
    }

    EpisodeDialog {
        id: episodeDialog
        source: page.source
        backend: page.backend
        theme: page.theme
        onPlayRequested: {
            page.episodeSearchFailed = false
            page.episodeSearchMessage = ""
            page.playRequested()
        }
    }
}

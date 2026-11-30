import QtQuick
import QtQuick.Controls
import QtQuick.Effects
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
    readonly property bool episodesLoading: bangumi ? bangumi.episodesLoading === true : false
    readonly property bool bangumiBusy: bangumi ? bangumi.busy === true : false
    property bool skeletonArmed: false
    property bool detailSkeletonArmed: false
    readonly property bool showEpisodeSkeleton: skeletonArmed
        && episodes.length === 0 && episodesLoading
    readonly property bool showDetailSkeleton: subjectId > 0 && subject === null
        && bangumiBusy && detailSkeletonArmed
    property string lastSubjectJson: ""
    property string lastEpisodesJson: ""
    property string lastEpisodeStatesJson: ""
    property string commentDraft: ""
    property string lastComment: ""
    property var resumeItem: null
    property int resumeEpisodeId: 0
    property string lastContinueJson: ""
    property var episodeRequest: null
    // 点击播放时立即写入的上下文，播放器右栏不必等搜源/开播后才出现。
    property var playContext: null
    property bool autoPlayPending: false
    // 只拉候选资源给播放器面板换源用，不自动开播。
    property bool sourceListPending: false
    property var sourceListRequest: null
    // 先用该集上次的资源开播；失败时再退回搜索。
    property bool historyPlayPending: false
    property bool episodeSearchBusy: false
    property bool episodeSearchFailed: false
    property string episodeSearchMessage: ""
    readonly property bool localWatchEnabled: backend
        ? backend.localWatchUncollected === true : false
    readonly property bool canMarkEpisodes: bangumi
        ? (bangumi.episodeStatesReady
           || (bangumi.loggedIn && localWatchEnabled
               && !bangumi.episodeStatesCollected)) : false
    signal back()
    signal playRequested()
    signal nextEpisodeReady(var item)

    // 详情内容列最大 1600：窗口再宽也不拉伸横幅与卡片，只增加两侧留白。
    readonly property real contentWidth: Math.min(page.width, 1600)
    // 横幅高度按内容宽度取比例，同时给矮窗口留出剧集区：保底 280，最多 460。
    readonly property int heroHeight: Math.round(Math.max(280, Math.min(460,
        Math.min(contentWidth * 0.3, page.height * 0.55))))
    // 标题随内容宽度小幅放大：900 宽约 28px，1180 约 30px，1600 约 32px。
    readonly property int titleSize: Math.round(28 + Math.max(0, Math.min(1,
        (contentWidth - 900) / 540)) * 4)
    // 封面按横幅高度等比放大，宽度保持 1:1.414 的画面比例。
    readonly property real posterHeight: Math.max(160, Math.round(heroHeight * 0.62))
    readonly property real posterWidth: Math.round(posterHeight / 1.414)
    readonly property int totalEpisodes: subject && subject.total_episodes > 0
        ? subject.total_episodes : 0
    // 预留滚动条宽度，避免最右一列被悬浮滚动条压住。
    readonly property real gridWidth: Math.max(0, contentWidth - theme.gapLg * 2
                                               - theme.scrollBarThickness)
    // 只有本篇可能带 AniList 缩略图；其余分类固定用紧凑网格。
    readonly property bool episodeThumbsActive: activeType === 0
        && (bangumi ? bangumi.episodeThumbsActive === true : false)
    readonly property int gridColumns: page.episodeThumbsActive
        ? Math.max(2, Math.min(8, Math.floor(gridWidth / 220)))
        : Math.max(4, Math.min(10, Math.floor(gridWidth / 160)))
    readonly property real tileWidth: gridColumns > 0
        ? (gridWidth - gridColumns * theme.gapSm) / gridColumns : 0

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
        updateResumeEpisodeId()
    }

    function refreshEpisodeStates() {
        var value = parseObject(bangumi.episodeStatesJson)
        episodeStates = value || ({})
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
    }

    function syncEpisodeSkeleton() {
        var waiting = episodes.length === 0 && episodesLoading
        if (!waiting) {
            skeletonDelay.stop()
            skeletonArmed = false
            return
        }
        if (!skeletonArmed && !skeletonDelay.running)
            skeletonDelay.start()
    }

    function syncDetailSkeleton() {
        var waiting = subjectId > 0 && subject === null && bangumiBusy
        if (!waiting) {
            detailSkeletonDelay.stop()
            detailSkeletonArmed = false
            return
        }
        if (!detailSkeletonArmed && !detailSkeletonDelay.running)
            detailSkeletonDelay.start()
    }

    function typeCount(type) {
        var count = 0
        for (var i = 0; i < episodes.length; i++) {
            var item = episodes[i]
            if (type === -1 ? item.ep_type >= 4 : item.ep_type === type)
                count++
        }
        return count
    }

    function syncResume() {
        if (!backend || backend.continueJson === lastContinueJson)
            return
        lastContinueJson = backend.continueJson
        var items = parseItems(backend.continueJson)
        var found = null
        for (var i = 0; i < items.length; i++) {
            if (items[i].subject_id === subjectId && items[i].episode_type === 0) {
                found = items[i]
                break
            }
        }
        resumeItem = found
        updateResumeEpisodeId()
    }

    function firstPlayable() {
        var fallback = null
        for (var i = 0; i < episodes.length; i++) {
            var item = episodes[i]
            if (item.ep_type !== 0)
                continue
            if (fallback === null)
                fallback = item
            if (!isUnaired(item) && episodeStates[item.id] !== 2)
                return item
        }
        return fallback
    }

    function primaryLabel() {
        if (resumeItem)
            return "▶ 继续 第 " + Math.round(resumeItem.episode) + " 集 · "
                + Math.round((resumeItem.progress || 0) * 100) + "%"
        var item = firstPlayable()
        if (item)
            return "▶ 播放 第 " + episodeNumber(item) + " 集"
        return episodesLoading ? "正在读取剧集…" : "暂无可播剧集"
    }

    function playPrimary() {
        if (resumeItem) {
            backend.resumeHistory(resumeItem.key)
            playRequested()
            return
        }
        var item = firstPlayable()
        if (item)
            openEpisode(item)
    }

    function updateResumeEpisodeId() {
        resumeEpisodeId = 0
        if (!resumeItem)
            return
        for (var i = 0; i < episodes.length; i++) {
            if (episodes[i].ep_type === 0
                    && Math.abs(episodeNumber(episodes[i]) - resumeItem.episode) < 0.01) {
                resumeEpisodeId = episodes[i].id
                return
            }
        }
    }

    function lastMainEpisodeId() {
        var last = 0
        for (var i = 0; i < episodes.length; i++) {
            if (episodes[i].ep_type === 0)
                last = episodes[i].id
        }
        return last
    }

    function collectionLabel() {
        var type = bangumi.subjectCollectionType
        for (var i = 0; i < collectionTypes.length; i++) {
            if (collectionTypes[i].value === type)
                return collectionTypes[i].label
        }
        return "收藏"
    }

    function openTileMenu(item, anchor) {
        tileMenu.target = item
        var point = anchor.mapToItem(page, 0, anchor.height)
        tileMenu.x = Math.min(page.width - tileMenu.implicitWidth, point.x)
        tileMenu.y = point.y + 2
        tileMenu.open()
    }

    function load() {
        if (subjectId <= 0)
            return
        bangumi.ensureSession()
        bangumi.loadSubject(subjectId)
        bangumi.loadEpisodes(subjectId, 0)
        bangumi.loadEpisodeThumbnails(subjectId)
    }

    // 播放器右侧面板可能从“继续观看”进入，此时详情页不一定是同一条目。
    // 切过去时先清空旧条目，避免面板短暂显示上一部番的剧集。
    function ensureSubject(id) {
        if (id <= 0)
            return
        if (subjectId !== id) {
            subject = null
            episodes = []
            shownEpisodes = []
            episodeStates = ({})
            subjectId = id
        } else if (episodes.length === 0) {
            load()
        }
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

    // 资源里的集号可能按本季从 1 重新开始，也可能沿用全系列连续集号。
    // sort 是本季序号，用于同时搜索两套编号。
    function sourceEpisode(item) {
        return item && item.sort > 0 ? Math.round(item.sort) : episodeNumber(item)
    }

    function sourceEpisodeFor(number) {
        for (var i = 0; i < episodes.length; ++i) {
            var item = episodes[i]
            if (item.ep_type === 0 && Math.abs(episodeNumber(item) - number) < 0.01)
                return sourceEpisode(item)
        }
        return number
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
            if (Array.isArray(subject.aliases)) {
                for (var i = 0; i < subject.aliases.length; i++) {
                    var alias = subject.aliases[i]
                    if (alias && titles.indexOf(alias) < 0)
                        titles.push(alias)
                }
            }
        }
        // 从播放器右侧面板切集时，剧集可能比条目详情先到；用播放上下文里的标题兜底。
        if (titles.length === 0 && backend && backend.contextSubjectId === subjectId
                && backend.title.length > 0) {
            var split = backend.title.indexOf(" · ")
            titles.push(split > 0 ? backend.title.slice(0, split) : backend.title)
        }
        return titles
    }

    function openEpisode(item) {
        if (!item)
            return
        var number = episodeNumber(item)
        var sourceNumber = sourceEpisode(item)
        episodeDialog.subjectId = subjectId
        episodeDialog.subjectTitle = subject ? subject.title : ""
        episodeDialog.subjectCover = subject ? subject.cover : ""
        episodeDialog.episodeNumber = number
        episodeDialog.sourceEpisode = sourceNumber
        episodeDialog.episodeType = item.ep_type
        episodeDialog.episodeId = item.id
        episodeDialog.episodeLabel = episodeLabel(item)
        episodeDialog.titles = subjectTitles()
        if (item.ep_type !== 0) {
            episodeDialog.searchOnOpen = true
            episodeDialog.open()
            return
        }
        startAutoPlay(number, sourceNumber, episodeDialog.episodeLabel, episodeDialog.titles,
                      item.id, null, item.ep_type)
    }

    function startAutoPlay(number, sourceNumber, label, titles, episodeId, meta, episodeType) {
        var metaTitle = meta && meta.subjectTitle ? meta.subjectTitle : ""
        var title = metaTitle.length > 0
            ? metaTitle
            : (subject ? subject.title : (titles.length > 0 ? titles[0] : ""))
        var cover = meta && meta.cover !== undefined
            ? meta.cover
            : (subject ? subject.cover : "")
        var playTitle = title.length > 0 ? title + " · " + label : label
        episodeRequest = {
            subjectId: subjectId,
            episode: number,
            sourceEpisode: sourceNumber,
            episodeType: episodeType === undefined ? 0 : episodeType,
            episodeId: episodeId === undefined ? 0 : episodeId,
            subjectTitle: title,
            episodeLabel: label,
            cover: cover,
            titles: titles,
            playTitle: playTitle
        }
        playContext = episodeRequest
        if (backend && (episodeType === undefined || episodeType === 0)
                && backend.playEpisodeFromHistory(subjectId, number, 0,
                                                  episodeId === undefined ? 0 : episodeId)) {
            historyPlayPending = true
            autoPlayPending = false
            episodeSearchBusy = false
            episodeSearchFailed = false
            episodeSearchMessage = ""
            playRequested()
            finishHistoryPlay()
            return
        }
        historyPlayPending = false
        beginEpisodeSearch()
        playRequested()
    }

    function beginEpisodeSearch() {
        autoPlayPending = true
        sourceListPending = false
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集资源…"
        source.search(episodeRequest.subjectId, episodeRequest.episode,
                      episodeRequest.sourceEpisode, JSON.stringify(episodeRequest.titles))
    }

    // 历史资源打不开（缓存被删、文件不在了、取链或 BT 报错）时，退回普通搜源。
    function finishHistoryPlay() {
        if (!historyPlayPending || !backend || !episodeRequest)
            return
        if (backend.hasVideo) {
            historyPlayPending = false
            return
        }
        if (backend.error.length === 0)
            return
        if (backend.contextSubjectId !== episodeRequest.subjectId
                || Math.abs(backend.contextEpisode - episodeRequest.episode) > 0.01)
            return
        historyPlayPending = false
        episodeSearchFailed = false
        beginEpisodeSearch()
    }

    // 首页「待看」直接开播：先切到对应番剧，让播放器右侧剧集面板在后台补齐；
    // 资源搜索不等详情返回，标题和封面用首页条目自带的元数据。
    function playOnDeck(item) {
        if (!item || item.subject_id <= 0)
            return
        ensureSubject(item.subject_id)
        var titles = []
        if (item.title && item.title.length > 0)
            titles.push(item.title)
        if (item.name && titles.indexOf(item.name) < 0)
            titles.push(item.name)
        if (item.name_cn && titles.indexOf(item.name_cn) < 0)
            titles.push(item.name_cn)
        var label = item.episode_label && item.episode_label.length > 0
            ? item.episode_label
            : "第 " + Math.round(item.episode) + " 集"
        startAutoPlay(Math.round(item.episode), sourceEpisodeFor(Math.round(item.episode)),
                      label, titles, item.episode_id || 0, {
            subjectTitle: item.title,
            cover: item.cover
        }, 0)
    }

    function finishAutoPlay() {
        if (sourceListPending) {
            finishSourceList()
            return
        }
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
                         request.episode, request.sourceEpisode || request.episode, 0,
                         request.subjectTitle,
                         request.episodeLabel, request.cover, request.episodeId)
    }

    function retryEpisodePlay() {
        if (!episodeRequest || !source || source.busy)
            return
        var request = episodeRequest
        autoPlayPending = true
        sourceListPending = false
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集资源…"
        source.search(request.subjectId, request.episode, request.sourceEpisode,
                      JSON.stringify(request.titles))
    }

    // 面板里点「切换资源」时只补拉候选，不自动开播，也不打断当前播放。
    // 从「继续播放」直接进播放器时没有 episodeRequest，用后端上下文补一份。
    function currentSourceRequest() {
        var hasContext = !!backend && backend.contextSubjectId > 0
            && backend.contextEpisode > 0
        if (episodeRequest && (!hasContext
                || (episodeRequest.subjectId === backend.contextSubjectId
                    && Math.abs(episodeRequest.episode - backend.contextEpisode) < 0.01)))
            return episodeRequest
        if (!hasContext)
            return null
        var label = backend.contextEpisodeLabel.length > 0
            ? backend.contextEpisodeLabel
            : "第 " + Math.round(backend.contextEpisode) + " 集"
        var baseTitle = subject && subject.title ? subject.title : ""
        return {
            subjectId: backend.contextSubjectId,
            episode: backend.contextEpisode,
            sourceEpisode: backend.contextSourceEpisode > 0
                ? backend.contextSourceEpisode
                : sourceEpisodeFor(Math.round(backend.contextEpisode)),
            episodeType: backend.contextEpisodeType || 0,
            episodeId: backend.contextEpisodeId || 0,
            subjectTitle: baseTitle,
            episodeLabel: label,
            cover: subject && subject.cover ? subject.cover : "",
            titles: subjectTitles(),
            playTitle: baseTitle.length > 0 ? baseTitle + " · " + label : label
        }
    }

    function loadEpisodeSources() {
        if (!source || source.busy || autoPlayPending)
            return
        var request = currentSourceRequest()
        if (!request)
            return
        sourceListRequest = request
        sourceListPending = true
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集资源…"
        source.search(request.subjectId, request.episode, request.sourceEpisode,
                      JSON.stringify(request.titles))
    }

    function finishSourceList() {
        if (!sourceListPending || !source || source.busy
                || !sourceListRequest || !backend)
            return
        if (source.subjectId !== sourceListRequest.subjectId
                || source.episode !== sourceListRequest.episode)
            return
        var request = sourceListRequest
        sourceListPending = false
        sourceListRequest = null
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
                ? source.note : "没有找到本集资源"
            return
        }
        episodeSearchFailed = false
        episodeSearchMessage = ""
        backend.previewSources(source.releasesJson, request.playTitle,
                               request.subjectId, request.episode,
                               request.episodeType || 0,
                               request.subjectTitle, request.episodeLabel,
                               request.cover, request.episodeId)
    }

    function cancelAutoPlay() {
        var pending = autoPlayPending || sourceListPending
        autoPlayPending = false
        sourceListPending = false
        sourceListRequest = null
        historyPlayPending = false
        episodeSearchBusy = false
        episodeSearchFailed = false
        episodeSearchMessage = ""
        if (pending && source)
            source.clear()
        playContext = null
    }

    function clearPlayContext() {
        playContext = null
        historyPlayPending = false
    }

    function openEpisodeSourceDialog() {
        if (!episodeRequest)
            return
        episodeDialog.subjectId = episodeRequest.subjectId
        episodeDialog.subjectTitle = episodeRequest.subjectTitle
        episodeDialog.subjectCover = episodeRequest.cover
        episodeDialog.episodeNumber = episodeRequest.episode
        episodeDialog.sourceEpisode = episodeRequest.sourceEpisode
        episodeDialog.episodeType = 0
        episodeDialog.episodeId = episodeRequest.episodeId || 0
        episodeDialog.episodeLabel = episodeRequest.episodeLabel
        episodeDialog.titles = episodeRequest.titles
        episodeDialog.searchOnOpen = false
        episodeDialog.open()
    }

    function markPlaybackWatched(targetSubjectId, episodeId, episodeType) {
        if (!backend.autoMarkWatched || targetSubjectId <= 0 || episodeId <= 0)
            return
        // 未收藏时由 Rust 侧决定：单集条目补成看过，多集条目只记本机。
        var canOptimisticMark = targetSubjectId === page.subjectId
            && bangumi.episodeStatesCollected && bangumi.episodeStatesReady
        if (localWatchEnabled && !canOptimisticMark) {
            bangumi.resolveEpisodeWatch(targetSubjectId, episodeId, episodeType || 0)
            return
        }
        if (targetSubjectId === page.subjectId && page.episodeStates[episodeId] === 2)
            return
        bangumi.markEpisodeWatched(targetSubjectId, episodeId)
    }

    function toggleWatched(item, watched) {
        if (bangumi.episodeStatesCollected && bangumi.episodeStatesReady)
            bangumi.toggleEpisodeWatched(item.id, watched)
        else if (localWatchEnabled)
            bangumi.toggleLocalEpisodeWatched(item.id, watched)
        else
            bangumi.toggleEpisodeWatched(item.id, watched)
    }

    function markEpisodesThrough(targetId) {
        if (bangumi.episodeStatesCollected && bangumi.episodeStatesReady)
            bangumi.markEpisodesThrough(targetId)
        else if (localWatchEnabled)
            bangumi.markEpisodesThroughLocal(targetId)
        else
            bangumi.markEpisodesThrough(targetId)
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
        startAutoPlay(episodeNumber(item), sourceEpisode(item), episodeLabel(item), subjectTitles(),
                      item.id, null, item.ep_type)
    }

    onSubjectIdChanged: {
        lastContinueJson = ""
        resumeItem = null
        load()
        syncResume()
        syncDetailSkeleton()
    }
    onActiveTypeChanged: refreshShown()
    onEpisodesChanged: syncEpisodeSkeleton()
    onEpisodesLoadingChanged: syncEpisodeSkeleton()
    onSubjectChanged: syncDetailSkeleton()
    onBangumiBusyChanged: syncDetailSkeleton()

    Timer {
        id: skeletonDelay
        interval: 120
        repeat: false
        onTriggered: page.skeletonArmed = true
    }

    Timer {
        id: detailSkeletonDelay
        interval: 120
        repeat: false
        onTriggered: page.detailSkeletonArmed = true
    }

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

    Connections {
        target: page.backend
        function onChanged() {
            page.syncResume()
            page.finishHistoryPlay()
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
        syncResume()
        syncEpisodeSkeleton()
        syncDetailSkeleton()
    }
    Item {
        anchors.fill: parent

        DetailSkeleton {
            anchors.fill: parent
            theme: page.theme
            visible: page.showDetailSkeleton
            contentWidth: page.contentWidth
            heroHeight: page.heroHeight
            posterHeight: page.posterHeight
            posterWidth: page.posterWidth
            titleSize: page.titleSize
            gridWidth: page.gridWidth
            gridColumns: page.gridColumns
            tileWidth: page.tileWidth
            compactTiles: !page.episodeThumbsActive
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

        Item {
            id: detail
            anchors.fill: parent
            visible: page.subject !== null

            // —— 影院式横幅：封面模糊成背景，压暗后叠标题与主操作 ——
            Rectangle {
                id: hero
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                height: page.heroHeight
                radius: 0
                bottomLeftRadius: theme.radiusSurface
                bottomRightRadius: theme.radiusSurface
                clip: true
                color: theme.base

                Image {
                    id: heroArt
                    anchors.fill: parent
                    source: page.subject && page.subject.cover ? page.subject.cover : ""
                    fillMode: Image.PreserveAspectCrop
                        sourceSize.width: 640
                    asynchronous: true
                    cache: true
                    visible: false
                }

                MultiEffect {
                    anchors.fill: parent
                    source: heroArt
                    visible: heroArt.status === Image.Ready
                    autoPaddingEnabled: false
                    blurEnabled: true
                    blur: 0.9
                    blurMax: 40
                    brightness: -0.08
                    saturation: 1.08
                }

                Rectangle {
                    anchors.fill: parent
                    visible: heroArt.status !== Image.Ready
                    color: theme.base

                    Rectangle {
                        anchors.fill: parent
                        gradient: Gradient {
                            GradientStop {
                                position: 0.0
                                color: Qt.rgba(theme.accent.r, theme.accent.g,
                                               theme.accent.b, 0.22)
                            }
                            GradientStop {
                                position: 1.0
                                color: Qt.rgba(theme.accent.r, theme.accent.g,
                                               theme.accent.b, 0.04)
                            }
                        }
                    }
                }

                Rectangle {
                    id: verticalScrim
                    anchors.fill: parent
                    readonly property color backdrop: theme.videoBackdrop
                    gradient: Gradient {
                        GradientStop {
                            position: 0.0
                            color: Qt.rgba(verticalScrim.backdrop.r,
                                           verticalScrim.backdrop.g,
                                           verticalScrim.backdrop.b, 0.50)
                        }
                        GradientStop {
                            position: 0.42
                            color: Qt.rgba(verticalScrim.backdrop.r,
                                           verticalScrim.backdrop.g,
                                           verticalScrim.backdrop.b, 0.58)
                        }
                        GradientStop {
                            position: 1.0
                            color: Qt.rgba(verticalScrim.backdrop.r,
                                           verticalScrim.backdrop.g,
                                           verticalScrim.backdrop.b, 0.86)
                        }
                    }
                }

                Rectangle {
                    id: horizontalScrim
                    anchors.fill: parent
                    readonly property color backdrop: theme.videoBackdrop
                    gradient: Gradient {
                        orientation: Gradient.Horizontal
                        GradientStop {
                            position: 0.0
                            color: Qt.rgba(horizontalScrim.backdrop.r,
                                           horizontalScrim.backdrop.g,
                                           horizontalScrim.backdrop.b, 0.45)
                        }
                        GradientStop {
                            position: 0.55
                            color: Qt.rgba(horizontalScrim.backdrop.r,
                                           horizontalScrim.backdrop.g,
                                           horizontalScrim.backdrop.b, 0.08)
                        }
                        GradientStop {
                            position: 1.0
                            color: Qt.rgba(horizontalScrim.backdrop.r,
                                           horizontalScrim.backdrop.g,
                                           horizontalScrim.backdrop.b, 0.25)
                        }
                    }
                }

                RowLayout {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: theme.gapLg
                    width: page.contentWidth - (theme.gapLg + 4) * 2
                    spacing: theme.gapLg

                    Rectangle {
                        Layout.preferredWidth: page.posterWidth
                        Layout.preferredHeight: page.posterHeight
                        Layout.alignment: Qt.AlignBottom
                        radius: 6
                        color: theme.base
                        border.width: 1
                        border.color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                              theme.videoText.b, 0.22)
                        clip: true

                        Image {
                            id: heroPoster
                            anchors.fill: parent
                            source: heroArt.source
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            cache: true
                        }

                        Text {
                            anchors.centerIn: parent
                            visible: heroPoster.status !== Image.Ready
                            text: page.subject ? (page.subject.name_cn
                                  || page.subject.name || "?").charAt(0) : "?"
                            color: theme.textMuted
                            font.pixelSize: Math.round(page.posterHeight * 0.23)
                            font.bold: true
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignBottom
                        spacing: 6

                        Label {
                            Layout.fillWidth: true
                            text: page.subject ? (page.subject.name_cn || page.subject.name) : ""
                            color: theme.videoText
                                font.pixelSize: page.titleSize
                            font.bold: true
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: text.length > 0
                            text: page.subject ? page.subject.name : ""
                            color: theme.videoTextSecondary
                            font.pixelSize: theme.fontMeta
                            elide: Text.ElideRight
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: theme.gapSm

                            Repeater {
                                model: page.metaItems

                                delegate: Rectangle {
                                    height: 22
                                    width: heroMeta.implicitWidth + 18
                                    radius: 11
                                    color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                   theme.videoText.b, 0.12)

                                    Label {
                                        id: heroMeta
                                        anchors.centerIn: parent
                                        text: modelData
                                        color: theme.videoTextSecondary
                                        font.pixelSize: theme.fontMeta
                                    }
                                }
                            }
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: 6
                            visible: page.tagItems.length > 0

                            Repeater {
                                model: page.tagItems.slice(0, 5)

                                delegate: Rectangle {
                                    height: 20
                                    width: heroTag.implicitWidth + 14
                                    radius: theme.radiusControl
                                    color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                   theme.videoText.b, 0.14)
                                    border.width: 1
                                    border.color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                          theme.videoText.b, 0.16)

                                    Label {
                                        id: heroTag
                                        anchors.centerIn: parent
                                        text: modelData
                                        color: theme.videoTextSecondary
                                        font.pixelSize: 11
                                    }
                                }
                            }

                            Rectangle {
                                height: 20
                                width: moreTags.implicitWidth + 10
                                radius: theme.radiusControl
                                color: "transparent"
                                visible: page.tagItems.length > 5

                                Label {
                                    id: moreTags
                                    anchors.centerIn: parent
                                    text: "+" + (page.tagItems.length - 5)
                                    color: theme.videoTextMuted
                                    font.pixelSize: 11
                                }
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            Layout.maximumWidth: Math.round(page.contentWidth * 0.62)
                            visible: text.length > 0
                            text: page.subject ? page.subject.summary || "" : ""
                            color: theme.videoTextSecondary
                            font.pixelSize: 12
                            lineHeight: 1.35
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: theme.gapSm

                            Button {
                                id: primaryButton
                                text: page.primaryLabel()
                                enabled: page.episodes.length > 0
                                focusPolicy: Qt.NoFocus
                                implicitHeight: 34
                                implicitWidth: primaryText.implicitWidth + 28
                                padding: 0
                                onClicked: page.playPrimary()

                                background: Rectangle {
                                    radius: theme.radiusControl
                                    color: primaryButton.down
                                        ? Qt.darker(theme.accent, 1.1)
                                        : theme.accent
                                }

                                contentItem: Text {
                                    id: primaryText
                                    text: primaryButton.text
                                    color: theme.accentForeground
                                    font.pixelSize: theme.fontBody
                                    font.bold: true
                                    horizontalAlignment: Text.AlignHCenter
                                    verticalAlignment: Text.AlignVCenter
                                    opacity: primaryButton.enabled ? 1 : 0.6
                                }
                            }

                            Button {
                                id: collectionButton
                                visible: bangumi.loggedIn
                                text: page.collectionLabel() + "  ▾"
                                focusPolicy: Qt.NoFocus
                                implicitHeight: 34
                                implicitWidth: collectionText.implicitWidth + 24
                                padding: 0
                                enabled: !bangumi.collectionPending
                                onClicked: {
                                    batchMenu.close()
                                    tileMenu.close()
                                    recordPopup.close()
                                    collectionMenu.open()
                                }

                                background: Rectangle {
                                    radius: theme.radiusControl
                                    color: collectionButton.down
                                        ? Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                  theme.videoText.b, 0.22)
                                        : (collectionButton.hovered
                                            ? Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                      theme.videoText.b, 0.18)
                                            : Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                      theme.videoText.b, 0.12))
                                    border.width: 1
                                    border.color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                          theme.videoText.b, 0.24)
                                }

                                contentItem: Text {
                                    id: collectionText
                                    text: collectionButton.text
                                    color: theme.videoText
                                    font.pixelSize: theme.fontBody
                                    horizontalAlignment: Text.AlignHCenter
                                    verticalAlignment: Text.AlignVCenter
                                    opacity: collectionButton.enabled ? 1 : 0.55
                                }
                            }

                            Label {
                                visible: bangumi.loggedIn && !bangumi.episodeStatesCollected
                                         && Object.keys(page.episodeStates).length > 0
                                text: "本机已看 " + Object.keys(page.episodeStates).length
                                    + " 集 · 收藏后同步"
                                color: theme.videoTextMuted
                                font.pixelSize: 11
                            }

                            RowLayout {
                                spacing: theme.gapSm
                                visible: bangumi.episodeStatesReady
                                         && page.subject !== null
                                         && page.totalEpisodes > 0

                                Rectangle {
                                    Layout.preferredWidth: 150
                                    Layout.preferredHeight: 4
                                    radius: 2
                                    color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                                   theme.videoText.b, 0.24)

                                    Rectangle {
                                        width: parent.width * Math.max(0, Math.min(1,
                                            bangumi.episodeWatchedTotal
                                            / Math.max(1, page.totalEpisodes)))
                                        height: parent.height
                                        radius: 2
                                        color: theme.accent
                                    }
                                }

                                Label {
                                    text: "已看 " + bangumi.episodeWatchedTotal
                                        + " / " + page.totalEpisodes
                                    color: theme.videoTextMuted
                                    font.pixelSize: 11
                                }
                            }

                            Item { Layout.fillWidth: true }
                        }
                    }
                }
            }

            // —— 剧集网格 ——
            ColumnLayout {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.top: hero.bottom
                anchors.bottom: parent.bottom
                anchors.bottomMargin: theme.gapSm
                anchors.topMargin: theme.gapMd
                width: page.gridWidth
                spacing: theme.gapSm

                RowLayout {
                    Layout.fillWidth: true
                    Layout.rightMargin: theme.gapLg
                    spacing: theme.gapXs

                    Repeater {
                        model: page.tabs

                        delegate: Button {
                            id: typeTab
                            required property var modelData

                            readonly property bool selected: page.activeType === modelData.value

                            Accessible.role: Accessible.RadioButton
                            Accessible.name: "剧集分类 " + modelData.label
                            Accessible.checkable: true
                            Accessible.checked: typeTab.selected
                            Accessible.onPressAction: page.activeType = modelData.value
                            focusPolicy: Qt.NoFocus
                            implicitHeight: 28
                            implicitWidth: typeTabText.implicitWidth + 20
                            padding: 0
                            onClicked: page.activeType = modelData.value

                            background: Rectangle {
                                radius: theme.radiusControl
                                color: typeTab.selected ? theme.surfaceRaised
                                    : (typeTabHover.hovered ? theme.hover : "transparent")
                            }

                            contentItem: Text {
                                id: typeTabText
                                text: modelData.label + (page.typeCount(modelData.value) > 0
                                    ? " " + page.typeCount(modelData.value) : "")
                                color: typeTab.selected ? theme.accent : theme.textSecondary
                                font.pixelSize: theme.fontBody
                                font.bold: typeTab.selected
                                horizontalAlignment: Text.AlignHCenter
                                verticalAlignment: Text.AlignVCenter
                            }

                            HoverHandler {
                                id: typeTabHover
                                cursorShape: Qt.PointingHandCursor
                            }
                        }
                    }

                    Label {
                        visible: page.episodes.length > 0 && page.episodesLoading
                        text: "更新中…"
                        color: theme.textMuted
                        font.pixelSize: 11
                    }

                    Item { Layout.fillWidth: true }

                    KFlatButton {
                        id: batchButton
                        text: "批量 ▾"
                        theme: page.theme
                        enabled: page.shownEpisodes.length > 0
                        onClicked: {
                            tileMenu.close()
                            collectionMenu.close()
                            recordPopup.close()
                            batchMenu.open()
                        }
                    }

                    KFlatButton {
                        id: recordButton
                        text: "评价"
                        theme: page.theme
                        visible: bangumi.loggedIn
                        onClicked: {
                            tileMenu.close()
                            collectionMenu.close()
                            batchMenu.close()
                            recordPopup.open()
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    Flickable {
                        id: epFlick
                        anchors.fill: parent
                        clip: true
                        contentWidth: width
                        contentHeight: (page.showEpisodeSkeleton
                            ? epSkeleton.height : epGrid.height) + theme.gapSm
                        boundsBehavior: Flickable.StopAtBounds
                        ScrollBar.vertical: KScrollBar { theme: page.theme }

                        Flow {
                            id: epGrid
                            width: epFlick.width
                            spacing: theme.gapSm
                            visible: !page.showEpisodeSkeleton

                            Repeater {
                                model: page.shownEpisodes

                                delegate: EpisodeTile {
                                    required property var modelData

                                    width: page.tileWidth
                                    compact: !page.episodeThumbsActive
                                    item: modelData
                                    theme: page.theme
                                    unaired: page.isUnaired(modelData)
                                    watched: page.episodeStates[modelData.id] === 2
                                    current: page.resumeEpisodeId > 0
                                             && page.resumeEpisodeId === modelData.id
                                    progress: page.resumeItem
                                        ? page.resumeItem.progress || 0 : 0
                                    markable: page.canMarkEpisodes
                                    pending: bangumi.episodeStatePendingId === modelData.id
                                    locked: bangumi.episodeStatePendingId !== 0
                                            || bangumi.episodeBatchPending
                                    onActivated: function (item) { page.openEpisode(item) }
                                    onWatchedToggled: function (item, watched) {
                                        page.toggleWatched(item, watched)
                                    }
                                    onMenuRequested: function (item, anchor) {
                                        page.openTileMenu(item, anchor)
                                    }
                                }
                            }
                        }

                        Flow {
                            id: epSkeleton
                            width: epFlick.width
                            spacing: theme.gapSm
                            visible: page.showEpisodeSkeleton

                            Repeater {
                                model: Math.max(1, page.gridColumns * 2)

                                delegate: EpisodeSkeletonTile {
                                    theme: page.theme
                                    tileWidth: page.tileWidth
                                    compact: !page.episodeThumbsActive
                                }
                            }

                            SequentialAnimation on opacity {
                                running: epSkeleton.visible
                                loops: Animation.Infinite

                                NumberAnimation {
                                    from: 1
                                    to: 0.55
                                    duration: 900
                                    easing.type: Easing.InOutSine
                                }

                                NumberAnimation {
                                    from: 0.55
                                    to: 1
                                    duration: 900
                                    easing.type: Easing.InOutSine
                                }
                            }
                        }

                    }

                    StatusView {
                        anchors.fill: parent
                        theme: page.theme
                        visible: page.shownEpisodes.length === 0
                            && !page.showEpisodeSkeleton
                            && (!page.episodesLoading || page.episodes.length > 0)
                        title: "这个分类还没有剧集"
                        detail: "换一个剧集分类看看，或稍后刷新。"
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    Layout.rightMargin: theme.gapLg
                    visible: bangumi.episodesHasMore && !page.episodesLoading

                    Item { Layout.fillWidth: true }

                    Button {
                        text: "加载更多剧集"
                        enabled: !bangumi.busy
                        onClicked: bangumi.loadEpisodes(page.subjectId, bangumi.episodesOffset)
                    }
                }
            }
        }

        // —— 浮层：返回与缓存状态压在横幅上 ——
        RowLayout {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: theme.gapMd
            width: page.contentWidth - (theme.gapLg + 4) * 2

            Button {
                id: backButton
                text: "← 返回"
                focusPolicy: Qt.NoFocus
                implicitHeight: 30
                implicitWidth: backText.implicitWidth + 26
                padding: 0
                onClicked: page.back()

                background: Rectangle {
                    radius: theme.radiusControl
                    color: backButton.down
                        ? Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                  theme.videoBackdrop.b, 0.62)
                        : (backButton.hovered
                            ? Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                      theme.videoBackdrop.b, 0.52)
                            : Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                      theme.videoBackdrop.b, 0.42))
                    border.width: 1
                    border.color: Qt.rgba(theme.videoText.r, theme.videoText.g,
                                          theme.videoText.b, 0.18)
                }

                contentItem: Text {
                    id: backText
                    text: backButton.text
                    color: theme.videoText
                    font.pixelSize: theme.fontBody
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }

            Item { Layout.fillWidth: true }

            Label {
                visible: page.subject !== null
                text: bangumi.status
                color: theme.videoTextMuted
                font.pixelSize: theme.fontMeta
            }
        }

        ErrorBanner {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: 56
            width: page.contentWidth - (theme.gapLg + 4) * 2
            theme: page.theme
            text: bangumi.error
            onDismissed: bangumi.clearError()
        }
    }

    Menu {
        id: tileMenu
        parent: page
        property var target: null
        property var anchorItem: null
        topPadding: theme.gapXs
        bottomPadding: theme.gapXs
        leftPadding: theme.gapXs
        rightPadding: theme.gapXs

        onAboutToShow: {
            var point = anchorItem
                ? anchorItem.mapToItem(page, 0, anchorItem.height)
                : Qt.point(0, 0)
            x = Math.min(page.width - width - theme.gapSm, point.x)
            y = point.y + 2
        }

        MenuItem {
            text: tileMenu.target ? "播放 " + page.episodeLabel(tileMenu.target) : "播放"
            enabled: tileMenu.target !== null
            onTriggered: page.openEpisode(tileMenu.target)
        }

        MenuItem {
            visible: tileMenu.target !== null && page.canMarkEpisodes
            text: tileMenu.target && page.episodeStates[tileMenu.target.id] === 2
                ? "取消已看" : "标记为已看"
            enabled: bangumi.episodeStatePendingId === 0 && !bangumi.episodeBatchPending
            onTriggered: page.toggleWatched(
                tileMenu.target, page.episodeStates[tileMenu.target.id] !== 2)
        }

        MenuItem {
            visible: tileMenu.target !== null && tileMenu.target.ep_type === 0
            text: "标记到本集及之前"
            enabled: page.canMarkEpisodes
                     && bangumi.episodeStatePendingId === 0
                     && !bangumi.episodeBatchPending
            onTriggered: page.markEpisodesThrough(tileMenu.target.id)
        }
    }

    Menu {
        id: batchMenu
        parent: page
        topPadding: theme.gapXs
        bottomPadding: theme.gapXs
        leftPadding: theme.gapXs
        rightPadding: theme.gapXs

        onAboutToShow: {
            var point = batchButton.mapToItem(page, 0, batchButton.height)
            x = Math.min(page.width - width - theme.gapSm,
                         point.x + batchButton.width - width)
            y = point.y + 2
        }

        MenuItem {
            visible: page.resumeEpisodeId > 0
            text: "标记到第 " + (page.resumeItem
                ? Math.round(page.resumeItem.episode) : 0) + " 集及之前"
            enabled: page.canMarkEpisodes
                     && bangumi.episodeStatePendingId === 0
                     && !bangumi.episodeBatchPending
            onTriggered: page.markEpisodesThrough(page.resumeEpisodeId)
        }

        MenuItem {
            text: "标记本篇全部为已看"
            enabled: page.canMarkEpisodes
                     && page.lastMainEpisodeId() > 0
                     && bangumi.episodeStatePendingId === 0
                     && !bangumi.episodeBatchPending
            onTriggered: page.markEpisodesThrough(page.lastMainEpisodeId())
        }
    }

    Menu {
        id: collectionMenu
        parent: page
        topPadding: theme.gapXs
        bottomPadding: theme.gapXs
        leftPadding: theme.gapXs
        rightPadding: theme.gapXs

        onAboutToShow: {
            var point = collectionButton.mapToItem(page, 0, collectionButton.height)
            x = Math.min(page.width - width - theme.gapSm, point.x)
            y = point.y + 2
        }

        Repeater {
            model: page.collectionTypes

            delegate: MenuItem {
                required property var modelData

                text: (bangumi.subjectCollectionType === modelData.value ? "✓  " : "    ")
                    + modelData.label
                enabled: !bangumi.collectionPending
                onTriggered: bangumi.setSubjectCollection(modelData.value)
            }
        }
    }

    Popup {
        id: recordPopup
        parent: page
        width: 380
        padding: theme.gapLg
        modal: false
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        onAboutToShow: {
            var point = recordButton.mapToItem(page, 0, recordButton.height)
            x = Math.min(page.width - width - theme.gapSm, point.x + recordButton.width - width)
            y = point.y + 4
            recordField.text = bangumi.subjectComment
            page.commentDraft = bangumi.subjectComment
        }

        background: Rectangle {
            color: theme.surfaceRaised
            radius: theme.radiusSurface
            border.width: 1
            border.color: theme.hairline
        }

        contentItem: ColumnLayout {
            spacing: theme.gapMd

            RowLayout {
                Layout.fillWidth: true
                spacing: theme.gapSm

                Label {
                    text: "评分"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }

                Row {
                    spacing: 3

                    Repeater {
                        model: 10

                        delegate: Item {
                            required property int index

                            width: 18
                            height: 18

                            Accessible.role: Accessible.RadioButton
                            Accessible.name: "评分 " + (index + 1) + " 分"
                            Accessible.checkable: true
                            Accessible.checked: bangumi.subjectRate === index + 1
                            Accessible.onPressAction: bangumi.setSubjectRating(index + 1)

                            Rectangle {
                                anchors.centerIn: parent
                                width: 13
                                height: 13
                                radius: 6.5
                                color: (index + 1) <= bangumi.subjectRate
                                    ? theme.accent
                                    : "transparent"
                                border.width: (index + 1) <= bangumi.subjectRate ? 0 : 1
                                border.color: rateHover.hovered
                                    ? theme.accent : theme.hairline
                            }

                            HoverHandler {
                                id: rateHover
                                cursorShape: Qt.PointingHandCursor
                            }

                            ToolTip.visible: rateHover.hovered
                            ToolTip.text: (index + 1) + " 分"

                            MouseArea {
                                anchors.fill: parent
                                enabled: !bangumi.collectionPending
                                onClicked: bangumi.setSubjectRating(index + 1)
                            }
                        }
                    }
                }

                Item { Layout.fillWidth: true }

                Label {
                    text: bangumi.subjectRate > 0
                        ? bangumi.subjectRate + " 分" : "未评分"
                    color: theme.textSecondary
                    font.pixelSize: theme.fontMeta
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: theme.gapSm

                TextField {
                    id: recordField
                    Layout.fillWidth: true
                    placeholderText: "写点短评（最多 380 字）"
                    maximumLength: 380
                    selectByMouse: true
                    color: theme.textPrimary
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

            KFlatButton {
                text: "清除评分"
                Accessible.name: "清除评分"
                theme: page.theme
                visible: bangumi.subjectRate > 0
                enabled: !bangumi.collectionPending
                onClicked: bangumi.setSubjectRating(0)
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
            page.playContext = {
                subjectId: episodeDialog.subjectId,
                episode: episodeDialog.episodeNumber,
                sourceEpisode: episodeDialog.sourceEpisode,
                episodeType: episodeDialog.episodeType,
                episodeId: episodeDialog.episodeId,
                subjectTitle: episodeDialog.subjectTitle,
                episodeLabel: episodeDialog.episodeLabel,
                cover: episodeDialog.subjectCover,
                titles: episodeDialog.titles,
                playTitle: episodeDialog.playTitle
            }
            page.playRequested()
        }
    }
}

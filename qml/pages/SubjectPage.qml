import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var theme
    property var source
    property var backend
    property bool active: false
    property bool playerMode: false
    /// 详情左右栏按需加载，并在离开详情/播放器后延迟卸载，避免点击或转场中
    /// 同步销毁大块内容；快速返回时也无需重新实例化。
    property bool contentLoaded: false
    property bool contentLoadScheduled: false
    property int subjectId: 0
    property var subject: null
    property var episodes: []
    property var shownEpisodes: []
    property var episodeStates: ({})
    property var metaItems: []
    property var tagItems: []
    property var infoItems: []
    property var metaChips: []
    property var characters: []
    property var relations: []
    property var recs: []
    property string lastCharactersJson: ""
    property string lastRelationsJson: ""
    property string lastRecsJson: ""
    property color coverPrimary: "transparent"
    property color coverSecondary: "transparent"
    property bool hasCoverColor: false
    property string lastCoverUrl: ""
    property int activeType: 0
    readonly property bool episodesLoading: bangumi ? bangumi.episodesLoading === true : false
    readonly property bool bangumiBusy: bangumi ? bangumi.busy === true : false
    property bool skeletonArmed: false
    property bool detailSkeletonArmed: false
    property bool extrasSkeletonArmed: false
    readonly property bool showEpisodeSkeleton: skeletonArmed
        && episodes.length === 0 && episodesLoading
    readonly property bool showDetailSkeleton: subjectId > 0 && subject === null
        && bangumiBusy && detailSkeletonArmed
    readonly property bool extrasLoading: bangumi
        ? bangumi.subjectExtrasLoading === true : false
    readonly property bool showCharactersSkeleton: extrasSkeletonArmed
        && extrasLoading && characters.length === 0
    readonly property bool showRelatedSkeleton: extrasSkeletonArmed
        && extrasLoading && relations.length === 0 && recs.length === 0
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
    // 当前优先来源类型的候选已交给播放器，后续结果继续补进回退列表。
    property bool autoStarted: false
    property string autoPrimaryStage: ""
    property string autoSearchStage: ""
    property bool autoPlaybackReached: false
    property bool autoSyncingBackend: false
    property bool autoAggregationReady: false
    property string autoPreferredStage: ""
    // 只拉候选资源给播放器面板换源用，不自动开播。
    property bool sourceListPending: false
    property var sourceListRequest: null
    // 先用该集上次的资源开播；失败时再退回搜索。
    property bool historyPlayPending: false
    property bool episodeSearchBusy: false
    property bool episodeSearchFailed: false
    property string episodeSearchMessage: ""
    property bool episodeDialogLoaded: false
    property var episodeDialogConfig: null
    readonly property bool localWatchEnabled: backend
        ? backend.localWatchUncollected === true : false
    readonly property bool canMarkEpisodes: bangumi
        ? (bangumi.episodeStatesReady
           || (bangumi.loggedIn && localWatchEnabled
               && !bangumi.episodeStatesCollected)) : false
    signal back()
    signal playRequested()
    signal nextEpisodeReady(var item)
    signal openSubject(int id)

    // 宽窗口采用左窄栏常驻 + 右主栏独立滚动；窄窗口回退为单栏纵向排列。
    readonly property bool wideLayout: page.width >= 840
    readonly property real sideWidth: Math.max(300,
        Math.min(332, Math.round(page.width * 0.32)))
    readonly property real mainPadding: page.wideLayout ? 22 : 16
    readonly property real mainWidth: page.wideLayout
        ? Math.max(0, page.width - page.sideWidth - 1) : page.width
    readonly property real mainContentWidth: Math.max(0, page.mainWidth - page.mainPadding * 2)
    readonly property int totalEpisodes: subject && subject.total_episodes > 0
        ? subject.total_episodes : 0
    // 预留滚动条宽度，避免最右一列被悬浮滚动条压住。
    readonly property real gridWidth: Math.max(0, page.mainContentWidth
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

    function seasonLabelFromDate(date) {
        var text = String(date || "")
        if (text.length < 7)
            return ""
        var year = Number(text.slice(0, 4))
        var month = Number(text.slice(5, 7))
        if (!isFinite(year) || !isFinite(month) || year < 1900 || month < 1 || month > 12)
            return ""
        return year + " 年 " + month + " 月"
    }

    function resetCoverPalette() {
        hasCoverColor = false
        coverPrimary = "transparent"
        coverSecondary = "transparent"
    }

    function subjectFor(id) {
        return subject && (!subject.id || subject.id === id) ? subject : null
    }

    function refreshCoverPalette() {
        var currentSubject = subjectFor(subjectId)
        var cover = currentSubject && currentSubject.cover ? currentSubject.cover : ""
        if (cover === lastCoverUrl)
            return
        lastCoverUrl = cover
        resetCoverPalette()
        if (cover.length > 0 && typeof CoverPalette !== "undefined" && CoverPalette)
            CoverPalette.sample(cover)
    }

    function refreshSubject() {
        var value = parseObject(bangumi.subjectJson)
        if (value && value.id && value.id !== subjectId)
            value = null
        subject = value
        refreshCoverPalette()
        if (!subject) {
            metaItems = []
            metaChips = []
            tagItems = []
            infoItems = []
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

        var chips = []
        if (subject.date)
            chips.push(subject.date)
        var episodesCount = subject.total_episodes > 0
            ? subject.total_episodes : subject.eps
        if (episodesCount > 0)
            chips.push(episodesCount + " 集")
        if (subject.platform)
            chips.push(subject.platform)
        var season = seasonLabelFromDate(subject.date)
        if (season.length > 0)
            chips.push(season)
        metaChips = chips

        var tags = []
        var seen = {}
        function addTag(value) {
            if (value === undefined || value === null)
                return
            var text = String(value).trim()
            if (text.length === 0 || seen[text])
                return
            seen[text] = true
            tags.push(text)
        }
        if (Array.isArray(subject.tags)) {
            for (var i = 0; i < subject.tags.length; i++)
                addTag(subject.tags[i])
        }
        if (Array.isArray(subject.meta_tags)) {
            for (var j = 0; j < subject.meta_tags.length; j++)
                addTag(subject.meta_tags[j])
        }
        tagItems = tags

        var infobox = subject.infobox && typeof subject.infobox === "object"
            ? subject.infobox : ({})
        var preferred = ["话数", "放送开始", "放送星期", "动画制作", "原作",
            "系列构成", "角色设计", "音乐", "导演", "脚本", "分镜", "演出",
            "人物设定", "美术监督", "作画监督", "音响总监", "色彩设计",
            "摄影监督", "剪辑", "制作", "集数", "片长"]
        var skipped = { "中文名": true, "别名": true, "別名": true }
        var keys = []
        for (var k = 0; k < preferred.length; k++) {
            var preferredKey = preferred[k]
            if (!skipped[preferredKey]
                    && Object.prototype.hasOwnProperty.call(infobox, preferredKey))
                keys.push(preferredKey)
        }
        var allKeys = Object.keys(infobox)
        for (var m = 0; m < allKeys.length; m++) {
            var extraKey = allKeys[m]
            if (!skipped[extraKey] && keys.indexOf(extraKey) < 0)
                keys.push(extraKey)
        }
        var info = []
        for (var n = 0; n < keys.length && info.length < 10; n++) {
            var value = String(infobox[keys[n]] === undefined
                ? "" : infobox[keys[n]]).trim()
            if (value.length > 0)
                info.push({ key: keys[n], value: value })
        }
        infoItems = info
    }

    function refreshExtras() {
        characters = parseItems(bangumi.charactersJson)
        relations = parseItems(bangumi.relationsJson)
        recs = parseItems(bangumi.recsJson)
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

    // 角色与关联推荐走独立的扩展请求，详情先到时要继续给这两个分区占位。
    function syncExtrasSkeleton() {
        if (!extrasLoading) {
            extrasSkeletonDelay.stop()
            extrasSkeletonArmed = false
            return
        }
        if (!extrasSkeletonArmed && !extrasSkeletonDelay.running)
            extrasSkeletonDelay.start()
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
            var number = Math.round(resumeItem.episode)
            var label = resumeItem.episode_label && resumeItem.episode_label.length > 0
                ? resumeItem.episode_label : "第 " + number + " 集"
            startAutoPlay(number, sourceEpisodeFor(number), label, subjectTitles(),
                          resumeEpisodeId, {
                              subjectTitle: resumeItem.subject_title || "",
                              cover: resumeItem.cover || ""
                          }, 0)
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
        tileMenu.anchorItem = anchor
        tileMenu.open()
    }

    function load() {
        if (subjectId <= 0)
            return
        bangumi.ensureSession()
        bangumi.loadSubject(subjectId)
        bangumi.loadEpisodes(subjectId, 0)
        bangumi.loadEpisodeThumbnails(subjectId)
        bangumi.loadSubjectExtras(subjectId)
    }

    function requestOpenSubject(id) {
        if (id > 0)
            page.openSubject(id)
    }

    function tileMenuClose() { tileMenu.close() }
    function batchMenuClose() { batchMenu.close() }
    function collectionMenuClose() { collectionMenu.close() }
    function recordPopupClose() { recordPopup.close() }

    function openCollectionMenu(anchor) {
        tileMenu.close()
        batchMenu.close()
        recordPopup.close()
        collectionMenu.anchorItem = anchor
        collectionMenu.open()
    }

    function openBatchMenu(anchor) {
        tileMenu.close()
        collectionMenu.close()
        recordPopup.close()
        batchMenu.anchorItem = anchor
        batchMenu.open()
    }

    function openRecordMenu(anchor) {
        tileMenu.close()
        collectionMenu.close()
        batchMenu.close()
        recordPopup.anchorItem = anchor
        recordPopup.open()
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
            characters = []
            relations = []
            recs = []
            subjectId = id
        } else if (bangumi && bangumi.subjectId !== id) {
            load()
        }
    }

    function syncFromBackend() {
        // 首页预览也会调用 bangumi.loadSubject；只接收属于当前条目的数据，
        // 避免把预览番剧的标题或剧集写进详情页。
        if (!bangumi || subjectId <= 0 || bangumi.subjectId !== subjectId)
            return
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
        if (bangumi.charactersJson !== lastCharactersJson
                || bangumi.relationsJson !== lastRelationsJson
                || bangumi.recsJson !== lastRecsJson) {
            lastCharactersJson = bangumi.charactersJson
            lastRelationsJson = bangumi.relationsJson
            lastRecsJson = bangumi.recsJson
            refreshExtras()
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

    // 条目沿用全系列连续集号时，第一话集号大于 1；流媒体合集条目靠这个偏移
    // 判断未标季数的候选是否可能包含前面季度的分集。
    function episodeOffsetFor(targetSubjectId) {
        if (targetSubjectId !== subjectId)
            return 0
        var list = episodes || []
        for (var i = 0; i < list.length; ++i) {
            var item = list[i]
            if (item && item.ep_type === 0) {
                var first = episodeNumber(item)
                return first > 1 ? Math.round(first - 1) : 0
            }
        }
        return 0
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
        var currentSubject = subjectFor(subjectId)
        if (currentSubject) {
            if (currentSubject.title)
                titles.push(currentSubject.title)
            if (currentSubject.name && titles.indexOf(currentSubject.name) < 0)
                titles.push(currentSubject.name)
            if (currentSubject.name_cn && titles.indexOf(currentSubject.name_cn) < 0)
                titles.push(currentSubject.name_cn)
            if (Array.isArray(currentSubject.aliases)) {
                for (var i = 0; i < currentSubject.aliases.length; i++) {
                    var alias = currentSubject.aliases[i]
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

    function characterName(item) {
        if (!item)
            return ""
        return item.name_cn && item.name_cn.length > 0 ? item.name_cn : (item.name || "")
    }

    function characterCasts(item) {
        if (!item || !Array.isArray(item.casts) || item.casts.length === 0)
            return ""
        return "CV. " + item.casts.join(" / ")
    }

    function openAllCharacters() {
        if (characters.length > 0)
            allCharactersPopup.open()
    }

    function openEpisode(item) {
        if (!item)
            return
        var number = episodeNumber(item)
        var sourceNumber = sourceEpisode(item)
        var currentSubject = subjectFor(subjectId)
        var label = episodeLabel(item)
        var titles = subjectTitles()
        if (item.ep_type !== 0) {
            page.openEpisodeDialog({
                subjectId: subjectId,
                subjectTitle: currentSubject ? currentSubject.title : "",
                subjectCover: currentSubject ? currentSubject.cover : "",
                episodeNumber: number,
                sourceEpisode: sourceNumber,
                episodeOffset: episodeOffsetFor(subjectId),
                episodeType: item.ep_type,
                episodeId: item.id,
                episodeLabel: label,
                titles: titles,
                searchOnOpen: true
            })
            return
        }
        startAutoPlay(number, sourceNumber, label, titles, item.id, null, item.ep_type)
    }

    function applyEpisodeDialogConfig() {
        var dialog = episodeDialogLoader.item
        var config = page.episodeDialogConfig
        if (!dialog || !config)
            return
        dialog.subjectId = config.subjectId
        dialog.subjectTitle = config.subjectTitle
        dialog.subjectCover = config.subjectCover
        dialog.episodeNumber = config.episodeNumber
        dialog.sourceEpisode = config.sourceEpisode
        dialog.episodeOffset = config.episodeOffset || 0
        dialog.episodeType = config.episodeType
        dialog.episodeId = config.episodeId
        dialog.episodeLabel = config.episodeLabel
        dialog.titles = config.titles
        dialog.searchOnOpen = config.searchOnOpen
    }

    function openEpisodeDialog(config) {
        page.episodeDialogConfig = config
        if (episodeDialogLoader.item) {
            page.applyEpisodeDialogConfig()
            episodeDialogLoader.item.open()
        } else {
            page.episodeDialogLoaded = true
        }
    }

    function startAutoPlay(number, sourceNumber, label, titles, episodeId, meta, episodeType,
                           preferredStage) {
        var cancelPending = autoPlayPending || sourceListPending
        autoPlayPending = false
        autoStarted = false
        autoPrimaryStage = ""
        autoSearchStage = ""
        autoPlaybackReached = false
        autoPreferredStage = preferredStage === "stream" || preferredStage === "bt"
            ? preferredStage : ""
        resetAutoAggregation()
        sourceListPending = false
        sourceListRequest = null
        if (cancelPending && source)
            source.clear()
        var metaTitle = meta && meta.subjectTitle ? meta.subjectTitle : ""
        var currentSubject = subjectFor(subjectId)
        var title = metaTitle.length > 0
            ? metaTitle
            : (currentSubject ? currentSubject.title : (titles.length > 0 ? titles[0] : ""))
        var cover = meta && meta.cover !== undefined
            ? meta.cover
            : (currentSubject ? currentSubject.cover : "")
        var playTitle = title.length > 0 ? title + " · " + label : label
        episodeRequest = {
            subjectId: subjectId,
            episode: number,
            sourceEpisode: sourceNumber,
            episodeOffset: episodeOffsetFor(subjectId),
            episodeType: episodeType === undefined ? 0 : episodeType,
            episodeId: episodeId === undefined ? 0 : episodeId,
            subjectTitle: title,
            episodeLabel: label,
            cover: cover,
            titles: titles,
            playTitle: playTitle
        }
        playContext = episodeRequest
        // 换集先停掉当前会话，搜源和取链期间直接显示新集的加载状态，
        // 不再停留在旧视频上等待。
        if (backend)
            backend.stop()
        if (backend && (episodeType === undefined || episodeType === 0)
                && backend.playEpisodeFromHistory(subjectId, number, 0,
                                                  episodeId === undefined ? 0 : episodeId)) {
            historyPlayPending = true
            autoPlayPending = false
            autoStarted = false
            autoPrimaryStage = ""
            autoSearchStage = ""
            autoPlaybackReached = false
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
        sourceListPending = false
        sourceListRequest = null
        autoPrimaryStage = preferredAutoStage()
        beginAutoStageSearch(autoPrimaryStage)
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

    function preferredAutoStage() {
        if (autoPreferredStage === "stream" || autoPreferredStage === "bt")
            return autoPreferredStage
        return source && String(source.playbackPriority || "") === "stream_first"
            ? "stream" : "bt"
    }

    function currentPlaybackStage() {
        var stage = backend ? String(backend.playbackStage || "") : ""
        return stage === "stream" || stage === "bt" ? stage : ""
    }

    function autoStageLabel(stage) {
        return stage === "stream" ? "流媒体线路" : "BT 资源"
    }

    function resetAutoAggregation() {
        autoAggregationTimer.stop()
        autoAggregationReady = false
    }

    function resetAutoFlow() {
        autoPlayPending = false
        autoStarted = false
        autoPrimaryStage = ""
        autoSearchStage = ""
        autoPlaybackReached = false
        autoSyncingBackend = false
        autoPreferredStage = ""
        resetAutoAggregation()
    }

    function finishAutoFlowSuccess() {
        resetAutoFlow()
        episodeSearchBusy = false
        episodeSearchFailed = false
        episodeSearchMessage = ""
    }

    function finishAutoFlowFailure(message) {
        resetAutoFlow()
        episodeSearchBusy = false
        episodeSearchFailed = true
        episodeSearchMessage = message.length > 0
            ? message : "流媒体和 BT 资源都无法播放"
    }

    function beginAutoStageSearch(stage) {
        if (!source || !episodeRequest)
            return
        autoPlayPending = true
        autoStarted = false
        autoPlaybackReached = false
        resetAutoAggregation()
        autoSearchStage = stage
        sourceListPending = false
        sourceListRequest = null
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索" + autoStageLabel(stage) + "…"
        source.searchScoped(episodeRequest.subjectId, episodeRequest.episode,
                            episodeRequest.sourceEpisode,
                            episodeRequest.episodeOffset || 0,
                            JSON.stringify(episodeRequest.titles), stage)
    }

    function advanceAutoStage() {
        if ((!autoPlayPending && !autoStarted) || !episodeRequest)
            return
        if (source && source.busy)
            return
        if (autoSearchStage === autoPrimaryStage) {
            var next = autoSearchStage === "stream" ? "bt" : "stream"
            if (backend) {
                autoSyncingBackend = true
                backend.stop()
                autoSyncingBackend = false
            }
            beginAutoStageSearch(next)
            return
        }
        var message = ""
        if (autoStarted && backend && backend.error.length > 0)
            message = backend.error
        else if (source && source.error.length > 0)
            message = source.error
        else if (source && source.note.length > 0)
            message = source.note
        finishAutoFlowFailure(message)
    }

    function finishAutoPlaybackState() {
        if (autoSyncingBackend)
            return
        if (!backend || (!autoPlayPending && !autoStarted))
            return
        if (autoStarted && backend.hasVideo) {
            autoPlaybackReached = true
            if (!source || !source.busy)
                finishAutoFlowSuccess()
            return
        }
        if (!source || !source.busy) {
            if (autoStarted && backend.autoExhausted)
                advanceAutoStage()
        }
    }

    function finishAutoPlay() {
        if (sourceListPending) {
            finishSourceList()
            return
        }
        if ((!autoPlayPending && !autoStarted) || !source || !backend)
            return
        if (!episodeRequest
                || source.subjectId !== episodeRequest.subjectId
                || source.episode !== episodeRequest.episode) {
            resetAutoFlow()
            episodeSearchBusy = false
            return
        }
        var request = episodeRequest
        var candidates = parseItems(source.releasesJson)
        if (autoPlayPending && !autoStarted && candidates.length > 0) {
            var previewCandidates = parseItems(source.candidatesJson)
            var topCandidate = previewCandidates.length > 0 ? previewCandidates[0] : null
            var preferredReady = !!(topCandidate && topCandidate.preferred === true
                                    && topCandidate.demoted !== true)
            if (source.busy && !autoAggregationReady && !preferredReady) {
                if (!autoAggregationTimer.running)
                    autoAggregationTimer.start()
                return
            }
            autoAggregationTimer.stop()
            autoStarted = true
            autoPlaybackReached = false
            episodeSearchBusy = false
            episodeSearchFailed = false
            episodeSearchMessage = ""
            autoSyncingBackend = true
            backend.playBest(source.releasesJson, request.playTitle, request.subjectId,
                             request.episode, request.sourceEpisode || request.episode, 0,
                             request.subjectTitle, request.episodeLabel, request.cover,
                             request.episodeId)
        }
        if (autoStarted) {
            autoSyncingBackend = true
            backend.updateAutoSources(source.releasesJson, source.busy)
            autoSyncingBackend = false
            if (source.busy)
                return
            if (autoPlaybackReached || backend.hasVideo) {
                finishAutoFlowSuccess()
                return
            }
            if (backend.autoExhausted)
                advanceAutoStage()
            return
        }
        if (source.busy)
            return
        advanceAutoStage()
    }

    function retryEpisodePlay() {
        var request = episodeSearchFailed && episodeRequest
            ? episodeRequest : currentSourceRequest()
        if (!request || !source || source.busy)
            return
        episodeRequest = request
        autoPrimaryStage = preferredAutoStage()
        beginAutoStageSearch(autoPrimaryStage)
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
        var contextSubject = subjectFor(backend.contextSubjectId)
        var baseTitle = contextSubject && contextSubject.title ? contextSubject.title : ""
        var titles = contextSubject ? subjectTitles() : []
        if (titles.length === 0 && backend.title.length > 0) {
            var split = backend.title.indexOf(" · ")
            var fallbackTitle = split > 0
                ? backend.title.slice(0, split) : backend.title
            if (fallbackTitle.length > 0) {
                titles.push(fallbackTitle)
                if (baseTitle.length === 0)
                    baseTitle = fallbackTitle
            }
        }
        return {
            subjectId: backend.contextSubjectId,
            episode: backend.contextEpisode,
            sourceEpisode: backend.contextSourceEpisode > 0
                ? backend.contextSourceEpisode
                : sourceEpisodeFor(Math.round(backend.contextEpisode)),
            episodeOffset: episodeOffsetFor(backend.contextSubjectId),
            episodeType: backend.contextEpisodeType || 0,
            episodeId: backend.contextEpisodeId || 0,
            subjectTitle: baseTitle,
            episodeLabel: label,
            cover: contextSubject && contextSubject.cover ? contextSubject.cover : "",
            titles: titles,
            playTitle: baseTitle.length > 0 ? baseTitle + " · " + label : label
        }
    }

    function loadEpisodeSources() {
        if (!source || source.busy || autoPlayPending)
            return
        var request = episodeSearchFailed && episodeRequest
            ? episodeRequest : currentSourceRequest()
        if (!request)
            return
        episodeRequest = request
        sourceListRequest = request
        sourceListPending = true
        episodeSearchBusy = true
        episodeSearchFailed = false
        episodeSearchMessage = "正在搜索本集资源…"
        source.search(request.subjectId, request.episode, request.sourceEpisode,
                      request.episodeOffset || 0, JSON.stringify(request.titles))
    }

    function finishSourceList() {
        if (!sourceListPending || !source || source.busy
                || !sourceListRequest || !backend)
            return
        if (source.subjectId !== sourceListRequest.subjectId
                || source.episode !== sourceListRequest.episode) {
            sourceListPending = false
            sourceListRequest = null
            episodeSearchBusy = false
            return
        }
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
        var started = autoStarted
        var releasesJson = source ? String(source.releasesJson || "[]") : "[]"
        resetAutoFlow()
        sourceListPending = false
        sourceListRequest = null
        historyPlayPending = false
        episodeSearchBusy = false
        episodeSearchFailed = false
        episodeSearchMessage = ""
        if (pending && source)
            source.clear()
        if (started && backend) {
            backend.updateAutoSources(releasesJson, false)
            if (!backend.hasVideo)
                backend.stop()
        }
        episodeRequest = null
        playContext = null
    }

    function clearPlayContext() {
        cancelAutoPlay()
    }

    function openEpisodeSourceDialog() {
        var request = episodeSearchFailed && episodeRequest
            ? episodeRequest : currentSourceRequest()
        if (!request)
            return
        episodeRequest = request
        page.openEpisodeDialog({
            subjectId: request.subjectId,
            subjectTitle: request.subjectTitle,
            subjectCover: request.cover,
            episodeNumber: request.episode,
            sourceEpisode: request.sourceEpisode,
            episodeOffset: request.episodeOffset || 0,
            episodeType: 0,
            episodeId: request.episodeId || 0,
            episodeLabel: request.episodeLabel,
            titles: request.titles,
            searchOnOpen: false
        })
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
                      item.id, null, item.ep_type, currentPlaybackStage())
    }

    function requestContentLoaded() {
        contentUnloadTimer.stop()
        if (page.contentLoaded || page.contentLoadScheduled)
            return
        page.contentLoadScheduled = true
        Qt.callLater(function () {
            page.contentLoadScheduled = false
            if (page.active || page.playerMode)
                page.contentLoaded = true
        })
    }

    function releaseContentWhenIdle() {
        if (page.active || page.playerMode) {
            requestContentLoaded()
            return
        }
        page.contentLoadScheduled = false
        contentUnloadTimer.restart()
    }

    Timer {
        id: contentUnloadTimer
        interval: theme ? Math.max(350, theme.motionPage) : 500
        repeat: false
        onTriggered: {
            if (!page.active && !page.playerMode)
                page.contentLoaded = false
        }
    }

    onSubjectIdChanged: {
        extrasSkeletonDelay.stop()
        extrasSkeletonArmed = false
        subject = null
        episodes = []
        shownEpisodes = []
        episodeStates = ({})
        lastSubjectJson = ""
        lastEpisodesJson = ""
        lastEpisodeStatesJson = ""
        lastContinueJson = ""
        resumeItem = null
        characters = []
        relations = []
        recs = []
        metaChips = []
        tagItems = []
        infoItems = []
        lastCharactersJson = ""
        lastRelationsJson = ""
        lastRecsJson = ""
        lastCoverUrl = ""
        resetCoverPalette()
        load()
        syncResume()
        syncDetailSkeleton()
        syncExtrasSkeleton()
    }
    onActiveChanged: {
        if (active) {
            requestContentLoaded()
            if (subjectId > 0)
                ensureSubject(subjectId)
        } else {
            releaseContentWhenIdle()
        }
    }

    onPlayerModeChanged: {
        if (page.playerMode)
            requestContentLoaded()
        else
            releaseContentWhenIdle()
    }
    onActiveTypeChanged: refreshShown()
    onEpisodesChanged: syncEpisodeSkeleton()
    onEpisodesLoadingChanged: syncEpisodeSkeleton()
    onSubjectChanged: syncDetailSkeleton()
    onBangumiBusyChanged: syncDetailSkeleton()
    onExtrasLoadingChanged: syncExtrasSkeleton()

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

    Timer {
        id: extrasSkeletonDelay
        interval: 120
        repeat: false
        onTriggered: page.extrasSkeletonArmed = true
    }

    Timer {
        id: autoAggregationTimer
        interval: 1200
        repeat: false
        onTriggered: {
            page.autoAggregationReady = true
            page.finishAutoPlay()
        }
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
            page.finishAutoPlaybackState()
        }
    }

    Connections {
        target: (typeof CoverPalette !== "undefined") ? CoverPalette : null
        function onSampled(url, primary, secondary, ok) {
            var currentSubject = page.subjectFor(page.subjectId)
            var cover = currentSubject && currentSubject.cover ? currentSubject.cover : ""
            if (url !== cover)
                return
            if (ok) {
                page.coverPrimary = primary
                page.coverSecondary = secondary
                page.hasCoverColor = true
            } else {
                page.resetCoverPalette()
            }
        }
    }

    Component.onCompleted: {
        if (page.active || page.playerMode)
            requestContentLoaded()
        lastSubjectJson = bangumi.subjectJson
        lastEpisodesJson = bangumi.episodesJson
        lastEpisodeStatesJson = bangumi.episodeStatesJson
        lastCharactersJson = bangumi.charactersJson
        lastRelationsJson = bangumi.relationsJson
        lastRecsJson = bangumi.recsJson
        lastComment = bangumi.subjectComment
        commentDraft = bangumi.subjectComment
        refreshSubject()
        refreshEpisodes()
        refreshEpisodeStates()
        refreshExtras()
        syncResume()
        syncEpisodeSkeleton()
        syncDetailSkeleton()
        syncExtrasSkeleton()
    }
    SubjectTheme {
        id: pageTheme
        baseTheme: theme
        hasCoverColor: page.hasCoverColor
        coverPrimary: page.coverPrimary
        coverSecondary: page.coverSecondary
    }

    PlayerEpisodeTheme {
        id: playerDialogTheme
        baseTheme: theme
    }

    // KDE Wayland 下交给窗口标题栏的配色（主面板底色 + 封面派生色）。
    readonly property var titleBarPalette: ({
        background: pageTheme.pageBgTop,
        backgroundAlt: pageTheme.pageBgBottom,
        foreground: pageTheme.textPrimary,
        foregroundInactive: pageTheme.textSecondary,
        foregroundMuted: pageTheme.textMuted,
        base: pageTheme.base,
        surfaceRaised: pageTheme.surfaceRaised,
        button: pageTheme.button,
        accent: pageTheme.accent,
        accentForeground: pageTheme.accentForeground,
        accentText: pageTheme.accentText,
        danger: pageTheme.danger,
        success: pageTheme.success
    })

    // 页面底色：SystemPalette 表面 + 封面主 / 辅色按比例混合的渐变底。
    Rectangle {
        id: pageBackground
        anchors.fill: parent
        gradient: Gradient {
            GradientStop {
                position: 0.0
                color: pageTheme.pageBgTop
            }
            GradientStop {
                position: 0.55
                color: pageTheme.mix(pageTheme.pageBgTop, pageTheme.pageBgBottom, 0.55)
            }
            GradientStop {
                position: 1.0
                color: pageTheme.pageBgBottom
            }
        }
    }

    // 单层全宽横向渐变：左主色向右淡出、右辅色向右淡入，避免两块叠层硬边接缝。
    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop { position: 0.0; color: pageTheme.pageGlowPrimary }
            GradientStop {
                position: 0.48
                color: pageTheme.alpha(pageTheme.pageGlowPrimary, 0)
            }
            GradientStop {
                position: 0.52
                color: pageTheme.alpha(pageTheme.pageGlowSecondary, 0)
            }
            GradientStop { position: 1.0; color: pageTheme.pageGlowSecondary }
        }
    }

    // 顶部先与标题栏保持同一纯色，再向下渐入封面辉光，避免标题栏
    // 和详情页之间出现一层可见的色块边界。
    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop {
                position: 0.0
                color: pageTheme.pageBgTop
            }
            GradientStop {
                position: Math.min(1, 96 / Math.max(1, height))
                color: pageTheme.alpha(pageTheme.pageBgTop, 0)
            }
            GradientStop {
                position: 1.0
                color: pageTheme.alpha(pageTheme.pageBgTop, 0)
            }
        }
    }

    DetailSkeleton {
        anchors.fill: parent
        visible: page.showDetailSkeleton
        theme: pageTheme
        wideLayout: page.wideLayout
        sideWidth: page.sideWidth
        mainPadding: page.mainPadding
        gridWidth: page.gridWidth
        gridColumns: page.gridColumns
        tileWidth: page.tileWidth
        compactTiles: !page.episodeThumbsActive
    }

    StatusView {
        anchors.fill: parent
        theme: pageTheme
        visible: !page.subject && !bangumi.busy
        title: "未找到条目"
        detail: "网络异常或条目不可见。"
        actionText: "重试"
        onAction: page.load()
    }

    Item {
        id: detail
        anchors.fill: parent
        anchors.topMargin: 50
        visible: page.subject !== null

        // —— 宽窗口：左栏常驻 + 右栏独立滚动 ——
        Row {
            anchors.fill: parent
            visible: page.wideLayout
            spacing: 0

            Item {
                width: page.sideWidth
                height: parent.height

                Flickable {
                    id: leftFlick
                    anchors.fill: parent
                    clip: true
                    contentWidth: width
                    contentHeight: sideLoader.height
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: KScrollBar { theme: pageTheme }

                    Loader {
                        id: sideLoader
                        width: leftFlick.width
                        height: item ? item.implicitHeight : 0
                        active: page.width > 0 && page.wideLayout && page.subject !== null
                            && page.contentLoaded
                        sourceComponent: sideComponent
                        onItemChanged: if (item) {
                            item.width = Qt.binding(function () { return leftFlick.width })
                            item.height = Qt.binding(function () { return item.implicitHeight })
                        }
                    }
                }
            }

            Rectangle {
                width: 1
                height: parent.height
                color: pageTheme.divider
            }

            Flickable {
                id: rightFlick
                width: parent.width - page.sideWidth - 1
                height: parent.height
                clip: true
                contentWidth: width
                contentHeight: mainLoader.height
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { theme: pageTheme }

                Loader {
                    id: mainLoader
                    width: rightFlick.width
                    height: item ? item.implicitHeight : 0
                    active: page.width > 0 && page.wideLayout && page.subject !== null
                            && page.contentLoaded
                    sourceComponent: mainComponent
                    onItemChanged: if (item) {
                        item.width = Qt.binding(function () { return rightFlick.width })
                        item.height = Qt.binding(function () { return item.implicitHeight })
                    }
                }
            }
        }

        // —— 窄窗口：单栏纵向排列，整页一起滚动 ——
        Flickable {
            id: narrowFlick
            anchors.fill: parent
            visible: !page.wideLayout
            clip: true
            contentWidth: width
            contentHeight: narrowColumn.height
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar { theme: pageTheme }

            Column {
                id: narrowColumn
                width: narrowFlick.width
                spacing: 0

                Loader {
                    id: narrowSideLoader
                    width: narrowColumn.width
                    height: item ? item.implicitHeight : 0
                    active: page.width > 0 && !page.wideLayout && page.subject !== null
                            && page.contentLoaded
                    sourceComponent: sideComponent
                    onItemChanged: if (item) {
                        item.width = Qt.binding(function () { return narrowSideLoader.width })
                        item.height = Qt.binding(function () { return item.implicitHeight })
                    }
                }

                Rectangle {
                    width: parent.width
                    height: 1
                    color: pageTheme.divider
                }

                Loader {
                    id: narrowMainLoader
                    width: narrowColumn.width
                    height: item ? item.implicitHeight : 0
                    active: page.width > 0 && !page.wideLayout && page.subject !== null
                            && page.contentLoaded
                    sourceComponent: mainComponent
                    onItemChanged: if (item) {
                        item.width = Qt.binding(function () { return narrowMainLoader.width })
                        item.height = Qt.binding(function () { return item.implicitHeight })
                    }
                }
            }
        }
    }

    Component {
        id: sideComponent

        SubjectSidePanel {
            controller: page
            theme: pageTheme
            horizontalPadding: page.wideLayout ? 16 : 24

            onPlayRequested: page.playPrimary()
            onCollectionRequested: function (anchor) {
                page.openCollectionMenu(anchor)
            }
            onRecordRequested: function (anchor) {
                page.openRecordMenu(anchor)
            }
        }
    }

    Component {
        id: mainComponent

        SubjectMainSections {
            controller: page
            theme: pageTheme
            horizontalPadding: page.mainPadding

            onBatchRequested: function (anchor) {
                page.openBatchMenu(anchor)
            }
            onRecordRequested: function (anchor) {
                page.openRecordMenu(anchor)
            }
        }
    }

    // —— 顶栏：返回与缓存状态 ——
    Item {
        id: topBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: 18
        anchors.rightMargin: 18
        anchors.topMargin: 12
        height: 30
        z: 20

        Button {
            id: backButton
            text: "← 返回"
            focusPolicy: Qt.NoFocus
            height: 30
            width: backText.implicitWidth + 26
            padding: 0
            Accessible.name: "返回"
            onClicked: page.back()

            background: Rectangle {
                radius: pageTheme.radiusControl
                color: backButton.down
                    ? pageTheme.selected
                    : (backButton.hovered
                       ? pageTheme.hover
                       : pageTheme.controlSurface)
                border.width: 1
                border.color: pageTheme.outlineBorder
            }

            contentItem: Text {
                id: backText
                text: backButton.text
                color: pageTheme.textPrimary
                font.pixelSize: pageTheme.fontBody
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }
        }

        ElidedText {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            visible: page.subject !== null
            text: bangumi.status
            color: pageTheme.textMuted
            font.pixelSize: pageTheme.fontMeta
            elide: Text.ElideRight
            width: Math.min(implicitWidth, parent.width - backButton.width - 24)
        }
    }

    ErrorBanner {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: 52
        width: Math.min(page.width - 40, 1200)
        theme: pageTheme
        text: bangumi.error
        onDismissed: bangumi.clearError()
        z: 30
    }

    Menu {
        id: tileMenu
        parent: page
        property var target: null
        property var anchorItem: null
        topPadding: pageTheme.gapXs
        bottomPadding: pageTheme.gapXs
        leftPadding: pageTheme.gapXs
        rightPadding: pageTheme.gapXs

        onAboutToShow: {
            var point = anchorItem
                ? anchorItem.mapToItem(page, 0, anchorItem.height)
                : Qt.point(0, 0)
            x = Math.max(pageTheme.gapSm,
                Math.min(page.width - width - pageTheme.gapSm, point.x))
            y = Math.min(page.height - height - pageTheme.gapSm, point.y + 2)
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
        property var anchorItem: null
        topPadding: pageTheme.gapXs
        bottomPadding: pageTheme.gapXs
        leftPadding: pageTheme.gapXs
        rightPadding: pageTheme.gapXs

        onAboutToShow: {
            var anchor = anchorItem
            var point = anchor
                ? anchor.mapToItem(page, 0, anchor.height)
                : Qt.point(page.width / 2, page.height / 2)
            x = Math.max(pageTheme.gapSm, Math.min(page.width - width - pageTheme.gapSm,
                point.x + (anchor ? anchor.width : 0) - width))
            y = Math.min(page.height - height - pageTheme.gapSm, point.y + 2)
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
        property var anchorItem: null
        topPadding: pageTheme.gapXs
        bottomPadding: pageTheme.gapXs
        leftPadding: pageTheme.gapXs
        rightPadding: pageTheme.gapXs

        onAboutToShow: {
            var point = anchorItem
                ? anchorItem.mapToItem(page, 0, anchorItem.height)
                : Qt.point(page.width / 2, page.height / 2)
            x = Math.max(pageTheme.gapSm,
                Math.min(page.width - width - pageTheme.gapSm, point.x))
            y = Math.min(page.height - height - pageTheme.gapSm, point.y + 2)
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
        property var anchorItem: null
        width: Math.min(380, page.width - 24)
        padding: pageTheme.gapLg
        modal: false
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        onAboutToShow: {
            var anchor = anchorItem
            var point = anchor
                ? anchor.mapToItem(page, 0, anchor.height)
                : Qt.point(page.width / 2, page.height / 2)
            x = Math.max(pageTheme.gapSm, Math.min(page.width - width - pageTheme.gapSm,
                point.x + (anchor ? anchor.width : 0) - width))
            y = Math.min(page.height - height - pageTheme.gapSm, point.y + 4)
            recordField.text = bangumi.subjectComment
            page.commentDraft = bangumi.subjectComment
        }

        background: Rectangle {
            color: pageTheme.surfaceRaised
            radius: pageTheme.radiusSurface
            border.width: 1
            border.color: pageTheme.hairline
        }

        contentItem: ColumnLayout {
            spacing: pageTheme.gapMd

            RowLayout {
                Layout.fillWidth: true
                spacing: pageTheme.gapSm

                Label {
                    text: "评分"
                    color: pageTheme.textMuted
                    font.pixelSize: pageTheme.fontMeta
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
                                    ? pageTheme.accent
                                    : "transparent"
                                border.width: (index + 1) <= bangumi.subjectRate ? 0 : 1
                                border.color: rateHover.hovered
                                    ? pageTheme.accent : pageTheme.hairline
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
                    color: pageTheme.textSecondary
                    font.pixelSize: pageTheme.fontMeta
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: pageTheme.gapSm

                TextField {
                    id: recordField
                    Layout.fillWidth: true
                    placeholderText: "短评（最多 380 字）"
                    maximumLength: 380
                    selectByMouse: true
                    color: pageTheme.textPrimary
                    enabled: !bangumi.collectionPending
                    Accessible.name: "短评"
                    onTextEdited: page.commentDraft = text
                    onAccepted: page.saveComment()
                }

                KFlatButton {
                    text: "保存"
                    Accessible.name: "保存短评"
                    theme: pageTheme
                    enabled: !bangumi.collectionPending
                             && page.commentDraft.trim() !== bangumi.subjectComment
                    onClicked: page.saveComment()
                }
            }

            KFlatButton {
                text: "清除评分"
                Accessible.name: "清除评分"
                theme: pageTheme
                visible: bangumi.subjectRate > 0
                enabled: !bangumi.collectionPending
                onClicked: bangumi.setSubjectRating(0)
            }
        }
    }

    Popup {
        id: allCharactersPopup
        parent: page
        width: Math.min(760, page.width - 40)
        height: Math.min(560, page.height - 72)
        x: Math.round((page.width - width) / 2)
        y: Math.round((page.height - height) / 2)
        padding: 0
        modal: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        background: Rectangle {
            color: pageTheme.surfaceRaised
            radius: pageTheme.radiusSurface
            border.width: 1
            border.color: pageTheme.hairline
        }

        contentItem: ColumnLayout {
            spacing: 0

            Item {
                Layout.fillWidth: true
                Layout.preferredHeight: 50

                Rectangle {
                    id: allCharsBar
                    anchors.left: parent.left
                    anchors.leftMargin: 20
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 16
                    radius: 2
                    color: pageTheme.accent
                }

                Text {
                    anchors.left: allCharsBar.right
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: "全部角色"
                    color: pageTheme.textPrimary
                    font.pixelSize: 15
                    font.bold: true
                }

                Text {
                    anchors.left: allCharsBar.right
                    anchors.leftMargin: 76
                    anchors.verticalCenter: parent.verticalCenter
                    text: "共 " + page.characters.length + " 位"
                    color: pageTheme.textMuted
                    font.pixelSize: 11
                }

                KFlatButton {
                    anchors.right: parent.right
                    anchors.rightMargin: 16
                    anchors.verticalCenter: parent.verticalCenter
                    text: "关闭"
                    Accessible.name: "关闭全部角色"
                    theme: pageTheme
                    onClicked: allCharactersPopup.close()
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: pageTheme.divider
            }

            Flickable {
                id: allCharsFlick
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                contentWidth: width
                contentHeight: allCharsFlow.height + 32
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { theme: pageTheme }

                Flow {
                    id: allCharsFlow
                    x: 18
                    y: 16
                    width: allCharsFlick.width - 36
                    spacing: 14

                    Repeater {
                        model: page.characters

                        delegate: Item {
                            required property var modelData

                            width: 76
                            height: 106

                            Column {
                                width: parent.width
                                spacing: 4

                                Item {
                                    width: 58
                                    height: 58
                                    anchors.horizontalCenter: parent.horizontalCenter

                                    RoundedImage {
                                        id: allCharImage
                                        anchors.fill: parent
                                        source: modelData.avatar || ""
                                        radius: width / 2
                                        borderWidth: 1
                                        borderColor: pageTheme.hairline
                                        backgroundColor: pageTheme.surfaceRaised
                                        fillMode: Image.PreserveAspectCrop
                                        verticalAlignment: Image.Top
                                        asynchronous: true
                                        cache: true
                                    }

                                    Text {
                                        anchors.centerIn: parent
                                        visible: allCharImage.status !== Image.Ready
                                        text: page.characterName(modelData).charAt(0) || "?"
                                        color: pageTheme.textMuted
                                        font.pixelSize: 20
                                        font.bold: true
                                    }
                                }

                                ElidedText {
                                    width: parent.width
                                    text: page.characterName(modelData)
                                    color: pageTheme.textPrimary
                                    font.pixelSize: 11
                                    font.bold: true
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }

                                ElidedText {
                                    width: parent.width
                                    visible: text.length > 0
                                    text: page.characterCasts(modelData)
                                    color: pageTheme.textMuted
                                    font.pixelSize: 10
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Loader {
        id: episodeDialogLoader
        anchors.fill: parent
        active: page.episodeDialogLoaded
        sourceComponent: episodeDialogComponent
        onLoaded: {
            page.applyEpisodeDialogConfig()
            item.open()
        }
    }

    Component {
        id: episodeDialogComponent

        EpisodeDialog {
            id: episodeDialog
            source: page.source
            backend: page.backend
            theme: page.playerMode ? playerDialogTheme : pageTheme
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
}

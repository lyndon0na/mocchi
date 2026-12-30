import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Shapes

import io.mocchi 1.0

Item {
    id: page

    property var backend
    property var theme
    property var episodePage: null
    property var playContext: null
    property var bangumi: null
    property var source: null
    property var danmaku: null
    property bool active: false
    property bool isFullscreen: false
    readonly property var danmakuComments: danmaku
        ? JSON.parse(danmaku.commentsJson || "[]") : []
    // KDE Wayland 下交给窗口标题栏的配色（与播放器底幕、顶部渐变一致）。
    readonly property var titleBarPalette: ({
        background: theme.videoBackdrop,
        backgroundAlt: theme.videoBackdrop,
        foreground: theme.videoText,
        foregroundInactive: theme.videoTextMuted,
        foregroundMuted: theme.videoTextMuted,
        base: theme.videoBackdrop,
        surfaceRaised: theme.chromeLift,
        button: theme.chromeLift,
        accent: theme.accent,
        accentForeground: theme.accentForeground,
        accentText: theme.videoText,
        danger: theme.chromeDanger,
        success: theme.success
    })
    signal back()
    signal toggleFullscreen()
    signal retrySearchRequested()
    signal chooseSourceRequested()
    signal sourceSearchRequested()
    signal backgroundDownloadRequested()
    signal nextPlayRequested(var item)
    signal episodePlayRequested(var item)

    PlayerEpisodeTheme {
        id: episodeTheme
        baseTheme: page.theme
    }

    property string currentVideo: ""
    property bool chromeVisible: true
    property string lastSourcesJson: ""
    property var sources: []
    readonly property var sourceMenuRows: groupCandidateRows(sources)
    property var sourceMenuAnchor: null
    readonly property real sourceMenuPreferredWidth: {
        var itemPadding = page.theme.gapSm * 2
        var markerWidth = 32
        var widest = sourceMetrics.advanceWidth("换下一个源") + itemPadding
        for (var i = 0; i < page.sources.length; ++i) {
            var label = page.sources[i].label || ""
            if (page.sources[i].failed)
                label += "（不可用）"
            widest = Math.max(widest,
                sourceMetrics.advanceWidth(label) + itemPadding + markerWidth)
        }
        return Math.min(Math.max(184, widest + page.theme.gapXs * 2),
            Math.max(184, page.width - 32))
    }
    property var pendingNext: null
    property int pendingNextSeconds: 5
    property bool episodeSearchBusy: false
    property bool episodeSearchFailed: false
    property string episodeSearchMessage: ""
    property bool manualSourceSelected: false
    property bool episodePanelOpen: true
    // 进入全屏前的展开状态，退出全屏时恢复；全屏内默认收起。
    property bool preFullscreenPanelOpen: true

    readonly property int episodePanelWidth: 300
    readonly property bool playContextCurrent: playContext && playContext.subjectId > 0
        && (episodeSearchBusy || episodeSearchFailed
            || backend === null
            || backend.contextSubjectId !== playContext.subjectId
            || backend.contextEpisode <= 0)
    readonly property int contextSubjectId: playContextCurrent
        ? playContext.subjectId
        : (backend !== null ? backend.contextSubjectId : 0)
    readonly property bool episodePanelAvailable: backend !== null
        && contextSubjectId > 0
        && episodePage !== null
        && episodePage.subjectId === contextSubjectId
    readonly property bool episodePanelShown: episodePanelAvailable
        && episodePanelOpen
    property real episodePanelInset: episodePanelShown ? episodePanelWidth : 0

    Behavior on episodePanelInset {
        NumberAnimation {
            duration: page.theme.motionPage
            easing.type: Easing.OutCubic
        }
    }

    onIsFullscreenChanged: {
        if (isFullscreen) {
            preFullscreenPanelOpen = episodePanelOpen
            episodePanelOpen = false
        } else {
            episodePanelOpen = preFullscreenPanelOpen
        }
    }

    onPlayContextChanged: {
        page.syncedEpisodeContextId = 0
        if (episodePage && playContext && playContext.subjectId > 0) {
            page.syncedEpisodeContextId = playContext.subjectId
            episodePage.ensureSubject(playContext.subjectId)
        }
    }

    HoverHandler {
        id: pageHover
        onHoveredChanged: {
            if (!page.active)
                return
            if (hovered)
                page.closeHoverMenuOnMainEnter()
            else
                page.holdHoverMenu()
        }
    }

    property bool seeking: false
    property bool volumeOpen: false
    property bool speedOpen: false
    property bool subStyleOpen: false
    property bool danmakuPanelOpen: false
    property bool danmakuTitleDialogOpen: false
    property string lastDanmakuRequestKey: ""
    // 悬停目标与“由悬停展开”的菜单：后者在鼠标移出后自动收起；
    // 点击展开的菜单仍保持原来的常驻行为。
    property string hoverMenuTarget: ""
    property string hoverMenuOpened: ""
    property string hoverMenuInside: ""
    property int speedPercent: 100
    property string osdText: ""
    property var chapters: []
    property string lastChaptersJson: ""
    property bool chaptersFresh: false
    property int syncedEpisodeContextId: 0
    property string lastCacheRangesJson: ""
    property var cacheRanges: []
    property int hoveredChapter: -1
    property int previewChapter: -1
    property bool hoverSeekActive: false
    property real hoverSeekX: 0
    property real hoverSeekTime: 0
    property real hoverSeekFraction: 0
    property real seekTipY: 0

    readonly property bool menuOpen: trackMenu.opened
    readonly property bool overlayOpen: volumeOpen || speedOpen || subStyleOpen
                                        || danmakuPanelOpen || danmakuTitleDialogOpen
                                        || menuOpen || sourceMenu.opened || moreMenu.opened
    readonly property bool chromePinned: backend === null || !backend.hasVideo
        || backend.paused || backend.ended
        || seekSlider.pressed || volumeOpen || speedOpen || subStyleOpen
        || danmakuPanelOpen || danmakuTitleDialogOpen
        || menuOpen || sourceMenu.opened || moreMenu.opened
        || topHover.hovered || bottomHover.hovered
    /// 底栏弹出层统一底边：贴着控制按钮上沿再留 8px。
    readonly property real popupBottomY: bottomBar.y + 20

    // 搜索新番剧期间 backend.title 仍是上一部的标题；此时播放请求携带的
    // playContext 已经是新的，先用它的标题，等真正开播后再切回 backend。
    readonly property string displayTitle: {
        if (playContext && playContext.subjectId > 0
                && (episodeSearchBusy || episodeSearchFailed)
                && playContext.playTitle && playContext.playTitle.length > 0)
            return playContext.playTitle
        return backend && backend.title ? backend.title : ""
    }

    readonly property string statusLine: {
        if (backend === null)
            return ""
        if (backend.error.length > 0)
            return backend.error
        if (backend.resolving)
            return backend.resolveStatus
        if (backend.preparing)
            return backend.status
        if (backend.btActive && !backend.hasVideo)
            return backend.btStatus
        if (backend.hasVideo && backend.fileName.length > 0
                && backend.fileName !== backend.title)
            return backend.fileName
        return backend.hasVideo ? backend.status : ""
    }

    readonly property var enabledSourceNames: {
        if (source === null)
            return []
        var names = []
        if (source.builtinSourcesEnabled) {
            if (source.anibtEnabled)
                names.push("AniBT")
            if (source.animegardenEnabled)
                names.push("AnimeGarden")
            if (source.mikanByIdEnabled)
                names.push("Mikan")
            if (source.dmhyEnabled)
                names.push("动漫花园")
            if (source.mikanEnabled)
                names.push("Mikan RSS")
            if (source.nyaaEnabled)
                names.push("Nyaa")
        }
        var kazumiPlugins = []
        try {
            kazumiPlugins = JSON.parse(source.kazumiPluginsJson || "[]")
        } catch (error) {
            kazumiPlugins = []
        }
        for (var k = 0; k < kazumiPlugins.length; ++k) {
            var kazumiPlugin = kazumiPlugins[k]
            if (kazumiPlugin.enabled && kazumiPlugin.supported)
                names.push(String(kazumiPlugin.name || "Kazumi 插件"))
        }
        var subscriptions = []
        try {
            subscriptions = JSON.parse(source.subscriptionsJson || "[]")
        } catch (error) {
            subscriptions = []
        }
        for (var i = 0; i < subscriptions.length; ++i) {
            var subscriptionSources = subscriptions[i].sources || []
            for (var j = 0; j < subscriptionSources.length; ++j) {
                var item = subscriptionSources[j]
                if (item.enabled && item.supported)
                    names.push(String(item.name || item.id || "订阅源"))
            }
        }
        return names
    }
    readonly property string enabledSourceSummary: enabledSourceNames.length > 0
        ? enabledSourceNames.join(" / ") : "未启用资源站，请到设置开启"

    readonly property bool loadingVisible: backend !== null && !backend.hasVideo
        && (episodeSearchBusy || backend.resolving || backend.btActive
            || backend.preparing)
    readonly property bool loadingSourceActive: episodeSearchBusy
    readonly property bool loadingStreamActive: !episodeSearchBusy && backend !== null
        && (backend.resolving || backend.btActive || backend.preparing)
    readonly property bool loadingResolveActive: !episodeSearchBusy && backend !== null
        && backend.resolving
    readonly property bool loadingPrepareActive: !episodeSearchBusy && backend !== null
        && (backend.btActive || backend.preparing)
    readonly property bool loadingWaitingCandidates: loadingResolveActive
        && backend.resolveStatus === "当前资源不可用，继续检索其他来源…"

    readonly property string loadingTitle: {
        if (episodeSearchBusy)
            return episodeSearchMessage.length > 0
                ? episodeSearchMessage : qsTr("正在搜索本集资源…")
        if (backend !== null && backend.resolving)
            return qsTr("正在解析资源…")
        return qsTr("正在准备播放…")
    }
    readonly property string loadingSubtitle: {
        if (episodeSearchBusy)
            return displayTitle.length > 0
                ? displayTitle : enabledSourceSummary
        if (backend !== null && backend.resolving && backend.resolveStatus.length > 0)
            return backend.resolveStatus
        if (backend !== null && backend.btActive && backend.btStatus.length > 0)
            return backend.btStatus
        if (backend !== null && backend.preparing && backend.status.length > 0)
            return backend.status
        return displayTitle
    }
    readonly property var searchCandidates: {
        if (source === null)
            return []
        try {
            var value = JSON.parse(source.candidatesJson || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }
    readonly property string loadingSourceDetail: {
        if (episodeSearchBusy) {
            if (searchCandidates.length > 0)
                return qsTr("%1 条候选 · 继续检索")
                    .arg(searchCandidates.length)
            return enabledSourceSummary
        }
        if (manualSourceSelected && backend !== null
                && backend.resourceName.length > 0)
            return qsTr("正在加载：%1").arg(backend.resourceName)
        if (sources.length > 0)
            return qsTr("已找到 %1 条候选").arg(sources.length)
        if (backend !== null && backend.resourceName.length > 0)
            return qsTr("正在加载：%1").arg(backend.resourceName)
        return qsTr("加载所选资源")
    }
    readonly property string loadingCandidateStatus: {
        if (episodeSearchBusy)
            return searchCandidates.length > 0
                ? qsTr("已找到 %1 条 · 检索中").arg(searchCandidates.length)
                : qsTr("检索中")
        if (sources.length > 0) {
            if (manualSourceSelected)
                return qsTr("当前资源")
            if (loadingWaitingCandidates)
                return qsTr("等待更多候选")
            if (loadingResolveActive || loadingPrepareActive) {
                for (var i = 0; i < sources.length; ++i) {
                    if (sources[i].active && !sources[i].failed)
                        return qsTr("第 %1 / %2 条").arg(i + 1).arg(sources.length)
                }
            }
            return qsTr("%1 条候选").arg(sources.length)
        }
        if (backend !== null && backend.resourceName.length > 0)
            return qsTr("当前资源")
        return qsTr("准备中")
    }
    readonly property int loadingCandidateRowHeight: 42
    readonly property int loadingCandidateSpacing: 8
    readonly property int loadingCandidateVisibleRows: 3
    readonly property int loadingCandidateViewportHeight:
        loadingCandidateRowHeight * loadingCandidateVisibleRows
        + loadingCandidateSpacing * (loadingCandidateVisibleRows - 1)
    property int lastActiveCandidateRow: -1
    readonly property var loadingCandidates: {
        if (episodeSearchBusy)
            return searchCandidates
        if (sources.length > 0) {
            for (var i = 0; i < sources.length; ++i) {
                if (sources[i] && sources[i].active && !sources[i].failed)
                    return [sources[i]]
            }
            for (var j = 0; j < sources.length; ++j) {
                if (sources[j] && sources[j].active)
                    return [sources[j]]
            }
            return []
        }
        if (backend === null
                || (!backend.resolving && !backend.btActive && !backend.preparing))
            return []
        var name = backend.resourceName || ""
        return name.length > 0
            ? [{ index: 0, label: name, title: "", active: true }] : []
    }
    readonly property string loadingResolveDetail: {
        if (loadingWaitingCandidates)
            return qsTr("等待更多候选")
        if (loadingResolveActive)
            return backend.streamResolving ? qsTr("流媒体播放") : qsTr("PikPak 播放")
        if (loadingPrepareActive)
            return backend.preparing ? qsTr("流媒体播放") : qsTr("BT 播放")
        if (episodeSearchBusy)
            return qsTr("自动选择来源")
        return qsTr("等待候选资源")
    }
    readonly property string loadingPrepareDetail: {
        if (loadingPrepareActive && backend !== null && backend.btStatus.length > 0)
            return backend.btStatus
        if (backend !== null && backend.preparing && backend.status.length > 0)
            return backend.status
        if (loadingResolveActive)
            return backend.streamResolving ? qsTr("等待直链") : qsTr("等待取链")
        if (episodeSearchBusy)
            return qsTr("等待候选")
        return ""
    }

    function refreshSources() {
        if (backend === null)
            return
        if (episodeSearchBusy)
            return
        // 搜源失败时可能还停在上一条目的播放上下文，不能把上一集的候选
        // 当成当前目标剧集的资源展示和切换。
        if (playContext && playContext.subjectId > 0
                && (backend.contextSubjectId !== playContext.subjectId
                    || Math.abs(backend.contextEpisode - playContext.episode) > 0.01)) {
            if (sources.length > 0 || lastSourcesJson.length > 0) {
                sources = []
                lastSourcesJson = ""
            }
            return
        }
        var text = backend.sourcesJson || "[]"
        if (text === lastSourcesJson)
            return
        lastSourcesJson = text
        try {
            var value = JSON.parse(text)
            sources = Array.isArray(value) ? value : []
        } catch (error) {
            sources = []
        }
    }

    function chooseSource(index) {
        if (page.backend === null)
            return
        for (var i = 0; i < page.sources.length; ++i) {
            var item = page.sources[i]
            if (item && item.index === index && item.failed)
                return
        }
        page.manualSourceSelected = true
        page.backend.playSource(index)
    }

    function sourceIconUrl(url) {
        var text = String(url || "").trim()
        return text.length > 0
            ? "image://sourceicon/" + encodeURIComponent(text) : ""
    }

    function candidateKey(item) {
        var key = (item.key || "").trim()
        if (key.length > 0)
            return key
        return "fallback:" + (item.label || "") + "\u0001" + (item.title || "")
    }

    function groupCandidateRows(items) {
        if (!Array.isArray(items))
            return []
        var entries = []
        var groups = {}
        for (var i = 0; i < items.length; ++i) {
            var item = items[i]
            if (!item)
                continue
            var groupKey = String(item.groupKey || "").trim()
            if (groupKey.length > 0) {
                var slot = "g:" + groupKey
                var group = groups[slot]
                if (!group) {
                    group = {
                        rowType: "group",
                        rowKey: "group:" + groupKey,
                        candidateIndex: -1,
                        label: String(item.groupLabel || "流媒体源"),
                        iconUrl: String(item.iconUrl || ""),
                        title: "",
                        active: false,
                        indent: false,
                        children: []
                    }
                    groups[slot] = group
                    entries.push(group)
                }
                group.children.push({
                    rowType: "item",
                    rowKey: candidateKey(item),
                    candidateIndex: item.index !== undefined ? item.index : i,
                    label: String(item.channel || item.label || ""),
                    title: String(item.detail || item.title || ""),
                    active: !!item.active,
                    failed: !!item.failed,
                    indent: true
                })
                continue
            }
            entries.push({
                rowType: "item",
                rowKey: candidateKey(item),
                candidateIndex: item.index !== undefined ? item.index : i,
                label: String(item.label || ""),
                title: String(item.title || ""),
                active: !!item.active,
                failed: !!item.failed,
                indent: false
            })
        }
        var rows = []
        for (var e = 0; e < entries.length; ++e) {
            var entry = entries[e]
            if (entry.rowType === "group") {
                rows.push({
                    rowType: "group",
                    rowKey: entry.rowKey,
                    candidateIndex: -1,
                    label: entry.label,
                    iconUrl: entry.iconUrl,
                    title: "",
                    active: false,
                    indent: false
                })
                for (var c = 0; c < entry.children.length; ++c)
                    rows.push(entry.children[c])
            } else {
                rows.push(entry)
            }
        }
        return rows
    }

    function normalizedCandidateTitle(item) {
        return (item.title || "").toLowerCase().replace(/\s+/g, "")
    }

    function sameCandidateIdentity(row, item) {
        var rowKey = row.rowKey || candidateKey(row)
        var itemKey = candidateKey(item)
        if (rowKey === itemKey)
            return true
        var rowTitle = normalizedCandidateTitle(row)
        if (rowTitle.length === 0 || rowTitle !== normalizedCandidateTitle(item))
            return false
        var rowIsTitle = rowKey.indexOf("title:") === 0
        var itemIsTitle = itemKey.indexOf("title:") === 0
        var rowIsHash = rowKey.indexOf("hash:") === 0
        var itemIsHash = itemKey.indexOf("hash:") === 0
        return (rowIsTitle && itemIsHash) || (rowIsHash && itemIsTitle)
    }

    function uniqueLoadingCandidates(items) {
        var unique = []
        for (var i = 0; i < items.length; ++i) {
            var item = items[i]
            if (!item)
                continue
            var key = candidateKey(item)
            var title = normalizedCandidateTitle(item)
            var skip = false
            for (var j = 0; j < unique.length; ++j) {
                var existing = unique[j]
                var existingKey = candidateKey(existing)
                if (existingKey === key) {
                    skip = true
                    break
                }
                if (title.length === 0
                        || title !== normalizedCandidateTitle(existing))
                    continue
                if (key.indexOf("hash:") === 0
                        && existingKey.indexOf("title:") === 0) {
                    unique[j] = item
                    skip = true
                    break
                }
                if (existingKey.indexOf("hash:") === 0
                        && key.indexOf("title:") === 0) {
                    skip = true
                    break
                }
            }
            if (!skip)
                unique.push(item)
        }
        return unique
    }

    function updateCandidateRow(pos, item, itemKey, indexValue) {
        var current = candidateModel.get(pos)
        var currentKey = current.rowKey || candidateKey(current)
        if (currentKey !== itemKey)
            candidateModel.setProperty(pos, "rowKey", itemKey)
        if (current.candidateIndex !== indexValue)
            candidateModel.setProperty(pos, "candidateIndex", indexValue)
        var label = item.label || ""
        if (current.label !== label)
            candidateModel.setProperty(pos, "label", label)
        var title = item.title || ""
        if (current.title !== title)
            candidateModel.setProperty(pos, "title", title)
        if (current.active !== !!item.active)
            candidateModel.setProperty(pos, "active", !!item.active)
        if (current.failed !== !!item.failed)
            candidateModel.setProperty(pos, "failed", !!item.failed)
    }

    function syncLoadingCandidates() {
        var next = uniqueLoadingCandidates(page.loadingCandidates || [])
        if (candidateModel.count === 1 && next.length === 1) {
            var single = next[0]
            updateCandidateRow(0, single, candidateKey(single),
                single.index !== undefined ? single.index : 0)
            Qt.callLater(page.ensureActiveCandidateVisible)
            return
        }
        var seenRows = {}
        for (var i = candidateModel.count - 1; i >= 0; --i) {
            var row = candidateModel.get(i)
            var key = row.rowKey || candidateKey(row)
            if (seenRows["row:" + key]) {
                candidateModel.remove(i)
                continue
            }
            seenRows["row:" + key] = true
        }

        var rows = []
        for (var r = 0; r < candidateModel.count; ++r)
            rows.push(candidateModel.get(r))

        var desiredRows = []
        var usedRows = {}
        for (var pos = 0; pos < next.length; ++pos) {
            var item = next[pos]
            var itemKey = candidateKey(item)
            var matchedKey = ""
            for (var exact = 0; exact < rows.length; ++exact) {
                var exactKey = rows[exact].rowKey || candidateKey(rows[exact])
                if (!usedRows["row:" + exactKey] && exactKey === itemKey) {
                    matchedKey = exactKey
                    break
                }
            }
            if (matchedKey.length === 0) {
                for (var alias = 0; alias < rows.length; ++alias) {
                    var aliasKey = rows[alias].rowKey || candidateKey(rows[alias])
                    if (!usedRows["row:" + aliasKey]
                            && sameCandidateIdentity(rows[alias], item)) {
                        matchedKey = aliasKey
                        break
                    }
                }
            }
            desiredRows.push(matchedKey)
            if (matchedKey.length > 0)
                usedRows["row:" + matchedKey] = true
        }

        for (var remove = candidateModel.count - 1; remove >= 0; --remove) {
            var removeKey = candidateModel.get(remove).rowKey
                || candidateKey(candidateModel.get(remove))
            if (!usedRows["row:" + removeKey])
                candidateModel.remove(remove)
        }

        for (var pos = 0; pos < next.length; ++pos) {
            var item = next[pos]
            var itemKey = candidateKey(item)
            var indexValue = item.index !== undefined ? item.index : pos
            if (desiredRows[pos].length === 0) {
                candidateModel.insert(pos, {
                    rowKey: itemKey,
                    candidateIndex: indexValue,
                    label: item.label || "",
                    title: item.title || "",
                    active: !!item.active,
                    failed: !!item.failed
                })
                continue
            }
            var found = pos
            while (found < candidateModel.count) {
                var current = candidateModel.get(found)
                var currentKey = current.rowKey || candidateKey(current)
                if (currentKey === desiredRows[pos])
                    break
                ++found
            }
            if (found >= candidateModel.count)
                continue
            if (found !== pos)
                candidateModel.move(found, pos, 1)
            updateCandidateRow(pos, item, itemKey, indexValue)
        }
        Qt.callLater(page.ensureActiveCandidateVisible)
    }

    function activeCandidateRowIndex() {
        for (var i = 0; i < candidateModel.count; ++i) {
            var row = candidateModel.get(i)
            if (row && row.active && !row.failed)
                return i
        }
        return -1
    }

    function ensureActiveCandidateVisible() {
        if (!page.loadingVisible) {
            page.lastActiveCandidateRow = -1
            return
        }
        var index = page.activeCandidateRowIndex()
        if (index < 0) {
            page.lastActiveCandidateRow = -1
            return
        }
        if (index === page.lastActiveCandidateRow)
            return
        page.lastActiveCandidateRow = index
        candidateListView.positionViewAtIndex(index, ListView.Contain)
    }

    function refreshChapters() {
        if (backend === null) {
            chapters = []
            lastChaptersJson = ""
            return
        }
        var text = backend.chaptersJson() || "[]"
        if (text === lastChaptersJson)
            return
        lastChaptersJson = text
        try {
            var value = JSON.parse(text)
            chapters = Array.isArray(value) ? value : []
        } catch (error) {
            chapters = []
        }
    }

    function refreshCacheRanges() {
        if (backend === null) {
            cacheRanges = []
            return
        }
        var text = backend.cacheRangesJson || "[]"
        if (text === lastCacheRangesJson)
            return
        lastCacheRangesJson = text
        try {
            var value = JSON.parse(text)
            cacheRanges = Array.isArray(value) ? value : []
        } catch (error) {
            cacheRanges = []
        }
    }

    function scheduleNext(next) {
        if (!next || !next.item)
            return
        pendingNext = next
        pendingNextSeconds = 5
        nextTimer.restart()
    }

    function cancelNext() {
        if (nextTimer.running)
            nextTimer.stop()
        if (pendingNext !== null)
            pendingNext = null
        if (pendingNextSeconds !== 5)
            pendingNextSeconds = 5
    }

    function playNextNow() {
        var next = pendingNext
        cancelNext()
        if (next && next.item)
            nextPlayRequested(next.item)
    }

    function showChrome() {
        chromeVisible = true
        if (chromePinned)
            hideTimer.stop()
        else
            hideTimer.restart()
    }

    function syncFromBackend() {
        if (backend === null || !page.active)
            return
        refreshSources()
        refreshCacheRanges()
        syncEpisodeContext()
        syncDanmakuContext()
        if (!page.speedOpen)
            page.speedPercent = Math.round(backend.speed * 100)
        if (!page.backend.hasVideo) {
            page.chaptersFresh = false
            if (page.chapters.length > 0 || page.lastChaptersJson !== "[]") {
                page.chapters = []
                page.lastChaptersJson = "[]"
            }
        } else if (!page.backend.playing) {
            page.chaptersFresh = false
        } else if (!page.chaptersFresh) {
            refreshChapters()
            page.chaptersFresh = true
        }
    }

    // 从“继续观看”进入播放器时，详情页可能还停在上一条目；
    // 这里按播放上下文把详情页切到当前番剧，右侧面板才能列出本篇。
    function syncEpisodeContext() {
        if (backend === null || episodePage === null)
            return
        var id = contextSubjectId
        if (id <= 0 || id === page.syncedEpisodeContextId)
            return
        page.syncedEpisodeContextId = id
        episodePage.ensureSubject(id)
    }

    // 按实际播放上下文请求弹幕。backend.context* 来自真正开播的会话；
    // 标题与年份优先取当前详情页，取不到时由播放上下文兜底。
    function syncDanmakuContext() {
        if (!danmaku || backend === null)
            return
        var subjectId = backend.contextSubjectId || 0
        var episodeId = backend.contextEpisodeId || 0
        var episode = backend.contextEpisode || 0
        var sourceEpisode = backend.contextSourceEpisode || 0
        var episodeType = backend.contextEpisodeType || 0
        if (subjectId <= 0 || (episode <= 0 && sourceEpisode <= 0)) {
            if (page.lastDanmakuRequestKey.length > 0) {
                page.lastDanmakuRequestKey = ""
                danmaku.clear()
            }
            return
        }

        var subject = null
        if (episodePage && episodePage.subjectId === subjectId)
            subject = episodePage.subject
        var contextMatches = playContext && playContext.subjectId === subjectId
        var quick = subjectId + "|" + episodeId + "|" + Math.round(episode * 100)
            + "|" + sourceEpisode + "|" + episodeType
            + "|" + (subject ? "s" : "n") + "|" + (contextMatches ? "p" : "n")
        if (quick === page.lastDanmakuRequestKey)
            return
        page.lastDanmakuRequestKey = quick

        var titles = []
        if (contextMatches && Array.isArray(playContext.titles)) {
            for (var i = 0; i < playContext.titles.length; ++i) {
                var playTitle = playContext.titles[i]
                if (playTitle && titles.indexOf(String(playTitle)) < 0)
                    titles.push(String(playTitle))
            }
        }
        if (episodePage && episodePage.subjectId === subjectId
                && typeof episodePage.subjectTitles === "function") {
            try {
                var extraTitles = episodePage.subjectTitles()
                if (Array.isArray(extraTitles)) {
                    for (var j = 0; j < extraTitles.length; ++j) {
                        var extraTitle = extraTitles[j]
                        if (extraTitle && titles.indexOf(String(extraTitle)) < 0)
                            titles.push(String(extraTitle))
                    }
                }
            } catch (error) {
                // 详情页还没准备好时继续用播放上下文的标题。
            }
        }

        var subjectTitle = ""
        if (contextMatches && playContext.subjectTitle)
            subjectTitle = String(playContext.subjectTitle)
        if (subjectTitle.length === 0 && subject)
            subjectTitle = String(subject.title || subject.name_cn || subject.name || "")
        if (subjectTitle.length === 0 && backend.title) {
            var split = backend.title.indexOf(" · ")
            subjectTitle = split > 0 ? backend.title.slice(0, split) : backend.title
        }
        if (subjectTitle.length > 0 && titles.indexOf(subjectTitle) < 0)
            titles.unshift(subjectTitle)

        var episodeLabel = backend.contextEpisodeLabel || ""
        if (episodeLabel.length === 0 && contextMatches && playContext.episodeLabel)
            episodeLabel = String(playContext.episodeLabel)

        var year = 0
        if (subject && subject.date) {
            var parsedYear = parseInt(String(subject.date).substring(0, 4), 10)
            if (isFinite(parsedYear))
                year = parsedYear
        }
        var totalEpisodes = 0
        if (subject) {
            if (subject.total_episodes > 0)
                totalEpisodes = subject.total_episodes
            else if (subject.eps > 0)
                totalEpisodes = subject.eps
        }

        danmaku.load(subjectId, episodeId, episode, sourceEpisode, episodeType,
                     subjectTitle, episodeLabel, JSON.stringify(titles),
                     year, totalEpisodes)
    }

    function clearPlayContext() {
        if (episodePage && episodePage.clearPlayContext)
            episodePage.clearPlayContext()
    }

    function stepVolume(delta) {
        if (backend === null || !backend.hasVideo || delta === 0)
            return
        var steps = Math.sign(delta) * Math.max(1, Math.round(Math.abs(delta) / 120))
        page.setVolume(backend.volume + steps * 5)
        page.showChrome()
    }

    function setVolume(value) {
        if (backend === null || !backend.hasVideo)
            return
        value = Math.max(0, Math.min(100, Math.round(value)))
        if (backend.muted)
            backend.toggleMute()
        backend.setVolume(value)
        if (!volumeOpen)
            flashOsd(qsTr("音量 %1%").arg(value))
        page.showChrome()
    }

    function toggleMute() {
        if (backend === null || !backend.hasVideo)
            return
        var muted = !backend.muted
        backend.toggleMute()
        flashOsd(muted ? qsTr("静音") : qsTr("音量 %1%").arg(backend.volume))
        page.showChrome()
    }

    function volumeIconName() {
        if (backend === null || backend.muted || backend.volume <= 0)
            return "volume-x"
        if (backend.volume < 34)
            return "volume"
        if (backend.volume < 67)
            return "volume-2"
        return "volume-3"
    }

    function clockText(seconds) {
        if (!isFinite(seconds) || seconds < 0)
            seconds = 0
        var total = Math.floor(seconds)
        var h = Math.floor(total / 3600)
        var m = Math.floor((total % 3600) / 60)
        var s = total % 60
        var mm = (m < 10 ? "0" : "") + m
        var ss = (s < 10 ? "0" : "") + s
        return h > 0 ? h + ":" + mm + ":" + ss : mm + ":" + ss
    }

    function speedLabel(value) {
        return (Number(value) / 100).toFixed(2).replace(/\.?0+$/, "") + "×"
    }

    function anime4kTierLabel(mode) {
        if (mode === 0)
            return "关闭"
        if (mode === 1)
            return "A 高画质"
        if (mode === 2)
            return "B 均衡"
        if (mode === 3)
            return "C 轻量"
        return "自动"
    }

    function chapterLabel(chapter, index) {
        if (!chapter)
            return ""
        var title = chapter.title ? chapter.title.trim() : ""
        return title.length > 0 ? title : qsTr("第 %1 章").arg(index + 1)
    }

    function updateSeekHover(x) {
        if (x < 0 || backend === null || backend.duration <= 0 || seeking
                || overlayOpen) {
            clearSeekHover()
            return
        }
        var usable = seekSlider.availableWidth
        if (usable <= 0) {
            clearSeekHover()
            return
        }
        var left = seekSlider.mapToItem(page, seekSlider.leftPadding, 0).x
        var fraction = Math.max(0, Math.min(1, (x - left) / usable))
        hoverSeekFraction = fraction
        hoverSeekTime = fraction * backend.duration
        hoverSeekX = left + fraction * usable
        seekTipY = seekSlider.mapToItem(page, 0, 0).y
        hoverSeekActive = true
        var nearest = -1
        var best = 6
        var preview = -1
        for (var i = 0; i < chapters.length; ++i) {
            var time = chapters[i].time
            if (time <= hoverSeekTime && preview < i)
                preview = i
            if (time <= 0.5 || time >= backend.duration)
                continue
            var distance = Math.abs(left + time / backend.duration * usable - x)
            if (distance <= 6 && distance < best) {
                best = distance
                nearest = i
            }
        }
        hoveredChapter = nearest
        previewChapter = preview
    }

    function clearSeekHover() {
        hoveredChapter = -1
        previewChapter = -1
        hoverSeekActive = false
    }

    function flashOsd(text) {
        osdText = text
        osdTimer.restart()
    }

    function seekBy(delta) {
        if (backend === null || !backend.hasVideo || backend.duration <= 0)
            return
        backend.seek(Math.max(0, Math.min(backend.duration, backend.position + delta)))
        page.showChrome()
    }

    function beginSeek() {
        seeking = true
        clearSeekHover()
        hideTimer.stop()
    }

    function endSeek(target) {
        seeking = false
        backend.seek(target)
        page.showChrome()
    }

    function toggleVolumePanel() {
        page.cancelHoverMenu()
        if (backend === null || !backend.hasVideo)
            return
        if (volumeOpen)
            volumeOpen = false
        else
            page.showVolumePanel()
        page.showChrome()
    }

    function showVolumePanel() {
        if (backend === null || !backend.hasVideo)
            return
        speedOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        trackMenu.close()
        sourceMenu.close()
        moreMenu.close()
        volumeOpen = true
        Qt.callLater(page.updateVolumePanelPosition)
        page.showChrome()
    }

    function updateVolumePanelPosition() {
        if (!volumePanel || !volumeButton)
            return
        var origin = volumeButton.mapToItem(page, 0, 0)
        volumePanel.x = Math.round(origin.x + volumeButton.width / 2 - volumePanel.width / 2)
    }

    function toggleSpeedPanel() {
        page.cancelHoverMenu()
        if (backend === null || !backend.hasVideo)
            return
        if (speedOpen)
            speedOpen = false
        else
            page.showSpeedPanel()
        page.showChrome()
    }

    function showSpeedPanel() {
        if (backend === null || !backend.hasVideo)
            return
        volumeOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        trackMenu.close()
        sourceMenu.close()
        moreMenu.close()
        speedPercent = Math.round(backend.speed * 100)
        speedOpen = true
        page.showChrome()
    }

    function previewSpeed(percent) {
        if (backend === null || !backend.hasVideo)
            return
        percent = Math.max(50, Math.min(300, Math.round(percent)))
        speedPercent = percent
        backend.previewSpeed(percent / 100)
    }

    function commitSpeed(percent) {
        if (backend === null || !backend.hasVideo)
            return
        percent = Math.max(50, Math.min(300, Math.round(percent)))
        speedPercent = percent
        backend.setSpeed(percent / 100)
    }

    function openTrackMenu(kind, anchor) {
        page.cancelHoverMenu()
        page.showTrackMenu(kind, anchor)
    }

    function showTrackMenu(kind, anchor) {
        if (backend === null || !backend.hasVideo)
            return
        volumeOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        speedOpen = false
        sourceMenu.close()
        moreMenu.close()
        trackMenu.kind = kind
        trackMenu.openAt(anchor)
        page.showChrome()
    }

    function toggleSubtitleStyle() {
        if (backend === null || !backend.hasVideo)
            return
        if (subStyleOpen) {
            subStyleOpen = false
            page.showChrome()
            return
        }
        volumeOpen = false
        speedOpen = false
        danmakuPanelOpen = false
        trackMenu.close()
        sourceMenu.close()
        moreMenu.close()
        subStyleOpen = true
        page.showChrome()
    }

    function toggleDanmakuPanel() {
        if (!danmaku || backend === null)
            return
        if (danmakuPanelOpen) {
            danmakuPanelOpen = false
            page.showChrome()
            return
        }
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
        trackMenu.close()
        sourceMenu.close()
        moreMenu.close()
        danmakuPanelOpen = true
        page.showChrome()
    }

    function openDanmakuTitleDialog() {
        if (!danmaku)
            return
        page.cancelHoverMenu()
        page.danmakuTitleDialogOpen = true
        danmakuTitleDialog.open()
        page.showChrome()
    }

    function closeDanmakuTitleDialog() {
        if (!page.danmakuTitleDialogOpen)
            return
        danmakuTitleDialog.close()
    }

    function showSourceMenu() {
        if (backend === null)
            return
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        trackMenu.close()
        moreMenu.close()
        sourceMenuAnchor = sourceButton
        sourceMenu.open()
        page.showChrome()
    }

    function showMoreMenu() {
        if (backend === null)
            return
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        trackMenu.close()
        sourceMenu.close()
        moreMenu.open()
        page.showChrome()
    }

    function menuIsOpen(id) {
        switch (id) {
        case "volume":
            return volumeOpen
        case "speed":
            return speedOpen
        case "audio":
        case "sub":
            return trackMenu.opened && trackMenu.kind === id
        case "source":
            return sourceMenu.opened
        case "more":
            return moreMenu.opened
        }
        return false
    }

    function canHoverOpenMenu(id) {
        if (backend === null)
            return false
        // 「更多」在没有视频时也要能打开本地文件和磁力入口。
        if (id === "more")
            return true
        // 有剧集面板时，换源点击后会切到面板内的资源列表，不做悬停弹层。
        if (id === "source")
            return !episodePanelAvailable
        return backend.hasVideo
    }

    function cancelHoverMenu() {
        hoverOpenTimer.stop()
        hoverCloseTimer.stop()
        hoverMenuTarget = ""
        hoverMenuOpened = ""
        hoverMenuInside = ""
    }

    function updateMenuHover(id, hovered, inside) {
        inside = inside === true
        if (!page.active)
            return
        if (hovered) {
            hoverCloseTimer.stop()
            if (inside) {
                hoverMenuInside = id
                hoverOpenTimer.stop()
                return
            }
            if (hoverMenuOpened !== "" && hoverMenuOpened !== id)
                page.closeHoverOpenedMenu()
            hoverMenuTarget = id
            if (page.canHoverOpenMenu(id) && !page.menuIsOpen(id))
                hoverOpenTimer.restart()
            else
                hoverOpenTimer.stop()
            return
        }
        if (inside) {
            if (hoverMenuInside === id)
                hoverMenuInside = ""
            if (hoverMenuOpened === id && hoverMenuTarget !== id && pageHover.hovered)
                hoverCloseTimer.restart()
            return
        }
        if (hoverMenuTarget === id) {
            hoverMenuTarget = ""
            hoverOpenTimer.stop()
        }
        if (hoverMenuOpened === id && hoverMenuInside !== id && pageHover.hovered)
            hoverCloseTimer.restart()
        else if (hoverMenuTarget === "" && hoverMenuOpened !== ""
                 && hoverMenuInside !== hoverMenuOpened && pageHover.hovered)
            hoverCloseTimer.restart()
    }

    function openHoverMenu() {
        var id = hoverMenuTarget
        if (id === "" || !page.active || !page.canHoverOpenMenu(id)
                || page.menuIsOpen(id))
            return
        hoverCloseTimer.stop()
        if (hoverMenuInside !== "" && hoverMenuInside !== id)
            hoverMenuInside = ""
        if (id === "volume")
            page.showVolumePanel()
        else if (id === "speed")
            page.showSpeedPanel()
        else if (id === "audio")
            page.showTrackMenu("audio", audioButton)
        else if (id === "sub")
            page.showTrackMenu("sub", subtitleButton)
        else if (id === "source")
            page.showSourceMenu()
        else if (id === "more")
            page.showMoreMenu()
        hoverMenuOpened = id
    }

    function closeHoverOpenedMenu() {
        var id = hoverMenuOpened
        // 拖动滑杆时指针可能暂时移出面板，先等交互结束再收起。
        if (id === "volume" && volumeSlider.pressed) {
            hoverCloseTimer.restart()
            return
        }
        if (id === "speed" && speedPanel.adjusting) {
            hoverCloseTimer.restart()
            return
        }
        hoverMenuInside = ""
        hoverMenuOpened = ""
        if (id === "volume" && volumeOpen)
            volumeOpen = false
        else if (id === "speed" && speedOpen)
            speedOpen = false
        else if ((id === "audio" || id === "sub") && trackMenu.opened)
            trackMenu.close()
        else if (id === "source" && sourceMenu.opened)
            sourceMenu.close()
        else if (id === "more" && moreMenu.opened)
            moreMenu.close()
    }

    // 指针离开主窗口通常是移向了弹出菜单；此时不要再用计时器收起，
    // 等它真正回到播放器界面时再处理，兼容 Wayland 弹层悬停事件延迟。
    function holdHoverMenu() {
        if (hoverMenuOpened !== "")
            hoverCloseTimer.stop()
    }

    function closeHoverMenuOnMainEnter() {
        if (hoverMenuOpened === "audio" || hoverMenuOpened === "sub"
                || hoverMenuOpened === "source" || hoverMenuOpened === "more")
            page.closeHoverOpenedMenu()
    }

    function noteMenuClosed() {
        if (hoverMenuOpened !== "" && !page.menuIsOpen(hoverMenuOpened)) {
            hoverMenuOpened = ""
            hoverMenuInside = ""
            hoverCloseTimer.stop()
        }
    }

    function handleEscape() {
        if (danmakuTitleDialogOpen) {
            page.closeDanmakuTitleDialog()
            return
        }
        if (trackMenu.opened || sourceMenu.opened || moreMenu.opened)
            return
        if (danmakuPanelOpen) {
            danmakuPanelOpen = false
            page.showChrome()
            return
        }
        if (subStyleOpen) {
            subStyleOpen = false
            page.showChrome()
            return
        }
        if (volumeOpen) {
            volumeOpen = false
            page.showChrome()
            return
        }
        if (speedOpen) {
            speedOpen = false
            page.showChrome()
            return
        }
        if (isFullscreen)
            page.toggleFullscreen()
    }

    /// 点击浮层外部：先收起音量 / 倍速 / 字幕样式 / 弹幕，不顺手暂停或切全屏。
    function closeFloatingPanels() {
        page.cancelHoverMenu()
        if (danmakuTitleDialogOpen) {
            page.closeDanmakuTitleDialog()
            return true
        }
        if (!volumeOpen && !speedOpen && !subStyleOpen && !danmakuPanelOpen)
            return false
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
        danmakuPanelOpen = false
        page.showChrome()
        return true
    }

    component PlayerActionButton: Button {
        id: control

        property bool primary: false

        implicitHeight: 32
        leftPadding: 14
        rightPadding: 14

        contentItem: IconLabel {
            spacing: 6
            display: control.display
            icon.name: control.icon.name
            icon.width: control.icon.width
            icon.height: control.icon.height
            icon.color: control.primary
                ? page.theme.accentForeground
                : page.theme.chromeText
            text: control.text
            font: control.font
            color: control.primary
                ? page.theme.accentForeground
                : page.theme.chromeText
            mirrored: control.mirrored
        }

        background: Rectangle {
            radius: page.theme.radiusControl
            color: control.primary
                ? (control.down
                    ? Qt.darker(page.theme.accent, 1.15)
                    : (control.hovered
                        ? Qt.lighter(page.theme.accent, 1.08)
                        : page.theme.accent))
                : (control.down
                    ? page.theme.chromePressed
                    : (control.hovered ? page.theme.chromeHover : page.theme.chrome))
            border.width: control.primary ? 0 : 1
            border.color: page.theme.chromeHairline

            Behavior on color {
                ColorAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component ChromeSpinner: Item {
        id: spinner

        property bool running: true

        implicitWidth: 30
        implicitHeight: 30
        width: implicitWidth
        height: implicitHeight

        RotationAnimator on rotation {
            from: 0
            to: 360
            duration: 900
            loops: Animation.Infinite
            running: spinner.running && spinner.visible
        }

        Repeater {
            model: 8

            delegate: Rectangle {
                required property int index

                width: 3
                height: 7
                radius: width / 2
                color: page.theme.chromeText
                opacity: 0.18 + 0.82 * (index / 8)
                x: spinner.width / 2 - width / 2
                   + Math.cos(index * Math.PI / 4 - Math.PI / 2) * 10
                y: spinner.height / 2 - height / 2
                   + Math.sin(index * Math.PI / 4 - Math.PI / 2) * 10

                transform: Rotation {
                    angle: index * 45
                    origin.x: width / 2
                    origin.y: height / 2
                }
            }
        }
    }

    component LoadingStageTile: Rectangle {
        id: tile

        property string title: ""
        property string statusText: ""
        property string detail: ""
        property bool active: false
        property bool done: false

        implicitHeight: 84
        radius: page.theme.radiusControl
        color: Qt.rgba(page.theme.mediaText.r, page.theme.mediaText.g,
                       page.theme.mediaText.b, active ? 0.10 : 0.05)
        border.width: 1
        border.color: active
            ? Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                       page.theme.accent.b, 0.78)
            : page.theme.mediaBorder

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 10
            spacing: 5

            RowLayout {
                Layout.fillWidth: true
                spacing: 6

                Rectangle {
                    Layout.preferredWidth: 16
                    Layout.preferredHeight: 16
                    radius: 8
                    color: tile.done ? page.theme.accent : "transparent"
                    border.width: 1.3
                    border.color: tile.done
                        ? page.theme.accent
                        : (tile.active ? page.theme.mediaText
                                       : page.theme.chromeTextMuted)

                    NavIcon {
                        anchors.centerIn: parent
                        width: 10
                        height: 10
                        visible: tile.done
                        name: "check"
                        color: page.theme.accentForeground
                    }

                    Rectangle {
                        anchors.centerIn: parent
                        visible: tile.active
                        width: 6
                        height: 6
                        radius: 3
                        color: page.theme.mediaText

                        SequentialAnimation on opacity {
                            loops: Animation.Infinite
                            running: tile.active
                            NumberAnimation {
                                to: 0.3
                                duration: 600
                                easing.type: Easing.InOutQuad
                            }
                            NumberAnimation {
                                to: 1
                                duration: 600
                                easing.type: Easing.InOutQuad
                            }
                        }
                    }
                }

                Label {
                    Layout.fillWidth: true
                    text: tile.title
                    color: tile.active || tile.done
                        ? page.theme.mediaText : page.theme.mediaTextMuted
                    font.pixelSize: page.theme.fontMeta
                    font.weight: tile.active || tile.done
                        ? Font.Medium : Font.Normal
                    elide: Text.ElideRight
                }

                Label {
                    text: tile.statusText
                    color: tile.active
                        ? page.theme.mediaText : page.theme.mediaTextMuted
                    font.pixelSize: page.theme.fontCaption
                }
            }

            Label {
                Layout.fillWidth: true
                Layout.fillHeight: true
                text: tile.detail
                color: page.theme.mediaTextMuted
                font.pixelSize: page.theme.fontCaption
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
                verticalAlignment: Text.AlignTop
            }
        }
    }

    component PlayerMenu: Menu {
        id: menu

        signal hoverChanged(bool hovered)

        topPadding: page.theme.gapXs
        bottomPadding: page.theme.gapXs
        leftPadding: page.theme.gapXs
        rightPadding: page.theme.gapXs

        background: Rectangle {
            implicitWidth: 184
            implicitHeight: 36
            color: page.theme.mediaSurface
            radius: page.theme.mediaRadius
            border.width: 1
            border.color: page.theme.mediaBorder

            HoverHandler {
                onHoveredChanged: menu.hoverChanged(hovered)
            }
        }
    }

    component PlayerMenuItem: MenuItem {
        id: control

        property bool elideText: false
        property bool sectionHeader: false
        property bool nested: false
        readonly property bool hasIconSource: String(control.icon.source || "").length > 0

        leftPadding: page.theme.gapSm + (nested ? 14 : 0)
        rightPadding: page.theme.gapSm
        topPadding: sectionHeader ? page.theme.gapXs : page.theme.gapSm
        bottomPadding: sectionHeader ? page.theme.gapXs : page.theme.gapSm
        spacing: page.theme.gapSm

        FontMetrics {
            id: itemMetrics
            font: control.font
        }

        contentItem: IconLabel {
            spacing: control.spacing
            display: control.display
            icon.name: control.icon.name
            icon.source: control.icon.source
            icon.width: control.hasIconSource || String(control.icon.name || "").length > 0
                ? (control.icon.width > 0 ? control.icon.width : 20) : 0
            icon.height: control.hasIconSource || String(control.icon.name || "").length > 0
                ? (control.icon.height > 0 ? control.icon.height : 20) : 0
            icon.color: control.hasIconSource
                ? "transparent"
                : (control.enabled ? page.theme.mediaText : page.theme.mediaTextMuted)
            text: control.elideText
                ? itemMetrics.elidedText(control.text, Text.ElideRight,
                    Math.max(0, control.availableWidth
                        - ((control.icon.name || "").length > 0
                            ? control.icon.width + control.spacing : 0)))
                : control.text
            font.family: control.font.family
            font.pixelSize: control.sectionHeader
                ? page.theme.fontCaption : control.font.pixelSize
            font.weight: control.sectionHeader
                ? Font.DemiBold : control.font.weight
            color: control.sectionHeader
                ? page.theme.mediaTextMuted
                : (control.enabled ? page.theme.mediaText : page.theme.mediaTextMuted)
            mirrored: control.mirrored
            alignment: Qt.AlignLeft | Qt.AlignVCenter
            leftPadding: control.checkable ? control.indicator.width + control.spacing : 0
        }

        indicator: Text {
            x: control.mirrored ? control.width - width - control.rightPadding : control.leftPadding
            y: control.topPadding + (control.availableHeight - height) / 2
            visible: control.checkable && control.checked
            text: "✓"
            color: page.theme.mediaText
            font.pixelSize: 15
        }

        background: Rectangle {
            implicitWidth: 184
            implicitHeight: control.sectionHeader ? 24 : 30
            radius: page.theme.radiusControl
            color: control.sectionHeader
                ? "transparent"
                : (control.down
                ? page.theme.mediaPressed
                : (control.highlighted ? page.theme.mediaHover : "transparent"))

            Behavior on color {
                ColorAnimation { duration: page.theme.motionFast }
            }
        }
    }

    component PlayerMenuSeparator: MenuSeparator {
        topPadding: page.theme.gapXs
        bottomPadding: page.theme.gapXs

        contentItem: Rectangle {
            implicitWidth: 184
            implicitHeight: 1
            color: page.theme.mediaBorder
        }
    }

    FileDialog {
        id: videoDialog
        title: "选择视频"
        nameFilters: [
            "视频文件 (*.mkv *.mp4 *.webm *.avi *.mov *.ts *.m2ts)",
            "所有文件 (*)"
        ]
        onAccepted: {
            page.currentVideo = String(selectedFile)
            page.clearPlayContext()
            page.backend.openFile(page.currentVideo, "")
        }
    }

    FileDialog {
        id: subtitleDialog
        title: "选择外挂字幕"
        nameFilters: ["字幕文件 (*.ass *.srt *.ssa *.vtt)", "所有文件 (*)"]
        onAccepted: {
            if (page.currentVideo.length > 0)
                page.backend.openFile(page.currentVideo, String(selectedFile))
        }
    }

    BtDialog {
        id: btDialog
        backend: page.backend
        theme: page.theme
        onPlayRequested: page.clearPlayContext()
    }

    BtEpisodeDialog {
        id: btEpisodeDialog
        backend: page.backend
        theme: page.theme
    }

    Shortcut {
        sequence: "Space"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.backend.ended ? page.backend.replay() : page.backend.togglePause()
    }
    Shortcut {
        sequence: "Left"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.seekBy(-10)
    }
    Shortcut {
        sequence: "Right"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.seekBy(10)
    }
    Shortcut {
        sequence: "Up"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.setVolume(page.backend.volume + 5)
    }
    Shortcut {
        sequence: "Down"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.setVolume(page.backend.volume - 5)
    }
    Shortcut {
        sequence: "M"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.toggleMute()
    }
    Shortcut {
        sequence: "F"
        enabled: page.active && !page.overlayOpen
        context: Qt.WindowShortcut
        onActivated: page.toggleFullscreen()
    }
    Shortcut {
        sequence: "Escape"
        enabled: page.active && !page.danmakuTitleDialogOpen
        context: Qt.WindowShortcut
        onActivated: page.handleEscape()
    }

    Item {
        id: videoArea
        anchors.fill: parent
        anchors.rightMargin: page.episodePanelInset

        MpvVideo {
            id: video
            anchors.fill: parent
            active: page.backend.hasVideo
        }

        Rectangle {
            anchors.fill: parent
            color: page.theme.videoBackdrop
            visible: !video.hasFrame
        }

        // 与 KWin 标题栏使用同一实色起步，再向视频画面渐隐，形成
        // 类似 Android 沉浸式状态栏的顶部衔接。
        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            height: 96
            visible: !page.isFullscreen
            gradient: Gradient {
                GradientStop { position: 0.0; color: page.theme.videoBackdrop }
                GradientStop { position: 0.38; color: page.theme.videoBackdrop }
                GradientStop { position: 1.0; color: page.theme.topScrimFade }
            }
        }

        DanmakuOverlay {
            id: danmakuOverlay

            anchors.fill: parent
            active: page.active && page.backend !== null && page.backend.hasVideo
                    && !!page.danmaku && page.danmaku.enabled
            comments: page.danmakuComments
            position: page.backend ? page.backend.position : 0
            playing: page.backend
                ? (page.backend.playing && !page.backend.paused
                   && !page.backend.buffering && !page.backend.ended)
                : false
            playbackRate: page.backend ? page.backend.speed : 1.0
            offsetMs: page.danmaku ? page.danmaku.offsetMs : 0
            fontSize: page.danmaku ? page.danmaku.fontSize : 34
            opacityPercent: page.danmaku ? page.danmaku.opacity : 90
            areaPercent: page.danmaku ? page.danmaku.areaPercent : 40
            scrollSeconds: page.danmaku ? page.danmaku.scrollSeconds : 8
            blockedWords: page.danmaku ? page.danmaku.blockedWords : ""
            topInset: page.isFullscreen ? 8 : 64
            bottomInset: page.isFullscreen ? 56 : 88
        }

        MouseArea {
            id: hoverArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: page.chromeVisible ? Qt.ArrowCursor : Qt.BlankCursor
            onClicked: {
                if (!page.closeFloatingPanels())
                    clickTimer.restart()
            }
            onDoubleClicked: {
                if (page.closeFloatingPanels())
                    return
                clickTimer.stop()
                page.toggleFullscreen()
            }
            onPositionChanged: page.showChrome()
            onEntered: page.showChrome()
            onExited: hideTimer.restart()
        }

        Timer {
            id: clickTimer
            interval: 220
            onTriggered: {
                if (!page.backend.hasVideo)
                    return
                page.backend.ended ? page.backend.replay() : page.backend.togglePause()
            }
        }

        WheelHandler {
            onWheel: function (event) {
                if (event.angleDelta.y === 0 || page.overlayOpen)
                    return
                page.setVolume(page.backend.volume + (event.angleDelta.y > 0 ? 5 : -5))
                event.accepted = true
            }
        }

        Column {
            anchors.centerIn: parent
            spacing: 8
            visible: !page.backend.hasVideo && !page.backend.btActive
                     && !page.backend.resolving
                     && !page.backend.preparing
                     && !page.episodeSearchBusy && !page.episodeSearchFailed
                     && page.pendingNext === null

            Column {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 3

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "还没有打开视频"
                    color: page.theme.videoText
                    font.pixelSize: 16
                    font.weight: Font.DemiBold
                }
            }

            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 8

                PlayerActionButton {
                    id: openVideoButton
                    text: "打开视频"
                    primary: true
                    icon.name: "folder-open-symbolic"
                    icon.width: 16
                    icon.height: 16
                    onClicked: videoDialog.open()
                }

                PlayerActionButton {
                    text: "磁力链接"
                    icon.name: "insert-link"
                    icon.width: 16
                    icon.height: 16
                    onClicked: btDialog.open()
                }
            }
        }

        Item {
            id: loadingState
            anchors.centerIn: parent
            width: Math.min(parent.width - 48, 620)
            height: loadingCard.height
            visible: page.loadingVisible

            property real skeletonPulse: 0.45
            NumberAnimation on skeletonPulse {
                from: 0.28
                to: 0.62
                duration: 1100
                loops: Animation.Infinite
                running: loadingState.visible
            }

            Rectangle {
                id: loadingCard
                width: parent.width
                height: loadingColumn.implicitHeight + 40
                radius: page.theme.mediaRadius
                color: page.theme.chrome
                border.width: 1
                border.color: page.theme.mediaBorder

                ListModel {
                    id: candidateModel
                }

                ColumnLayout {
                    id: loadingColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 20
                    spacing: 16

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 12

                        ChromeSpinner {
                            Layout.alignment: Qt.AlignVCenter
                            running: loadingState.visible
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 3

                            Label {
                                Layout.fillWidth: true
                                text: page.loadingTitle
                                color: page.theme.mediaText
                                font.pixelSize: page.theme.fontSection
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Label {
                                Layout.fillWidth: true
                                text: page.loadingSubtitle
                                visible: text.length > 0
                                color: page.theme.mediaTextMuted
                                font.pixelSize: page.theme.fontCaption
                                wrapMode: Text.Wrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        LoadingStageTile {
                            Layout.fillWidth: true
                            title: "搜索资源"
                            statusText: page.loadingSourceActive
                                ? "搜索中"
                                : (page.loadingStreamActive ? "已完成" : "等待")
                            detail: page.loadingSourceDetail
                            active: page.loadingSourceActive
                            done: page.loadingStreamActive
                        }

                        LoadingStageTile {
                            Layout.fillWidth: true
                            title: "解析资源"
                            statusText: page.loadingResolveActive
                                ? "解析中"
                                : (page.loadingPrepareActive ? "已完成" : "等待")
                            detail: page.loadingResolveDetail
                            active: page.loadingResolveActive
                            done: page.loadingPrepareActive
                        }

                        LoadingStageTile {
                            Layout.fillWidth: true
                            title: "准备播放"
                            statusText: page.loadingPrepareActive ? "准备中" : "等待"
                            detail: page.loadingPrepareDetail
                            active: page.loadingPrepareActive
                            done: false
                        }
                    }

                    ProgressBar {
                        id: btProgressBar
                        Layout.fillWidth: true
                        Layout.preferredHeight: 4
                        Layout.topMargin: -8
                        from: 0
                        to: 1
                        value: page.backend !== null ? page.backend.btProgress : 0
                        visible: page.backend !== null && page.backend.btActive

                        background: Rectangle {
                            implicitHeight: 4
                            radius: height / 2
                            color: page.theme.chromeTrack
                        }

                        contentItem: Item {
                            Rectangle {
                                width: parent.width * btProgressBar.visualPosition
                                height: parent.height
                                radius: height / 2
                                color: page.theme.accent
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        RowLayout {
                            Layout.fillWidth: true

                            Label {
                                text: "资源候选"
                                color: page.theme.mediaTextMuted
                                font.pixelSize: page.theme.fontCaption
                            }

                            Item { Layout.fillWidth: true }

                            Label {
                                text: page.loadingCandidateStatus
                                color: page.theme.mediaTextMuted
                                font.pixelSize: page.theme.fontCaption
                            }
                        }

                        Item {
                            id: candidateListBox
                            Layout.fillWidth: true
                            visible: candidateModel.count > 0
                                || page.loadingCandidates.length > 0
                            implicitHeight: visible
                                ? (page.episodeSearchBusy
                                    ? page.loadingCandidateViewportHeight
                                    : page.loadingCandidateRowHeight)
                                : 0

                            Behavior on implicitHeight {
                                NumberAnimation {
                                    duration: page.theme.motionFast
                                    easing.type: Easing.OutCubic
                                }
                            }

                            ListView {
                                id: candidateListView
                                anchors.fill: parent
                                clip: true
                                interactive: contentHeight > height
                                boundsBehavior: Flickable.StopAtBounds
                                spacing: page.loadingCandidateSpacing
                                model: candidateModel

                                ScrollBar.vertical: KScrollBar { theme: page.theme }

                                add: Transition {
                                    NumberAnimation {
                                        property: "opacity"
                                        from: 0
                                        to: 1
                                        duration: page.theme.motionFast
                                        easing.type: Easing.OutCubic
                                    }
                                    NumberAnimation {
                                        property: "x"
                                        from: 6
                                        to: 0
                                        duration: page.theme.motionFast
                                        easing.type: Easing.OutCubic
                                    }
                                }

                                displaced: Transition {
                                    NumberAnimation {
                                        property: "y"
                                        duration: page.theme.motionFast
                                        easing.type: Easing.OutCubic
                                    }
                                }

                                remove: Transition {
                                    NumberAnimation {
                                        property: "opacity"
                                        to: 0
                                        duration: page.theme.motionFast
                                        easing.type: Easing.OutCubic
                                    }
                                }

                                delegate: Rectangle {
                                    id: candidateRow

                                    required property int candidateIndex
                                    required property string label
                                    required property string title
                                    required property bool active
                                    required property bool failed

                                    readonly property bool selectable: !page.episodeSearchBusy
                                        && page.backend !== null
                                        && page.sources.length > 1

                                    width: ListView.view.width
                                    height: page.loadingCandidateRowHeight
                                    radius: page.theme.radiusControl
                                    opacity: candidateRow.failed ? 0.45 : 1
                                    color: candidateRow.failed
                                        ? "transparent"
                                        : (candidateRow.active
                                            ? page.theme.mediaSelected
                                            : (candidateHover.hovered
                                                    && candidateRow.selectable
                                                ? page.theme.mediaHover : "transparent"))
                                    border.width: 1
                                    border.color: candidateRow.active && !candidateRow.failed
                                        ? Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                                                  page.theme.accent.b, 0.78)
                                        : page.theme.mediaBorder

                                    HoverHandler {
                                        id: candidateHover
                                        cursorShape: candidateRow.selectable
                                            && !candidateRow.active && !candidateRow.failed
                                            ? Qt.PointingHandCursor : Qt.ArrowCursor
                                    }

                                    TapHandler {
                                        enabled: candidateRow.selectable
                                            && !candidateRow.active && !candidateRow.failed
                                        onTapped: page.chooseSource(
                                            candidateRow.candidateIndex)
                                    }

                                    RowLayout {
                                        anchors.fill: parent
                                        anchors.leftMargin: 10
                                        anchors.rightMargin: 10
                                        spacing: 8

                                        Rectangle {
                                            Layout.preferredWidth: 16
                                            Layout.preferredHeight: 16
                                            Layout.alignment: Qt.AlignVCenter
                                            radius: 8
                                            color: candidateRow.active
                                                    && !candidateRow.failed
                                                ? page.theme.accent : "transparent"
                                            border.width: 1.2
                                            border.color: candidateRow.active
                                                    && !candidateRow.failed
                                                ? page.theme.accent
                                                : page.theme.mediaTextMuted

                                            NavIcon {
                                                anchors.centerIn: parent
                                                width: 10
                                                height: 10
                                                visible: candidateRow.active
                                                    && !candidateRow.failed
                                                name: "check"
                                                color: page.theme.accentForeground
                                            }
                                        }

                                        ColumnLayout {
                                            Layout.fillWidth: true
                                            Layout.alignment: Qt.AlignVCenter
                                            spacing: 2

                                            Label {
                                                Layout.fillWidth: true
                                                text: candidateRow.label
                                                color: candidateRow.active
                                                        && !candidateRow.failed
                                                    ? page.theme.mediaText
                                                    : page.theme.mediaTextMuted
                                                font.pixelSize: page.theme.fontMeta
                                                font.weight: candidateRow.active
                                                        && !candidateRow.failed
                                                    ? Font.Medium : Font.Normal
                                                elide: Text.ElideRight
                                            }

                                            Label {
                                                Layout.fillWidth: true
                                                visible: text.length > 0
                                                text: candidateRow.title
                                                color: page.theme.mediaTextMuted
                                                font.pixelSize: page.theme.fontCaption
                                                elide: Text.ElideRight
                                            }
                                        }

                                        Label {
                                            Layout.alignment: Qt.AlignVCenter
                                            visible: candidateRow.failed
                                                || candidateRow.active
                                            text: candidateRow.failed ? "不可用" : "当前"
                                            color: page.theme.mediaTextMuted
                                            font.pixelSize: page.theme.fontCaption
                                        }
                                    }
                                }
                            }
                        }

                        Repeater {
                            model: page.episodeSearchBusy
                                && page.loadingCandidates.length === 0 ? 3 : 0

                            delegate: RowLayout {
                                required property int index

                                Layout.fillWidth: true
                                Layout.preferredHeight: page.loadingCandidateRowHeight
                                spacing: 10

                                Rectangle {
                                    Layout.preferredWidth: 44
                                    Layout.preferredHeight: 30
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: 4
                                    color: page.theme.mediaText
                                    opacity: loadingState.skeletonPulse * 0.85
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    spacing: 6

                                    Rectangle {
                                        Layout.fillWidth: true
                                        Layout.rightMargin: index === 0 ? 0
                                            : (index === 1 ? 56 : 24)
                                        Layout.preferredHeight: 8
                                        radius: 4
                                        color: page.theme.mediaText
                                        opacity: loadingState.skeletonPulse * 0.8
                                    }

                                    Rectangle {
                                        Layout.preferredWidth: index === 1 ? 110 : 150
                                        Layout.preferredHeight: 6
                                        radius: 3
                                        color: page.theme.mediaText
                                        opacity: loadingState.skeletonPulse * 0.48
                                    }
                                }

                                Rectangle {
                                    Layout.preferredWidth: 44
                                    Layout.preferredHeight: 20
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: 10
                                    color: page.theme.mediaText
                                    opacity: loadingState.skeletonPulse * 0.7
                                }
                            }
                        }

                    }
                }
            }
        }

        Rectangle {
            anchors.centerIn: parent
            width: Math.min(parent.width - 48, 460)
            height: failedColumn.implicitHeight + 48
            radius: page.theme.mediaRadius
            color: page.theme.chrome
            border.width: 1
            border.color: page.theme.mediaBorder
            visible: page.episodeSearchFailed
                     && !page.backend.hasVideo
                     && !page.backend.resolving && !page.backend.btActive
                     && !page.backend.preparing

            Column {
                id: failedColumn
                anchors.centerIn: parent
                width: parent.width - 48
                spacing: 12

                Label {
                    width: parent.width
                    text: "没能自动播放这一集"
                    color: page.theme.videoText
                    font.pixelSize: 16
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                }

                Label {
                    width: parent.width
                    text: page.episodeSearchMessage
                    color: page.theme.videoTextMuted
                    font.pixelSize: 12
                    wrapMode: Text.Wrap
                    horizontalAlignment: Text.AlignHCenter
                }

                Row {
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: 8

                    PlayerActionButton {
                        text: "重试"
                        primary: true
                        icon.name: "view-refresh"
                        icon.width: 16
                        icon.height: 16
                        onClicked: page.retrySearchRequested()
                    }

                    PlayerActionButton {
                        text: "选择资源…"
                        icon.name: "view-list-details"
                        icon.width: 16
                        icon.height: 16
                        onClicked: page.chooseSourceRequested()
                    }

                    PlayerActionButton {
                        text: "返回详情"
                        icon.name: "go-previous"
                        icon.width: 16
                        icon.height: 16
                        onClicked: page.back()
                    }
                }
            }
        }

        ChromeSpinner {
            anchors.centerIn: parent
            running: page.backend.buffering && page.backend.hasVideo
            visible: running
        }
    }

    PlayerEpisodePanel {
        id: episodePanel
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        width: page.episodePanelWidth
        x: page.width - page.episodePanelInset
        visible: page.episodePanelInset > 0
        enabled: page.episodePanelShown
        z: 1
        theme: episodeTheme
        backend: page.backend
        episodePage: page.episodePage
        playContext: page.playContext
        usePlayContext: page.playContextCurrent
        bangumi: page.bangumi
        sources: page.sources
        searchBusy: page.episodeSearchBusy
        searchFailed: page.episodeSearchFailed
        searchMessage: page.episodeSearchMessage

        onEpisodeRequested: function (item) {
            page.episodePlayRequested(item)
            page.showChrome()
        }
        onSourceRequested: function (index) {
            episodePanel.sourceMode = false
            page.chooseSource(index)
            page.showChrome()
        }
        // 面板只有当前资源的 0-1 条候选时，点按钮补拉候选。
        onSourcesRequested: {
            page.showChrome()
            page.sourceSearchRequested()
        }
    }

    Timer {
        id: hideTimer
        interval: 2500
        onTriggered: {
            if (page.chromePinned) {
                restart()
                return
            }
            page.chromeVisible = false
        }
    }

    Timer {
        id: hoverOpenTimer
        interval: 360
        onTriggered: page.openHoverMenu()
    }

    Timer {
        id: hoverCloseTimer
        interval: 450
        onTriggered: page.closeHoverOpenedMenu()
    }

    Timer {
        id: osdTimer
        interval: 900
        onTriggered: page.osdText = ""
    }

    Timer {
        id: nextTimer
        interval: 1000
        repeat: true
        onTriggered: {
            if (page.pendingNextSeconds > 1) {
                page.pendingNextSeconds -= 1
            } else {
                page.playNextNow()
            }
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            page.syncFromBackend()
            if (page.backend.hasVideo)
                page.manualSourceSelected = false
            if (!page.backend.ended)
                page.cancelNext()
        }
    }

    Connections {
        target: page.episodePage
        function onSubjectChanged() {
            page.syncDanmakuContext()
        }
    }

    Component.onCompleted: {
        refreshSources()
        refreshChapters()
        chaptersFresh = backend !== null && backend.hasVideo && backend.playing
        refreshCacheRanges()
        speedPercent = Math.round(backend.speed * 100)
        syncEpisodeContext()
        syncDanmakuContext()
        syncLoadingCandidates()
    }

    onActiveChanged: {
        if (active) {
            page.showChrome()
            page.refreshSources()
            page.refreshCacheRanges()
            page.refreshChapters()
            page.chaptersFresh = page.backend !== null && page.backend.hasVideo
                && page.backend.playing
            page.speedPercent = Math.round(page.backend.speed * 100)
            page.syncEpisodeContext()
            page.syncDanmakuContext()
        } else {
            page.cancelNext()
            page.cancelHoverMenu()
            page.clearSeekHover()
            page.chromeVisible = true
            page.volumeOpen = false
            page.speedOpen = false
            page.subStyleOpen = false
            page.danmakuPanelOpen = false
            page.closeDanmakuTitleDialog()
            page.syncedEpisodeContextId = 0
            hideTimer.stop()
            trackMenu.close()
        }
    }

    onVolumeOpenChanged: if (!volumeOpen) page.noteMenuClosed()
    onSpeedOpenChanged: if (!speedOpen) page.noteMenuClosed()
    onDanmakuPanelOpenChanged: {
        if (!page.danmakuPanelOpen && page.danmakuTitleDialogOpen)
            page.closeDanmakuTitleDialog()
    }
    onOverlayOpenChanged: if (page.overlayOpen) page.clearSeekHover()

    onEpisodePageChanged: {
        page.syncedEpisodeContextId = 0
        if (page.active)
            page.syncEpisodeContext()
    }

    onLoadingCandidatesChanged: page.syncLoadingCandidates()

    onEpisodeSearchBusyChanged: {
        if (!page.episodeSearchBusy)
            return
        page.manualSourceSelected = false
        if (page.backend === null)
            return
        // 切集后先清掉上一集的候选，避免面板在搜源期间还显示旧资源。
        page.sources = []
        page.lastSourcesJson = ""
    }

    onEpisodeSearchFailedChanged: {
        // 搜源失败时旧资源通常还在播，恢复它的候选方便继续换源。
        if (page.episodeSearchFailed)
            page.refreshSources()
    }

    onChromePinnedChanged: {
        if (!page.active)
            return
        if (page.chromePinned) {
            page.chromeVisible = true
            hideTimer.stop()
        } else {
            hideTimer.restart()
        }
    }

    Rectangle {
        id: topBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.rightMargin: page.episodePanelInset
        anchors.top: parent.top
        height: 64
        enabled: page.chromeVisible
        opacity: page.chromeVisible ? 1 : 0
        color: "transparent"
        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            height: 104

            gradient: Gradient {
                GradientStop { position: 0; color: page.theme.topScrim }
                GradientStop { position: 1; color: page.theme.topScrimFade }
            }
        }

        HoverHandler {
            id: topHover
            onHoveredChanged: if (hovered) page.showChrome()
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            hoverEnabled: true
            onEntered: page.showChrome()
            onPositionChanged: page.showChrome()
            onClicked: {
                if (!page.closeFloatingPanels())
                    page.showChrome()
            }
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: page.theme.gapLg
            anchors.rightMargin: page.theme.gapMd
            anchors.topMargin: page.theme.gapSm
            spacing: page.theme.gapSm

            PlayerIconButton {
                theme: page.theme
                iconName: "chevron-left"
                iconSize: 20
                iconOpacity: 1
                Accessible.name: qsTr("返回")
                onClicked: page.back()
            }

            Column {
                Layout.fillWidth: true
                spacing: 1

                Label {
                    width: parent.width
                    text: page.displayTitle
                    visible: text.length > 0
                    color: page.theme.mediaText
                    font.pixelSize: page.theme.fontSection
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }

                Label {
                    width: parent.width
                    text: page.statusLine
                    visible: text.length > 0
                    color: page.backend.error.length > 0
                        ? page.theme.chromeDanger
                        : page.theme.mediaTextMuted
                    font.pixelSize: page.theme.fontCaption
                    elide: Text.ElideRight
                }
            }

            PlayerIconButton {
                id: episodeButton
                visible: page.episodePanelAvailable
                selected: page.episodePanelOpen
                theme: page.theme
                iconName: "layout-sidebar"
                Accessible.name: qsTr("剧集与资源")
                onClicked: {
                    page.closeFloatingPanels()
                    page.episodePanelOpen = !page.episodePanelOpen
                }
            }

            PlayerIconButton {
                id: sourceButton
                visible: page.sources.length > 1
                theme: page.theme
                iconName: "refresh"
                Accessible.name: qsTr("切换资源")
                onHoveredChanged: page.updateMenuHover("source", hovered)
                onClicked: {
                    page.closeFloatingPanels()
                    if (page.episodePanelAvailable) {
                        page.episodePanelOpen = true
                        episodePanel.sourceMode = true
                        if (page.sources.length <= 1)
                            page.sourceSearchRequested()
                    } else {
                        page.showSourceMenu()
                    }
                }
            }

            PlayerIconButton {
                id: moreButton
                theme: page.theme
                iconName: "dots"
                iconOpacity: 1
                Accessible.name: qsTr("更多")
                onHoveredChanged: page.updateMenuHover("more", hovered)
                onClicked: {
                    page.closeFloatingPanels()
                    if (moreMenu.opened)
                        moreMenu.close()
                    else
                        page.showMoreMenu()
                }
            }
        }
    }

    Rectangle {
        id: bottomBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.rightMargin: page.episodePanelInset
        anchors.bottom: parent.bottom
        height: 84
        enabled: page.chromeVisible
        opacity: page.chromeVisible ? 1 : 0
        color: "transparent"
        Behavior on opacity {
            NumberAnimation { duration: page.theme.motionNormal; easing.type: Easing.OutCubic }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 140

            gradient: Gradient {
                GradientStop { position: 0; color: page.theme.topScrimFade }
                GradientStop { position: 0.38; color: page.theme.bottomScrimSoft }
                GradientStop { position: 1; color: page.theme.bottomScrim }
            }
        }

        HoverHandler {
            id: bottomHover
            onHoveredChanged: if (hovered) page.showChrome()
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            hoverEnabled: true
            onEntered: page.showChrome()
            onPositionChanged: page.showChrome()
            onClicked: {
                if (!page.closeFloatingPanels())
                    page.showChrome()
            }
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: page.theme.gapLg
            anchors.rightMargin: page.theme.gapLg
            anchors.topMargin: page.theme.gapMd
            anchors.bottomMargin: page.theme.gapMd
            spacing: page.theme.gapSm

            RowLayout {
                Layout.alignment: Qt.AlignVCenter
                spacing: 2

                PlayerIconButton {
                    id: skipBackButton
                    Layout.alignment: Qt.AlignVCenter
                    theme: page.theme
                    iconName: "skip-back"
                    iconSize: 17
                    iconOpacity: 0.82
                    enabled: page.backend.hasVideo
                    Accessible.name: qsTr("快退 10 秒")
                    onClicked: {
                        page.closeFloatingPanels()
                        page.seekBy(-10)
                    }
                }

                PlayerIconButton {
                    id: playButton
                    Layout.alignment: Qt.AlignVCenter
                    theme: page.theme
                    iconName: page.backend.paused ? "play" : "pause"
                    iconFilled: true
                    iconSize: 19
                    iconOpacity: 1
                    prominent: true
                    enabled: page.backend.hasVideo
                    Accessible.name: page.backend.paused ? qsTr("继续播放") : qsTr("暂停")
                    onClicked: {
                        page.closeFloatingPanels()
                        page.backend.ended
                            ? page.backend.replay() : page.backend.togglePause()
                    }
                }

                PlayerIconButton {
                    id: skipForwardButton
                    Layout.alignment: Qt.AlignVCenter
                    theme: page.theme
                    iconName: "skip-forward"
                    iconSize: 17
                    iconOpacity: 0.82
                    enabled: page.backend.hasVideo
                    Accessible.name: qsTr("快进 10 秒")
                    onClicked: {
                        page.closeFloatingPanels()
                        page.seekBy(10)
                    }
                }
            }

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: page.clockText(seekSlider.pressed ? seekSlider.value
                                                        : page.backend.position)
                color: page.theme.mediaText
                font.pixelSize: page.theme.fontMeta
                font.features: ({ "tnum": 1 })
            }

            Slider {
                id: seekSlider
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumWidth: 120
                implicitHeight: 32
                focusPolicy: Qt.NoFocus
                from: 0
                to: Math.max(1, page.backend.duration)
                value: 0
                enabled: page.backend.duration > 0
                onPressedChanged: {
                    if (pressed) {
                        page.closeFloatingPanels()
                        page.beginSeek()
                    } else if (page.seeking) {
                        page.endSeek(value)
                    }
                }

                HoverHandler {
                    onPointChanged: {
                        var local = seekSlider.mapToItem(page, point.position.x,
                                                         point.position.y)
                        page.updateSeekHover(local.x)
                    }
                    onHoveredChanged: if (!hovered) page.clearSeekHover()
                }

                background: Rectangle {
                    id: seekTrack
                    x: seekSlider.leftPadding
                    y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                    width: seekSlider.availableWidth
                    height: 3
                    radius: height / 2
                    color: page.theme.chromeTrack

                    Repeater {
                        model: page.cacheRanges

                        delegate: Rectangle {
                            x: modelData[0] * seekTrack.width
                            width: Math.max(0, (modelData[1] - modelData[0]) * seekTrack.width)
                            height: seekTrack.height
                            radius: Math.min(seekTrack.radius, width / 2)
                            color: page.theme.mediaCache
                        }
                    }

                    Rectangle {
                        width: seekSlider.visualPosition * parent.width
                        height: parent.height
                        radius: parent.radius
                        color: page.theme.mediaText
                    }

                    Repeater {
                        model: page.chapters

                        delegate: Shape {
                            id: chapterMark
                            readonly property bool active: index === page.hoveredChapter
                            readonly property real fraction: modelData.time
                                                              / Math.max(1, page.backend.duration)
                            x: Math.round(fraction * parent.width - width / 2)
                            y: -height - 3
                            width: active ? 9 : 7
                            height: active ? 5 : 4
                            visible: modelData.time > 0.5
                                     && modelData.time < page.backend.duration

                            ShapePath {
                                fillColor: chapterMark.active
                                    ? page.theme.mediaText : page.theme.chromeTextMuted
                                strokeWidth: 0
                                startX: 0
                                startY: 0
                                PathLine { x: chapterMark.width; y: 0 }
                                PathLine { x: chapterMark.width / 2; y: chapterMark.height }
                                PathLine { x: 0; y: 0 }
                            }
                        }
                    }

                    Rectangle {
                        visible: page.hoverSeekActive && !page.seeking
                                 && !page.overlayOpen
                        x: Math.max(0, Math.min(seekTrack.width - width,
                            page.hoverSeekFraction * seekTrack.width - width / 2))
                        y: -4
                        width: 2
                        height: seekTrack.height + 8
                        radius: 1
                        color: Qt.rgba(page.theme.mediaText.r, page.theme.mediaText.g,
                                       page.theme.mediaText.b, 0.72)
                    }
                }

                handle: Rectangle {
                    x: seekSlider.leftPadding
                       + seekSlider.visualPosition * (seekSlider.availableWidth - width)
                    y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                    width: 10
                    height: 10
                    radius: 5
                    color: page.theme.mediaText
                    visible: seekSlider.enabled
                             && (seekSlider.pressed || seekSlider.hovered)
                }
            }

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: page.clockText(page.backend.duration)
                color: page.theme.mediaText
                font.pixelSize: page.theme.fontMeta
                font.features: ({ "tnum": 1 })
            }

            PlayerIconButton {
                id: audioButton
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                iconName: "music"
                iconOpacity: 0.9
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("音轨")
                onHoveredChanged: page.updateMenuHover("audio", hovered)
                onClicked: page.openTrackMenu("audio", audioButton)
            }

            PlayerIconButton {
                id: subtitleButton
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                iconName: "subtitle"
                iconOpacity: 0.9
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("字幕")
                onHoveredChanged: page.updateMenuHover("sub", hovered)
                onClicked: page.openTrackMenu("sub", subtitleButton)
            }

            Rectangle {
                id: danmakuButton
                Layout.alignment: Qt.AlignVCenter

                readonly property bool danmakuActive: !!page.danmaku
                    && page.danmaku.enabled

                implicitWidth: 36
                implicitHeight: 30
                radius: page.theme.radiusSmall
                color: danmakuHover.containsMouse
                    ? page.theme.mediaHover
                    : (danmakuActive || page.danmakuPanelOpen
                        ? page.theme.mediaSelected
                        : Qt.rgba(page.theme.mediaText.r, page.theme.mediaText.g,
                                  page.theme.mediaText.b, 0.05))
                border.width: 1
                border.color: danmakuActive || page.danmakuPanelOpen
                    ? Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                              page.theme.accent.b, 0.6)
                    : page.theme.mediaBorder
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("弹幕")

                Behavior on color {
                    ColorAnimation { duration: page.theme.motionFast }
                }

                MouseArea {
                    id: danmakuHover
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                    cursorShape: Qt.PointingHandCursor
                    onClicked: page.toggleDanmakuPanel()
                }

                Label {
                    anchors.centerIn: parent
                    text: qsTr("弹")
                    color: page.theme.mediaText
                    opacity: danmakuButton.danmakuActive ? 1 : 0.72
                    font.pixelSize: page.theme.fontMeta
                    font.weight: Font.Medium
                }
            }

            Rectangle {
                id: speedButton
                Layout.alignment: Qt.AlignVCenter
                implicitWidth: 48
                implicitHeight: 30
                radius: page.theme.radiusSmall
                color: page.speedPercent !== 100
                    ? page.theme.mediaSelected
                    : (speedHover.containsMouse
                        ? page.theme.mediaHover
                        : Qt.rgba(page.theme.mediaText.r, page.theme.mediaText.g,
                                  page.theme.mediaText.b, 0.05))
                border.width: 1
                border.color: page.speedPercent !== 100
                    ? Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                              page.theme.accent.b, 0.6)
                    : page.theme.mediaBorder
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("播放速度 %1").arg(page.speedLabel(page.speedPercent))

                Behavior on color {
                    ColorAnimation { duration: page.theme.motionFast }
                }

                MouseArea {
                    id: speedHover
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                    cursorShape: Qt.PointingHandCursor
                    onContainsMouseChanged: page.updateMenuHover("speed", containsMouse)
                    onClicked: page.toggleSpeedPanel()
                }

                Label {
                    anchors.centerIn: parent
                    text: page.speedLabel(page.speedPercent)
                    color: page.theme.mediaText
                    opacity: page.speedPercent === 100 ? 0.8 : 1
                    font.pixelSize: page.theme.fontMeta
                    font.weight: page.speedPercent === 100 ? Font.Normal : Font.Medium
                }
            }

            PlayerIconButton {
                id: volumeButton
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                iconName: page.volumeIconName()
                iconOpacity: 1
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("音量控制")
                onHoveredChanged: page.updateMenuHover("volume", hovered)
                onClicked: page.toggleVolumePanel()
            }

            PlayerIconButton {
                id: fullscreenButton
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                iconName: page.isFullscreen ? "minimize" : "maximize"
                iconSize: 17
                iconOpacity: 0.82
                Accessible.name: page.isFullscreen ? qsTr("退出全屏") : qsTr("全屏")
                onClicked: {
                    page.closeFloatingPanels()
                    page.toggleFullscreen()
                }
            }
        }
    }

    Rectangle {
        id: volumePanel

        y: page.popupBottomY - height
        width: 56
        height: 208
        radius: page.theme.mediaRadius
        color: page.theme.mediaSurface
        border.width: 1
        border.color: page.theme.mediaBorder
        opacity: page.volumeOpen ? 1 : 0
        visible: opacity > 0
        z: 5
        Behavior on opacity { NumberAnimation { duration: page.theme.motionFast } }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
        }

        HoverHandler {
            onHoveredChanged: page.updateMenuHover("volume", hovered, true)
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: page.theme.gapSm
            spacing: page.theme.gapSm

            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: page.backend.volume + "%"
                color: page.theme.mediaText
                font.pixelSize: page.theme.fontCaption
                font.features: ({ "tnum": 1 })
            }

            Slider {
                id: volumeSlider
                orientation: Qt.Vertical
                Layout.fillWidth: true
                Layout.fillHeight: true
                implicitWidth: 34
                focusPolicy: Qt.NoFocus
                from: 0
                to: 100
                stepSize: 5
                value: 0
                onMoved: page.setVolume(value)

                background: Rectangle {
                    x: (volumeSlider.availableWidth - width) / 2
                    y: volumeSlider.topPadding
                    width: 4
                    height: volumeSlider.availableHeight
                    radius: width / 2
                    color: page.theme.chromeTrack

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: parent.height * volumeSlider.position
                        radius: parent.radius
                        color: page.theme.mediaText
                    }
                }

                handle: Rectangle {
                    x: (volumeSlider.availableWidth - width) / 2
                    y: volumeSlider.topPadding + volumeSlider.visualPosition
                       * (volumeSlider.availableHeight - height)
                    width: volumeSlider.pressed || volumeSlider.hovered ? 16 : 12
                    height: width
                    radius: width / 2
                    color: page.theme.mediaText
                    visible: true
                }
            }

            PlayerIconButton {
                theme: page.theme
                iconName: page.backend.muted ? "volume-x" : "volume-2"
                iconSize: 16
                iconOpacity: 1
                implicitWidth: 28
                implicitHeight: 28
                Layout.alignment: Qt.AlignHCenter
                Accessible.name: page.backend.muted ? qsTr("取消静音") : qsTr("静音")
                onClicked: page.toggleMute()
            }
        }
    }

    Connections {
        target: volumeButton
        function onXChanged() { page.updateVolumePanelPosition() }
        function onWidthChanged() { page.updateVolumePanelPosition() }
    }

    Connections {
        target: bottomBar
        function onWidthChanged() { page.updateVolumePanelPosition() }
    }

    PlaybackTrackMenu {
        id: trackMenu
        parent: page
        theme: page.theme
        backend: page.backend
        maxPopupHeight: Math.max(140, page.height - 180)

        onOpenedChanged: page.noteMenuClosed()
        onHoverChanged: function (hovered) {
            page.updateMenuHover(trackMenu.kind, hovered, true)
        }

        onTrackSelected: function (kind, id, label) {
            if (page.backend !== null)
                page.backend.selectTrack(kind, id)
            if (kind === "audio")
                page.flashOsd(qsTr("音轨：%1").arg(label))
            else if (id < 0)
                page.flashOsd(qsTr("字幕已关闭"))
            else
                page.flashOsd(qsTr("字幕：%1").arg(label))
            page.showChrome()
        }

        onStyleRequested: {
            page.toggleSubtitleStyle()
            page.showChrome()
        }

        onLoadSubtitleRequested: {
            trackMenu.close()
            page.showChrome()
            subtitleDialog.open()
        }
    }

    PlaybackSpeedPanel {
        id: speedPanel
        theme: page.theme
        backend: page.backend
        open: page.speedOpen
        current: page.speedPercent
        popupBottom: page.popupBottomY
        rightInset: page.episodePanelInset
        z: 5

        onHoverChanged: function (hovered) { page.updateMenuHover("speed", hovered, true) }
        onSpeedEdited: function (percent) { page.previewSpeed(percent) }
        onSpeedCommitted: function (percent) { page.commitSpeed(percent) }
    }

    PlaybackSubtitlePanel {
        id: subtitlePanel
        theme: page.theme
        backend: page.backend
        open: page.subStyleOpen
        anchorItem: bottomBar
        popupBottom: page.popupBottomY
        rightInset: page.episodePanelInset
        z: 5

        onCloseRequested: {
            page.subStyleOpen = false
            page.showChrome()
        }
    }

    PlaybackDanmakuPanel {
        id: danmakuPanel
        theme: page.theme
        danmaku: page.danmaku
        open: page.danmakuPanelOpen
        popupBottom: page.popupBottomY
        rightInset: page.episodePanelInset
        z: 5

        onCloseRequested: {
            page.danmakuPanelOpen = false
            page.showChrome()
        }
        onTitlePickerRequested: page.openDanmakuTitleDialog()
    }

    DanmakuTitleDialog {
        id: danmakuTitleDialog
        theme: page.theme
        danmaku: page.danmaku
        hostWidth: page.width
        hostHeight: page.height

        onOpened: page.danmakuTitleDialogOpen = true
        onClosed: {
            page.danmakuTitleDialogOpen = false
            if (page.active)
                page.showChrome()
        }
    }

    Rectangle {
        id: osd

        anchors.horizontalCenter: videoArea.horizontalCenter
        anchors.bottom: bottomBar.top
        anchors.bottomMargin: page.theme.gapMd
        width: osdLabel.implicitWidth + page.theme.gapXl
        height: 32
        radius: page.theme.radiusControl
        color: page.theme.mediaSurface
        opacity: page.osdText.length > 0 ? 1 : 0
        visible: opacity > 0
        z: 6
        Behavior on opacity { NumberAnimation { duration: page.theme.motionFast } }

        Label {
            id: osdLabel
            anchors.centerIn: parent
            text: page.osdText
            color: page.theme.mediaText
            font.pixelSize: page.theme.fontMeta
        }
    }

    Rectangle {
        id: seekPreview

        readonly property var chapter: page.previewChapter >= 0
                                       && page.previewChapter < page.chapters.length
                                       ? page.chapters[page.previewChapter] : null
        readonly property string chapterText: chapter
            ? page.chapterLabel(chapter, page.previewChapter) : ""
        readonly property bool shown: page.hoverSeekActive
                                      && page.backend.duration > 0
                                      && !page.seeking && !page.overlayOpen
                                      && page.osdText.length === 0
        y: Math.round(page.seekTipY - height - page.theme.gapMd)
        width: previewContent.implicitWidth + page.theme.gapLg
        height: 30
        radius: page.theme.radiusControl
        color: page.theme.mediaSurface
        border.width: 1
        border.color: page.theme.mediaBorder
        visible: shown
        z: 7
        x: Math.max(page.theme.gapSm,
                    Math.min(videoArea.width - width - page.theme.gapSm,
                             page.hoverSeekX - width / 2))

        Row {
            id: previewContent
            anchors.centerIn: parent
            spacing: 6

            Label {
                text: page.clockText(page.hoverSeekTime)
                color: page.theme.mediaText
                font.pixelSize: page.theme.fontMeta
                font.weight: Font.Medium
                font.features: ({ "tnum": 1 })
            }

            Label {
                visible: seekPreview.chapterText.length > 0
                text: seekPreview.chapterText
                color: page.theme.mediaTextMuted
                font.pixelSize: page.theme.fontCaption
            }
        }
    }

    Rectangle {
        id: nextOverlay
        visible: page.pendingNext !== null
        anchors.horizontalCenter: videoArea.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 92
        width: Math.min(videoArea.width - 32, 460)
        implicitHeight: nextRow.implicitHeight + 20
        radius: page.theme.mediaRadius
        color: page.theme.mediaSurface
        border.width: 1
        border.color: page.theme.mediaBorder
        z: 8

        MouseArea {
            anchors.fill: parent
        }

        RowLayout {
            id: nextRow
            anchors.fill: parent
            anchors.margins: 10
            spacing: page.theme.gapSm

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                Label {
                    Layout.fillWidth: true
                    text: page.pendingNext ? "即将播放 " + page.pendingNext.label : ""
                    color: page.theme.mediaText
                    font.pixelSize: page.theme.fontBody
                    font.bold: true
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    text: page.pendingNextSeconds + " 秒后开始"
                    color: page.theme.mediaTextMuted
                    font.pixelSize: page.theme.fontMeta
                }
            }

            PlayerActionButton {
                text: "立即播放"
                primary: true
                onClicked: page.playNextNow()
            }

            PlayerActionButton {
                text: "取消"
                onClicked: page.cancelNext()
            }
        }
    }

    Binding {
        target: seekSlider
        property: "value"
        value: page.backend.position
        when: !seekSlider.pressed && !page.seeking
    }

    Binding {
        target: volumeSlider
        property: "value"
        value: page.backend.volume
        when: !volumeSlider.pressed
    }

    FontMetrics {
        id: sourceMetrics
    }

    PlayerMenu {
        id: sourceMenu
        parent: page
        width: page.sourceMenuPreferredWidth

        onOpenedChanged: page.noteMenuClosed()
        onHoverChanged: function (hovered) { page.updateMenuHover("source", hovered, true) }

        onAboutToShow: {
            var item = page.sourceMenuAnchor || sourceButton
            var anchor = item.mapToItem(page, 0, 0)
            x = Math.max(8, Math.min(page.width - width - 8,
                anchor.x + item.width - width))
            y = Math.min(page.height - height - 8, anchor.y + item.height + 4)
        }

        PlayerMenuItem {
            text: "换下一个源"
            enabled: page.backend.canTryNextSource
            onTriggered: {
                page.manualSourceSelected = true
                page.backend.playNextSource()
            }
        }

        Repeater {
            model: page.sourceMenuRows

            delegate: PlayerMenuItem {
                required property var modelData

                readonly property bool isHeader: modelData.rowType === "group"
                readonly property string providerIconUrl:
                    page.sourceIconUrl(modelData.iconUrl)

                text: modelData.failed
                    ? modelData.label + "（不可用）" : modelData.label
                elideText: true
                sectionHeader: isHeader
                nested: !!modelData.indent
                icon.source: providerIconUrl
                icon.width: isHeader && providerIconUrl.length > 0 ? 16 : 0
                icon.height: isHeader && providerIconUrl.length > 0 ? 16 : 0
                enabled: !isHeader && !modelData.failed
                checkable: !isHeader
                checked: !isHeader && !!modelData.active
                onTriggered: {
                    if (!isHeader && !modelData.failed)
                        page.chooseSource(modelData.candidateIndex)
                }
            }
        }
    }

    PlayerMenu {
        id: moreMenu
        parent: page

        onOpenedChanged: page.noteMenuClosed()
        onHoverChanged: function (hovered) { page.updateMenuHover("more", hovered, true) }

        onAboutToShow: {
            var anchor = moreButton.mapToItem(page, 0, 0)
            x = Math.min(page.width - width - 8, anchor.x + moreButton.width - width)
            y = anchor.y + moreButton.height
        }

        PlayerMenuItem {
            text: "打开视频"
            icon.name: "folder-open"
            onTriggered: videoDialog.open()
        }

        PlayerMenuItem {
            text: "磁力链接"
            icon.name: "insert-link"
            onTriggered: btDialog.open()
        }

        PlayerMenuSeparator {}

        PlayerMenuItem {
            text: page.backend.anime4k === 4 && page.backend.anime4kEffective >= 0
                ? "超分：自动 · 当前 " + page.anime4kTierLabel(page.backend.anime4kEffective)
                : "超分：自动"
            checkable: true
            checked: page.backend.anime4k === 4
            onTriggered: page.backend.setAnime4k(4)
        }

        PlayerMenuItem {
            visible: page.backend.anime4k === 4 && page.backend.anime4kReason.length > 0
            enabled: false
            text: page.backend.anime4k === 4 ? page.backend.anime4kReason : ""
        }

        PlayerMenuItem {
            text: "超分：关闭"
            checkable: true
            checked: page.backend.anime4k === 0
            onTriggered: page.backend.setAnime4k(0)
        }

        PlayerMenuItem {
            text: "超分：A · 高画质"
            checkable: true
            checked: page.backend.anime4k === 1
            onTriggered: page.backend.setAnime4k(1)
        }

        PlayerMenuItem {
            text: "超分：B · 均衡"
            checkable: true
            checked: page.backend.anime4k === 2
            onTriggered: page.backend.setAnime4k(2)
        }

        PlayerMenuItem {
            text: "超分：C · 轻量"
            checkable: true
            checked: page.backend.anime4k === 3
            onTriggered: page.backend.setAnime4k(3)
        }

        PlayerMenuSeparator {}

        PlayerMenuItem {
            text: "后台下载本集"
            icon.name: "download"
            enabled: page.backend.btActive
            onTriggered: page.backgroundDownloadRequested()
        }

        PlayerMenuSeparator {}

        PlayerMenuItem {
            text: "停止播放"
            icon.name: "media-playback-stop"
            enabled: page.backend.hasVideo || page.backend.btActive
                     || page.backend.resolving || page.backend.preparing
            onTriggered: page.backend.stop()
        }
    }

    Timer {
        interval: 100
        repeat: true
        running: page.active
        onTriggered: page.backend.tick()
    }
}

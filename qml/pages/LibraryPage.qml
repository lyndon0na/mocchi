import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 继续：全宽开放预览 + 无卡片海报架；待看与继续在书架里，等更新按
// 日期排成横向时间线，已看完和本机播放默认折叠。所有展示文案
// （徽标、集数、相对时间）都在 rebuild() 里一次算好，组件只负责画。
// 主推封面取色只用于顶部主推区域，其余区域沿用基础主题。
Item {
    id: page

    property var backend
    property var bangumi
    property var theme
    property bool active: false
    property bool windowActive: true
    property var items: []
    property var timelineItems: []
    property var continueItems: []
    property var completedItems: []
    property var previewItems: []
    property var upNextItems: []
    property var continueShelfItems: []
    property bool completedExpanded: false
    property bool localExpanded: false
    property string lastContinueJson: ""
    property string lastOnDeckJson: ""
    property string lastBacklogJson: ""
    property string lastHiddenJson: ""
    property string lastCollectionNotice: ""
    property bool lastSessionChecked: false
    property bool lastLoggedIn: false
    property double lastRefreshAt: 0
    property string lastRefreshHistoryJson: ""
    property bool rebuildPending: false
    property bool rebuildScheduled: false
    property double lastRebuildAt: 0
    property color coverPrimary: "transparent"
    property color coverSecondary: "transparent"
    property bool hasCoverColor: false
    property string paletteCoverUrl: ""
    property bool palettePending: false
    signal resumeRequested(string key)
    signal removeHistoryRequested(string key)
    signal playEpisodeRequested(var item)
    signal openSubjectRequested(int id)
    signal loginRequested()
    signal exploreRequested()
    signal browseLibraryRequested()

    readonly property var previewItem: {
        return page.previewItems.length > 0 ? page.previewItems[0] : null
    }

    // 开放预览只关心当前选中条目；详情异步回来后补齐简介、标签和评分。
    readonly property var previewSubject: {
        var item = page.previewItem
        var id = item ? (item.subject_id || 0) : 0
        if (!(id > 0) || !page.bangumi)
            return null
        try {
            var value = JSON.parse(page.bangumi.subjectJson || "null")
            if (!value || typeof value !== "object")
                return null
            return (value.id || 0) === id ? value : null
        } catch (error) {
            return null
        }
    }

    readonly property string previewCoverSource: {
        var subject = page.previewSubject
        if (subject && subject.cover && subject.cover.length > 0)
            return subject.cover
        var item = page.previewItem
        return item && item.cover ? String(item.cover) : ""
    }

    readonly property string activeSelectedKey: page.previewItem
        ? page.itemKey(page.previewItem) : ""

    SubjectTheme {
        id: pageTheme
        baseTheme: page.theme
        hasCoverColor: page.hasCoverColor
        coverPrimary: page.coverPrimary
        coverSecondary: page.coverSecondary
    }

    function withMaxSaturation(color, maxSaturation) {
        if (!color || color.a <= 0 || color.hslSaturation <= maxSaturation)
            return color
        return Qt.hsla(color.hslHue, maxSaturation, color.hslLightness, 1)
    }

    readonly property color pageBgTop: page.withMaxSaturation(
        pageTheme.pageBgTop, 0.18)
    readonly property color pageBgBottom: page.withMaxSaturation(
        pageTheme.pageBgBottom, 0.16)
    readonly property color heroGlowPrimary: page.hasCoverColor
        ? page.withMaxSaturation(pageTheme.accent, 0.18) : "transparent"
    readonly property color heroGlowSecondary: page.hasCoverColor
        ? page.withMaxSaturation(pageTheme.pageGlowSecondary, 0.16)
        : "transparent"
    readonly property real heroCoverWidth: page.width - theme.gapLg * 2 >= 880
        ? 202 : 170
    readonly property real heroCoverHeight: page.width - theme.gapLg * 2 >= 880
        ? 286 : 240
    readonly property real heroTop: pageTitleRow.y + pageTitleRow.height
        + theme.gapMd + homeColumn.y + homeHero.y
    // 氛围色集中在主推左上角 / 顶部，小幅扩散后向右侧淡出。
    readonly property real ambientPrimaryX: theme.gapLg
        + heroCoverWidth * 0.38
    readonly property real ambientPrimaryY: page.heroTop
        + heroCoverHeight * 0.28
    readonly property real ambientPrimaryRadius: Math.min(360,
        Math.max(220, page.width * 0.32))
    readonly property real ambientSecondaryX: theme.gapLg + heroCoverWidth
        + theme.gapXl
    readonly property real ambientSecondaryY: page.heroTop + theme.gapXl
    readonly property real ambientSecondaryRadius: Math.min(300,
        Math.max(180, page.width * 0.24))
    // 主推上半部保留淡淡的环境色，到摘要 / 操作区域平滑淡出。
    readonly property real ambienceFadeStart: page.heroTop
        + heroCoverHeight * 0.30
    readonly property real ambienceHeight: Math.min(page.height,
        page.heroTop + Math.min(homeHero.height, heroCoverHeight * 0.90))
    readonly property bool heroVisible: contentFlick.visible
        && homeHero.visible && homeHero.height > 0
    readonly property real heroVisibility: {
        if (!page.heroVisible || contentFlick.height <= 0)
            return 0
        var heroTop = homeColumn.y + homeHero.y - page.scrollOffset
        var heroBottom = heroTop + homeHero.height
        var visibleHeight = Math.min(contentFlick.height, heroBottom)
            - Math.max(0, heroTop)
        if (!(visibleHeight > 0))
            return 0
        return Math.min(1, visibleHeight / Math.max(1, homeHero.height))
    }
    readonly property bool heroInView: page.heroVisibility > 0.001
    // 顶部回弹会把 contentY 拉成负值；染色层只跟随正常向下滚动。
    readonly property real scrollOffset: Math.max(0, contentFlick.contentY)
    // 标题栏按 16 档跟随滚动淡出，避免逐像素重写 Wayland 调色板。
    readonly property real titleBarFade: Math.round(
        page.heroVisibility * 16) / 16
    readonly property color titleBarBackground: pageTheme.mix(
        theme.surface, page.pageBgTop, page.titleBarFade)
    readonly property color titleBarBackgroundAlt: pageTheme.mix(
        theme.surface, page.pageBgBottom, page.titleBarFade)

    // KDE Wayland 下交给窗口标题栏的配色：随主推可见比例一起淡回基础主题。
    readonly property var titleBarPalette: {
        var fade = page.titleBarFade
        return {
            background: page.titleBarBackground,
            backgroundAlt: page.titleBarBackgroundAlt,
            foreground: pageTheme.textPrimary,
            foregroundInactive: pageTheme.textSecondary,
            foregroundMuted: pageTheme.textMuted,
            base: pageTheme.base,
            surfaceRaised: pageTheme.surfaceRaised,
            button: pageTheme.button,
            accent: pageTheme.mix(theme.accent, pageTheme.accent, fade),
            accentForeground: pageTheme.mix(theme.accentForeground,
                                            pageTheme.accentForeground, fade),
            accentText: pageTheme.mix(theme.accentText, pageTheme.accentText,
                                      fade),
            danger: pageTheme.danger,
            success: pageTheme.success
        }
    }

    // 追番日历按播出日期分组；timelineItems 已按时间升序排好。
    readonly property var timelineGroups: {
        var groups = []
        var current = null
        for (var i = 0; i < page.timelineItems.length; i++) {
            var item = page.timelineItems[i]
            var key = item.day_key || ""
            if (current === null || current.key !== key) {
                current = {
                    key: key,
                    label: item.day_label || "",
                    isToday: item.day_today === true,
                    items: []
                }
                groups.push(current)
            }
            current.items.push(item)
        }
        return groups
    }

    // subject_id -> 隐藏时间（秒）。条目是否重新出现由 rebuild 比较时间决定。
    readonly property var hiddenMap: {
        var list = parseItems(backend ? (backend.homeHiddenJson || "[]") : "[]")
        var map = {}
        for (var i = 0; i < list.length; i++)
            map[list[i].subject_id] = list[i].hidden_at || 0
        return map
    }

    readonly property var localItems: page.items.filter(function (item) {
        return item.kind === "history" && !(item.subject_id > 0)
    })

    readonly property bool contentLoading: page.bangumi
        && (page.bangumi.restoring || page.bangumi.onDeckLoading)
    readonly property bool hasContent: page.previewItems.length > 0
        || page.continueItems.length > 0
        || page.completedItems.length > 0
        || page.localItems.length > 0
    readonly property bool showSkeleton: page.contentLoading && !page.hasContent

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function resetCoverPalette() {
        hasCoverColor = false
        coverPrimary = "transparent"
        coverSecondary = "transparent"
    }

    // 只在继续页可见时提交采样，避免和详情页共用采样器时互相覆盖；
    // 隐藏期间主推封面变化会清掉旧色，回到继续页后再补取。
    function refreshCoverPalette() {
        var cover = page.previewCoverSource
        if (!page.active) {
            if (cover !== page.paletteCoverUrl) {
                page.paletteCoverUrl = ""
                page.palettePending = false
                page.resetCoverPalette()
            }
            return
        }
        if (cover === page.paletteCoverUrl
                && (page.hasCoverColor || !page.palettePending))
            return
        page.paletteCoverUrl = cover
        page.resetCoverPalette()
        page.palettePending = cover.length > 0
        if (page.palettePending && typeof CoverPalette !== "undefined" && CoverPalette)
            CoverPalette.sample(cover)
    }

    function clamp01(value) {
        if (!isFinite(value))
            return 0
        return Math.max(0, Math.min(1, value))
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

    // 只取日期部分，按本机时区换算，避免 ISO 时间被当成 UTC 差一天。
    function parseDay(text) {
        if (!text || text.length < 10)
            return NaN
        var parts = text.slice(0, 10).split("-")
        if (parts.length !== 3)
            return NaN
        var date = new Date(Number(parts[0]), Number(parts[1]) - 1, Number(parts[2]))
        return isNaN(date.getTime()) ? NaN : date
    }

    function dayDiff(text) {
        var date = parseDay(text)
        if (isNaN(date))
            return NaN
        var now = new Date()
        var today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
        return Math.round((date.getTime() - today.getTime()) / 86400000)
    }

    function epochDate(epoch) {
        if (!(epoch > 0))
            return null
        return new Date(epoch * 1000)
    }

    function epochDiff(epoch) {
        var date = epochDate(epoch)
        if (date === null)
            return NaN
        var now = new Date()
        var today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
        var day = new Date(date.getFullYear(), date.getMonth(), date.getDate())
        return Math.round((day.getTime() - today.getTime()) / 86400000)
    }

    function clockAt(epoch) {
        var date = epochDate(epoch)
        if (date === null)
            return ""
        var hours = date.getHours()
        var minutes = date.getMinutes()
        return (hours < 10 ? "0" : "") + hours + ":"
            + (minutes < 10 ? "0" : "") + minutes
    }

    function isoDayAt(epoch) {
        var date = epochDate(epoch)
        if (date === null)
            return ""
        var month = date.getMonth() + 1
        var day = date.getDate()
        return date.getFullYear() + "-"
            + (month < 10 ? "0" : "") + month + "-"
            + (day < 10 ? "0" : "") + day
    }

    function weekdayName(text) {
        var date = parseDay(text)
        if (isNaN(date))
            return ""
        return ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][date.getDay()]
    }

    function updateBadge(airdate) {
        var diff = dayDiff(airdate)
        if (isNaN(diff))
            return ""
        if (diff === 0)
            return "今天更新"
        if (diff === -1)
            return "昨天更新"
        if (diff === 1)
            return "明天更新"
        if (diff > -7)
            return weekdayName(airdate) + "更新"
        return ""
    }

    function isToday(airdate) {
        return dayDiff(airdate) === 0
    }

    // 时间线的日期节点：今天 / 明天 / 周X，后面始终跟月/日，
    // 避免「下集周日」被读成「下周日」。
    function describeDay(airdate) {
        var diff = dayDiff(airdate)
        if (isNaN(diff))
            return { key: "none", label: "已播完", sort: 1e12, today: false }
        var date = parseDay(airdate)
        var prefix = diff === 0 ? "今天" : (diff === 1 ? "明天" : weekdayName(airdate))
        return {
            key: airdate.slice(0, 10),
            label: prefix + " · " + (date.getMonth() + 1) + "/" + date.getDate(),
            sort: date.getTime() / 1000,
            today: diff === 0
        }
    }

    function describeAiring(epoch) {
        var date = epochDate(epoch)
        if (date === null)
            return { key: "none", label: "已播完", sort: 1e12, today: false }
        var diff = epochDiff(epoch)
        var prefix = diff === 0 ? "今天" : (diff === 1 ? "明天"
            : ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][date.getDay()])
        return {
            key: isoDayAt(epoch),
            label: prefix + " · " + (date.getMonth() + 1) + "/" + date.getDate(),
            sort: epoch,
            today: diff === 0
        }
    }

    function timelineMeta(episode, epoch, watched, total, caughtUp) {
        var parts = []
        if (episode && episode.length > 0)
            parts.push("第 " + episode + " 集")
        // 日期由时间轴节点提供，行内只保留具体时刻。
        if (epoch > 0) {
            parts.push(page.clockAt(epoch))
        }
        if (total > 0)
            parts.push((caughtUp ? "已追平 " : "已看 ") + watched + " / " + total)
        else
            parts.push(caughtUp ? "已追平" : "已看 " + watched)
        return parts.join(" · ")
    }

    function cloneObject(source) {
        var copy = {}
        for (var key in source)
            copy[key] = source[key]
        return copy
    }

    function itemKey(item) {
        if (!item)
            return ""
        if ((item.subject_id || 0) > 0)
            return "subject:" + item.subject_id
        if (item.key && item.key.length > 0)
            return "history:" + item.key
        return ""
    }

    function isPendingItem(item) {
        if (!item || item.kind === "waiting" || item.hidden)
            return false
        if (item.kind === "history")
            return (item.subject_id || 0) > 0
        return item.tight === true
    }

    function pendingItemsFrom(list) {
        var pending = []
        for (var i = 0; i < list.length; i++) {
            if (page.isPendingItem(list[i]))
                pending.push(list[i])
        }
        return pending
    }

    function posterMeta(item) {
        var kind = item.kind || ""
        if (kind === "waiting") {
            if ((item.wait_time || "").length > 0)
                return item.wait_time
            return item.wait_line || item.status_line || ""
        }
        if (kind === "update") {
            var watched = Math.max(0, Math.round(item.ep_status || 0))
            var total = item.total_episodes || 0
            if ((item.footer_line || "").length > 0
                    && (item.episode_label || "").length > 0)
                return item.episode_label
            if (watched > 0 && total > 0)
                return watched + " / " + total + " 集"
            return item.episode_label || (total > 0 ? "0 / " + total + " 集"
                : (item.status_line || ""))
        }
        if (kind === "continue") {
            var continueTotal = item.total_episodes || 0
            var continueWatched = Math.max(0, Math.round(item.ep_status || 0))
            if (continueTotal > 0)
                return continueWatched + " / " + continueTotal + " 集"
            return item.status_line || ""
        }
        if (kind === "history")
            return item.footer_line || item.status_line || ""
        return item.status_line || item.footer_line || ""
    }

    function episodeShelfMeta(item) {
        if (!item)
            return ""
        if ((item.episode_label || "").length > 0)
            return item.episode_label
        if ((item.episode || 0) > 0)
            return "第 " + Math.round(item.episode) + " 集"
        return item.status_line || ""
    }

    function posterBadge(item) {
        if (item.kind === "waiting")
            return item.day_short || ""
        if (item.kind === "update")
            return item.badge || ""
        return ""
    }

    function posterBadgeToday(item) {
        return item.kind === "update" && item.badge_today === true
    }

    function withPosterFields(item) {
        var copy = page.cloneObject(item)
        copy.ref = page.itemKey(item)
        copy.poster_meta = page.posterMeta(item)
        copy.poster_badge = page.posterBadge(item)
        copy.poster_badge_today = page.posterBadgeToday(item)
        copy.poster_playable = page.canPlayItem(item)
        return copy
    }

    function ensurePreviewSubject() {
        if (!page.bangumi || !page.active)
            return
        var current = page.previewItem
        if (!current)
            return
        var id = current.subject_id || 0
        if (id <= 0)
            return
        if (page.bangumi.subjectId === id)
            return
        page.bangumi.ensureSession()
        page.bangumi.loadSubject(id)
    }

    function canPlayItem(item) {
        if (!item)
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

    function syncDerivedViews(result, continues, completed) {
        var pending = page.pendingItemsFrom(result)
        var upNext = []
        for (var p = 1; p < pending.length; p++) {
            var next = page.withPosterFields(pending[p])
            next.poster_meta = page.episodeShelfMeta(pending[p])
            upNext.push(next)
        }
        upNextItems = upNext
        var continueShelf = []
        for (var c = 0; c < continues.length; c++)
            continueShelf.push(page.withPosterFields(continues[c]))
        continueShelfItems = continueShelf

        var candidates = []
        var i = 0
        for (i = 0; i < pending.length; i++)
            candidates.push(pending[i])
        for (i = 0; i < result.length; i++) {
            if (result[i].kind === "waiting" && !result[i].hidden)
                candidates.push(result[i])
        }
        for (i = 0; i < continues.length; i++)
            candidates.push(continues[i])
        for (i = 0; i < completed.length; i++)
            candidates.push(completed[i])
        for (i = 0; i < result.length; i++) {
            if (result[i].kind === "history")
                candidates.push(result[i])
        }

        var previews = []
        var seen = {}
        for (i = 0; i < candidates.length; i++) {
            var key = page.itemKey(candidates[i])
            if (key.length === 0 || seen[key] === true)
                continue
            seen[key] = true
            previews.push(candidates[i])
        }
        previewItems = previews
    }

    // 时间轴的一条只表示「这部番下一次会播哪集」；当前待看的已播集仍留在
    // 待看里，不会在这里重复。没有精确时刻时按 Bangumi 日期，且只收未来日期。
    function addTimelineEntry(list, update, episode, episodeNumber, epoch, airdate,
                              watched, total, caughtUp, hidden, now) {
        if (hidden || !(episode > 0))
            return
        if (epoch > 0) {
            if (epoch <= now)
                return
        } else {
            var diff = page.dayDiff(airdate)
            if (isNaN(diff) || diff <= 0)
                return
        }
        var day = epoch > 0 ? page.describeAiring(epoch) : page.describeDay(airdate)
        var number = episodeNumber && episodeNumber.length > 0
            ? episodeNumber : String(Math.round(episode))
        var timeText = epoch > 0 ? page.clockAt(epoch) : ""
        var posterMetaParts = []
        if (number.length > 0)
            posterMetaParts.push("第 " + number + " 集")
        if (timeText.length > 0)
            posterMetaParts.push(timeText)
        list.push({
            kind: "timeline",
            subject_id: update.subject_id,
            ref: "subject:" + update.subject_id,
            title: page.updateTitle(update),
            cover: update.cover || "",
            nsfw: update.nsfw === true,
            episode: episode,
            poster_meta: posterMetaParts.join(" · "),
            poster_badge: "",
            poster_badge_today: false,
            poster_playable: false,
            timeline_airing_at: epoch || 0,
            timeline_airdate: airdate || "",
            timeline_episode_label: number.length > 0 ? "第 " + number + " 集" : "",
            timeline_time: timeText,
            timeline_progress: total > 0
                ? (caughtUp ? "已追平 " : "已看 ") + watched + " / " + total
                : (caughtUp ? "已追平" : "已看 " + watched),
            timeline_meta: page.timelineMeta(number, epoch, watched, total, caughtUp),
            day_key: day.key,
            day_label: day.label,
            day_today: day.today === true,
            timeline_sort: day.sort
        })
    }

    function scheduleAiringTimer() {
        if (!page.active || !page.windowActive) {
            airingTimer.stop()
            return
        }
        var now = Date.now() / 1000
        var next = 0
        for (var i = 0; i < page.timelineItems.length; i++) {
            var item = page.timelineItems[i]
            var at = item.timeline_airing_at || 0
            if (at > now && (next === 0 || at < next))
                next = at
        }
        if (next === 0) {
            airingTimer.stop()
            return
        }
        var delay = Math.round((next - now) * 1000) + 1200
        airingTimer.interval = Math.max(1000, Math.min(2147480000, delay))
        airingTimer.restart()
    }

    function agoPhrase(seconds) {
        if (!(seconds > 0))
            return ""
        var diff = Math.floor(Date.now() / 1000 - seconds)
        if (diff < 60)
            return "刚刚"
        if (diff < 3600)
            return Math.max(1, Math.floor(diff / 60)) + " 分钟前"
        if (diff < 86400)
            return Math.floor(diff / 3600) + " 小时前"
        var days = Math.floor(diff / 86400)
        if (days === 1)
            return "昨天"
        if (days < 7)
            return days + " 天前"
        return ""
    }

    function sourceLabel(kind) {
        if (kind === "magnet")
            return "磁力播放"
        if (kind === "pikpak")
            return "PikPak 秒传"
        if (kind === "torrent")
            return "BT 资源"
        if (kind === "stream")
            return "流媒体"
        return "本地视频"
    }

    function updateTitle(update) {
        if (update.title && update.title.length > 0)
            return update.title
        if (update.name_cn && update.name_cn.length > 0)
            return update.name_cn
        return update.name || ""
    }

    function historyTitle(history) {
        if (history.subject_title && history.subject_title.length > 0)
            return history.subject_title
        return history.title || ""
    }

    function progressFooter(position, duration) {
        if (duration > 0)
            return "看到 " + clockText(position) + " / " + clockText(duration)
        return ""
    }

    /// 继续列表只显示已看进度。
    function continueStatus(watched, total) {
        return total > 0
            ? "看到 " + watched + " / " + total + " 集"
            : "看到 " + watched + " 集"
    }

    function playItem(item) {
        if (!item)
            return
        // 有番剧上下文的记录走详情页的开播流程，旧资源失效时才能自动退回搜源。
        // 本地文件 / 磁力等条目没有番剧上下文，仍直接续播。
        if (item.subject_id > 0 && item.episode > 0)
            page.playEpisodeRequested(item)
        else if (item.key && item.key.length > 0)
            page.resumeRequested(item.key)
        else
            page.playEpisodeRequested(item)
    }

    // 「移除」：追番条目只在本机记一个隐藏时间，本机播放记录直接删掉。
    function hideItem(item) {
        if (!item)
            return
        if (item.subject_id > 0) {
            if (backend)
                backend.hideHomeSubject(item.subject_id)
            return
        }
        if (item.key && item.key.length > 0)
            page.removeHistoryRequested(item.key)
    }

    function removeShelfItem(item) {
        if (!item)
            return
        if (item.kind === "history" && item.key && item.key.length > 0) {
            page.removeHistoryRequested(item.key)
            return
        }
        page.hideItem(item)
    }

    function requestRebuild() {
        page.rebuildPending = true
        if (page.active)
            page.scheduleRebuild()
    }

    function scheduleRebuild() {
        if (page.rebuildScheduled)
            return
        page.rebuildScheduled = true
        Qt.callLater(function () {
            page.rebuildScheduled = false
            if (!page.active || !page.rebuildPending)
                return
            page.rebuild()
        })
    }

    /// 隐藏之后，只有「新集播出」或「重新播放」比隐藏时间更晚才放回来。
    function isHiddenItem(subjectId, reactivatedAt) {
        var hiddenAt = page.hiddenMap[subjectId]
        if (!(hiddenAt > 0))
            return false
        return hiddenAt >= (reactivatedAt || 0)
    }

    function rebuild() {
        var now = Date.now() / 1000
        var updates = parseItems(lastOnDeckJson)
        var history = parseItems(lastContinueJson)
        var backlog = parseItems(lastBacklogJson)
        var result = []
        var timeline = []
        var completed = []
        var completedSeen = {}
        var completedSubjects = {}
        var seenSubjects = {}
        var playbackBySubject = {}

        for (var b = 0; b < backlog.length; b++) {
            var scanned = backlog[b]
            var scannedTotal = scanned.eps || 0
            var scannedWatched = Math.max(0, scanned.ep_status || 0)
            if (scannedTotal > 0 && scannedWatched >= scannedTotal)
                completedSubjects[scanned.subject_id] = true
        }

        for (var h = 0; h < history.length; h++) {
            var played = history[h]
            if (played.subject_id > 0 && played.episode_type === 0)
                playbackBySubject[played.subject_id] = Math.max(
                    playbackBySubject[played.subject_id] || 0, played.updated_at || 0)
        }

        for (var i = 0; i < updates.length; i++) {
            var update = updates[i]
            if (seenSubjects[update.subject_id] === true)
                continue
            seenSubjects[update.subject_id] = true

            var total = update.total_episodes || 0
            var watched = update.ep_status || 0
            var seriesProgress = total > 0 ? clamp01(watched / total) : 0
            var activity = airdateSeconds(update.latest_airdate)
            activity = Math.max(activity, page.timestampSeconds(update.updated_at))
            var reactivatedAt = Math.max(activity,
                playbackBySubject[update.subject_id] || 0)
            var hidden = page.isHiddenItem(update.subject_id, reactivatedAt)

            // 已追平、等下一集：不占待看位，但单独列出来，
            // 用户才知道自己是「没更新」而不是「漏了」。
            // 首页一直开着时，定时器到点后把已播的 waiting 本地挪回待看。
            var dueWaiting = update.kind === "waiting"
                && (update.next_airing_at || 0) > 0
                && (update.next_airing_at || 0) <= now
                && (update.next_episode || 0) > 0
                && (!update.next_airdate || update.next_airdate <= page.isoDayAt(now))
            if (dueWaiting) {
                update = page.cloneObject(update)
                update.kind = "update"
                update.unwatched = 1
            }
            if (update.kind === "waiting") {
                // 整部看完的条目不再留在等更新里，转到下方「已看完」。
                if (total > 0 && watched >= total) {
                    if (!hidden && !completedSeen[update.subject_id]) {
                        completedSeen[update.subject_id] = true
                        completed.push({
                            subject_id: update.subject_id,
                            title: page.updateTitle(update),
                            cover: update.cover || "",
                            nsfw: update.nsfw === true,
                            ep_status: watched,
                            total_episodes: total,
                            status_line: "已看 " + watched + " / " + total + " 集 · 已看完",
                            sort_time: Math.max(activity,
                                page.timestampSeconds(update.updated_at))
                        })
                    }
                    completedSubjects[update.subject_id] = true
                    continue
                }
                var upcomingEpisode = update.upcoming_episode || update.next_episode || 0
                var upcomingNumber = update.upcoming_episode_number
                    || update.next_episode_number || ""
                var airingAt = update.upcoming_airing_at
                    || update.next_airing_at || 0
                var upcomingDate = update.upcoming_airdate
                    || update.next_airdate || ""
                page.addTimelineEntry(timeline, update, upcomingEpisode, upcomingNumber,
                                      airingAt, upcomingDate, watched, total, true,
                                      hidden, now)
                var day = airingAt > 0
                    ? page.describeAiring(airingAt)
                    : page.describeDay(upcomingDate)
                result.push({
                    kind: "waiting",
                    key: "",
                    subject_id: update.subject_id,
                    title: updateTitle(update),
                    cover: update.cover || "",
                    nsfw: update.nsfw === true,
                    air_status: update.air_status || "",
                    episode: 0,
                    episode_id: 0,
                    episode_label: "",
                    position: 0,
                    duration: 0,
                    progress: 0,
                    series_progress: seriesProgress,
                    badge: "",
                    status_line: total > 0
                        ? "已追平 " + watched + " / " + total
                        : "已追平",
                    footer_line: "",
                    bar_text: "",
                    play_label: "",
                    wait_line: update.next_episode_number
                        && update.next_episode_number.length > 0
                        ? "第 " + update.next_episode_number + " 集"
                        : "",
                    wait_time: airingAt > 0 ? page.clockAt(airingAt) : "",
                    day_short: day.label.indexOf(" · ") > 0
                        ? day.label.slice(0, day.label.indexOf(" · "))
                        : day.label,
                    day_key: day.key,
                    day_label: day.label,
                    day_sort: day.sort,
                    day_today: day.today === true,
                    timeline_sort: day.sort,
                    timeline_meta: "",
                    sort_time: activity,
                    hidden: hidden
                })
                continue
            }

            var best = null
            var latest = null
            for (var j = 0; j < history.length; j++) {
                var candidate = history[j]
                if (candidate.subject_id !== update.subject_id
                        || candidate.episode_type !== 0)
                    continue
                if (latest === null || candidate.updated_at > latest.updated_at)
                    latest = candidate
                if (candidate.episode + 0.01 < update.next_episode)
                    continue
                if (best === null || candidate.episode < best.episode - 0.01
                        || (Math.abs(candidate.episode - best.episode) < 0.01
                            && candidate.updated_at > best.updated_at))
                    best = candidate
            }

            var targetEpisode = update.next_episode
            var targetEpisodeId = update.next_episode_id || 0
            var targetLabel = "第 " + update.next_episode_number + " 集"
            var key = ""
            var position = 0
            var duration = 0
            var progress = 0
            var usingHistory = best !== null
            if (usingHistory) {
                targetEpisode = best.episode
                targetEpisodeId = best.episode_id || 0
                targetLabel = best.episode_label && best.episode_label.length > 0
                    ? best.episode_label : targetLabel
                key = best.key || ""
                position = best.position || 0
                duration = best.duration || 0
                progress = best.progress || 0
                seriesProgress = total > 0
                    ? Math.max(seriesProgress, clamp01((best.episode - 1) / total))
                    : seriesProgress
            }

            var unwatched = update.unwatched || 1
            if (usingHistory && best.episode > update.next_episode + 0.01)
                unwatched = Math.max(1, unwatched
                    - Math.round(best.episode - update.next_episode))
            if (latest !== null)
                activity = Math.max(activity, latest.updated_at || 0)

            // 已看集数取服务端与本地进度的较大值，避免刚播完没同步时数字倒退。
            var watchedNow = watched
            if (usingHistory)
                watchedNow = Math.max(watchedNow, Math.round(best.episode) - 1)
            var status = total > 0
                ? "已看 " + watchedNow + " / " + total + " 集"
                : "已看 " + watchedNow + " 集"
            // 最近 10 天有新集播出、收藏进度更新或本机播放，都算活跃，
            // 即使落后 3 集以上也留在待看；10 天没动静才算积压，移到「继续」。
            var activeRecently = reactivatedAt >= now - 10 * 86400
            var tight = unwatched <= 2 || activeRecently

            page.addTimelineEntry(timeline, update,
                                  update.upcoming_episode || 0,
                                  update.upcoming_episode_number || "",
                                  update.upcoming_airing_at || 0,
                                  update.upcoming_airdate || "",
                                  watchedNow, total, false, hidden, now)

            var badgeDate = dueWaiting
                ? page.isoDayAt(update.next_airing_at)
                : update.latest_airdate
            result.push({
                kind: update.kind === "continue" ? "continue" : "update",
                key: key,
                subject_id: update.subject_id,
                title: updateTitle(update),
                cover: update.cover || "",
                nsfw: update.nsfw === true,
                air_status: update.air_status || "",
                episode: targetEpisode,
                episode_id: targetEpisodeId,
                episode_label: targetLabel,
                position: position,
                duration: duration,
                progress: progress,
                series_progress: seriesProgress,
                ep_status: watchedNow,
                total_episodes: total,
                unwatched: unwatched,
                badge: page.updateBadge(badgeDate),
                badge_today: page.isToday(badgeDate),
                status_line: status,
                footer_line: duration > 0
                    ? progressFooter(position, duration) : "",
                bar_text: duration > 0
                    ? clockText(position) + " / " + clockText(duration) : "",
                play_label: targetEpisode > 0
                    ? "▶ 继续第 " + Math.round(targetEpisode) + " 集"
                    : "▶ 继续播放",
                wait_line: "",
                sort_time: activity,
                tight: tight,
                hidden: hidden
            })
        }

        var picked = {}
        var latestAt = {}
        for (var k = 0; k < history.length; k++) {
            var entry = history[k]
            if (entry.subject_id > 0 && entry.episode_type === 0
                    && (seenSubjects[entry.subject_id] === true
                        || completedSubjects[entry.subject_id] === true))
                continue
            var group = entry.subject_id > 0
                ? entry.subject_id + ":" + entry.episode_type
                : entry.key
            if (latestAt[group] === undefined
                    || entry.updated_at > latestAt[group])
                latestAt[group] = entry.updated_at
            var current = picked[group]
            if (current === undefined) {
                picked[group] = k
                continue
            }
            var previous = history[current]
            if (entry.updated_at > previous.updated_at)
                picked[group] = k
        }

        for (var m = 0; m < history.length; m++) {
            var chosen = history[m]
            if (chosen.subject_id > 0 && chosen.episode_type === 0
                    && (seenSubjects[chosen.subject_id] === true
                        || completedSubjects[chosen.subject_id] === true))
                continue
            var chosenGroup = chosen.subject_id > 0
                ? chosen.subject_id + ":" + chosen.episode_type
                : chosen.key
            if (picked[chosenGroup] !== m)
                continue
            if (page.isHiddenItem(chosen.subject_id || 0, chosen.updated_at || 0))
                continue
            var agoHistory = agoPhrase(chosen.updated_at)
            var footer = progressFooter(chosen.position || 0, chosen.duration || 0)
            if (footer.length === 0 && agoHistory.length > 0)
                footer = agoHistory + "播放"
            result.push({
                kind: "history",
                key: chosen.key,
                subject_id: chosen.subject_id || 0,
                title: historyTitle(chosen),
                cover: chosen.cover || "",
                nsfw: chosen.nsfw === true,
                episode: chosen.episode || 0,
                episode_id: chosen.episode_id || 0,
                episode_label: chosen.episode_label || "",
                position: chosen.position || 0,
                duration: chosen.duration || 0,
                progress: chosen.progress || 0,
                series_progress: 0,
                badge: "",
                status_line: chosen.episode_label && chosen.episode_label.length > 0
                    ? chosen.episode_label
                    : sourceLabel(chosen.source_kind),
                footer_line: footer,
                bar_text: chosen.duration > 0
                    ? clockText(chosen.position || 0) + " / "
                        + clockText(chosen.duration) : "",
                play_label: chosen.episode > 0
                    ? "▶ 继续第 " + Math.round(chosen.episode) + " 集"
                    : "▶ 继续播放",
                wait_line: "",
                sort_time: latestAt[chosenGroup] || chosen.updated_at || 0
            })
        }

        result.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
        })
        items = result
        timeline.sort(function (left, right) {
            return (left.timeline_sort || 0) - (right.timeline_sort || 0)
                || (left.subject_id || 0) - (right.subject_id || 0)
        })
        timelineItems = timeline

        // 「继续」补上待看没有出现的：落后太多的、冷掉的、以及被隐藏的。
        // 等更新里的番没有剩余集数，不重复列进来。
        var waitingIds = {}
        var pendingSubjects = {}
        for (var n = 0; n < result.length; n++) {
            var entry = result[n]
            if (entry.kind === "waiting") {
                waitingIds[entry.subject_id] = true
            } else if (entry.kind === "history" && entry.subject_id > 0) {
                pendingSubjects[entry.subject_id] = true
            } else if (entry.kind !== "history" && !entry.hidden
                    && entry.tight === true) {
                pendingSubjects[entry.subject_id] = true
            }
        }

        var continues = []
        var continueSeen = {}
        for (var p = 0; p < result.length; p++) {
            var moved = result[p]
            if (moved.kind !== "update" && moved.kind !== "continue")
                continue
            if (!moved.hidden && moved.tight === true)
                continue
            var movedId = moved.subject_id
            if (waitingIds[movedId] || pendingSubjects[movedId] || continueSeen[movedId])
                continue
            continueSeen[movedId] = true
            var movedTotal = moved.total_episodes || 0
            var movedWatched = Math.max(0, Math.round(moved.ep_status || 0))
            var movedEpisode = Math.round(moved.episode || 0)
            if (!(movedEpisode > 0) && movedTotal > movedWatched)
                movedEpisode = movedWatched + 1
            var movedEpisodeLabel = moved.episode_label || ""
            if (movedEpisodeLabel.length === 0 && movedEpisode > 0)
                movedEpisodeLabel = "第 " + movedEpisode + " 集"
            var movedPlayLabel = moved.play_label || ""
            if (movedPlayLabel.length === 0 && movedEpisode > 0)
                movedPlayLabel = "▶ 继续第 " + movedEpisode + " 集"
            continues.push({
                subject_id: movedId,
                title: moved.title,
                cover: moved.cover || "",
                nsfw: moved.nsfw === true,
                air_status: moved.air_status || "",
                key: moved.key || "",
                episode: movedEpisode,
                episode_id: moved.episode_id || 0,
                episode_label: movedEpisodeLabel,
                play_label: movedPlayLabel,
                ep_status: movedWatched,
                total_episodes: movedTotal,
                unwatched: moved.unwatched || 0,
                progress: moved.progress || 0,
                status_line: page.continueStatus(movedWatched, movedTotal),
                wait_line: "",
                sort_time: moved.sort_time || 0
            })
        }

        for (var q = 0; q < backlog.length; q++) {
            var stale = backlog[q]
            var staleId = stale.subject_id || 0
            var staleTotal = stale.eps || 0
            var staleWatched = Math.max(0, stale.ep_status || 0)
            if (staleTotal <= 0)
                continue
            if (staleWatched >= staleTotal) {
                if (!completedSeen[staleId]) {
                    completedSeen[staleId] = true
                    completed.push({
                        subject_id: staleId,
                        title: stale.title || stale.name_cn || stale.name || "",
                        cover: stale.cover || "",
                        nsfw: stale.nsfw === true,
                        ep_status: staleWatched,
                        total_episodes: staleTotal,
                        status_line: "已看 " + staleWatched + " / " + staleTotal
                            + " 集 · 已看完",
                        sort_time: page.timestampSeconds(stale.updated_at)
                    })
                }
                continue
            }
            if (waitingIds[staleId] || pendingSubjects[staleId] || continueSeen[staleId])
                continue
            continueSeen[staleId] = true
            var nextEpisode = Math.min(staleTotal, staleWatched + 1)
            continues.push({
                subject_id: staleId,
                title: stale.title || stale.name_cn || stale.name || "",
                cover: stale.cover || "",
                nsfw: stale.nsfw === true,
                air_status: stale.air_status || "",
                key: "",
                episode: nextEpisode,
                episode_id: 0,
                episode_label: "第 " + nextEpisode + " 集",
                play_label: "▶ 继续第 " + nextEpisode + " 集",
                ep_status: staleWatched,
                total_episodes: staleTotal,
                unwatched: staleTotal - staleWatched,
                progress: 0,
                status_line: page.continueStatus(staleWatched, staleTotal),
                wait_line: "",
                sort_time: page.timestampSeconds(stale.updated_at)
            })
        }

        continues.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
                || (left.subject_id || 0) - (right.subject_id || 0)
        })
        continueItems = continues
        completed.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
                || (left.subject_id || 0) - (right.subject_id || 0)
        })
        completedItems = completed
        page.syncDerivedViews(result, continues, completed)
        page.rebuildPending = false
        page.lastRebuildAt = Date.now()
        page.ensurePreviewSubject()
        page.scheduleAiringTimer()
    }

    function airdateSeconds(text) {
        if (!text)
            return 0
        var value = Date.parse(text + "T00:00:00")
        return isNaN(value) ? 0 : value / 1000
    }

    function timestampSeconds(text) {
        if (!text)
            return 0
        if (typeof text === "number")
            return text
        var value = Date.parse(text)
        return isNaN(value) ? 0 : value / 1000
    }

    function syncContinue() {
        var text = backend ? backend.continueJson : "[]"
        var hidden = backend ? (backend.homeHiddenJson || "[]") : "[]"
        if (text === lastContinueJson && hidden === lastHiddenJson)
            return
        lastContinueJson = text
        lastHiddenJson = hidden
        page.requestRebuild()
    }

    function requestRefresh(force) {
        if (!bangumi || !bangumi.loggedIn || !bangumi.sessionChecked)
            return
        var now = Date.now()
        if (!force && now - lastRefreshAt < 10 * 60 * 1000)
            return
        lastRefreshAt = now
        lastRefreshHistoryJson = backend ? backend.continueJson : "[]"
        bangumi.refreshOnDeck()
    }

    function syncBangumi() {
        if (!bangumi)
            return
        if (bangumi.loggedIn !== lastLoggedIn) {
            lastLoggedIn = bangumi.loggedIn
            lastRefreshAt = 0
            if (lastLoggedIn && active)
                requestRefresh(true)
        }
        var checked = bangumi.sessionChecked === true
        if (checked !== lastSessionChecked) {
            lastSessionChecked = checked
            if (checked && bangumi.loggedIn && active)
                requestRefresh(true)
        }
        var text = bangumi.onDeckJson || "[]"
        var backlogText = bangumi.backlogJson || "[]"
        if (text !== lastOnDeckJson || backlogText !== lastBacklogJson) {
            lastOnDeckJson = text
            lastBacklogJson = backlogText
            page.requestRebuild()
        }
        var notice = bangumi.collectionNotice || ""
        if (notice !== lastCollectionNotice) {
            lastCollectionNotice = notice
            if (notice.length > 0 && bangumi.movingSubjectId === 0)
                noticeTimer.restart()
            else if (notice.length === 0)
                noticeTimer.stop()
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            page.syncContinue()
        }
    }

    Connections {
        target: page.bangumi
        function onChanged() {
            page.syncBangumi()
        }
    }

    Component.onCompleted: {
        lastContinueJson = backend ? backend.continueJson : "[]"
        lastHiddenJson = backend ? (backend.homeHiddenJson || "[]") : "[]"
        lastOnDeckJson = bangumi ? (bangumi.onDeckJson || "[]") : "[]"
        lastBacklogJson = bangumi ? (bangumi.backlogJson || "[]") : "[]"
        lastSessionChecked = bangumi ? bangumi.sessionChecked === true : false
        lastLoggedIn = bangumi ? bangumi.loggedIn === true : false
        lastCollectionNotice = bangumi ? (bangumi.collectionNotice || "") : ""
        lastRefreshHistoryJson = backend ? backend.continueJson : "[]"
        page.requestRebuild()
        refreshCoverPalette()
        if (bangumi && bangumi.loggedIn)
            bangumi.ensureSession()
        requestRefresh(false)
    }

    onPreviewItemChanged: page.ensurePreviewSubject()
    onPreviewCoverSourceChanged: page.refreshCoverPalette()

    onActiveChanged: {
        if (!active) {
            airingTimer.stop()
            return
        }
        if (bangumi && bangumi.loggedIn)
            bangumi.ensureSession()
        if (page.rebuildPending || Date.now() - page.lastRebuildAt > 30000)
            page.requestRebuild()
        else
            scheduleAiringTimer()
        ensurePreviewSubject()
        refreshCoverPalette()
        var historyChanged = backend
            && backend.continueJson !== lastRefreshHistoryJson
        requestRefresh(historyChanged)
    }

    Connections {
        target: (typeof CoverPalette !== "undefined") ? CoverPalette : null
        function onSampled(url, primary, secondary, ok) {
            if (!page.active || url !== page.paletteCoverUrl)
                return
            page.palettePending = false
            if (ok) {
                page.coverPrimary = primary
                page.coverSecondary = secondary
                page.hasCoverColor = true
            } else {
                page.resetCoverPalette()
            }
        }
    }

    onWindowActiveChanged: {
        if (!active || !windowActive)
            return
        if (page.rebuildPending || Date.now() - page.lastRebuildAt > 30000)
            page.requestRebuild()
        else
            scheduleAiringTimer()
        requestRefresh(false)
    }

    // 一直开着首页时，只按最近的 airingAt 触发一次本地重算；重算后再排下一次。
    Timer {
        id: airingTimer
        repeat: false
        onTriggered: {
            if (!page.active || !page.windowActive)
                return
            page.requestRebuild()
            // 待看番的已播集还没补时，下一集信息只有重新取数才会前进。
            page.requestRefresh(true)
        }
    }

    Timer {
        id: noticeTimer
        interval: 3200
        onTriggered: {
            if (page.bangumi)
                page.bangumi.clearCollectionNotice()
        }
    }

    RowLayout {
        id: pageTitleRow
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.topMargin: theme.gapLg
        anchors.leftMargin: theme.gapLg
        anchors.rightMargin: theme.gapLg
        spacing: theme.gapMd

        Label {
            Layout.alignment: Qt.AlignVCenter
            text: "继续"
            color: theme.textPrimary
            font.pixelSize: theme.fontDisplay
            font.bold: true
        }

    }

    ColumnLayout {
        anchors.top: pageTitleRow.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.topMargin: theme.gapMd
        anchors.bottomMargin: theme.gapLg
        spacing: 0

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                anchors.leftMargin: page.theme.gapLg
                anchors.rightMargin: page.theme.gapLg
                theme: page.theme
                visible: !page.hasContent && !page.contentLoading
                title: bangumi && bangumi.loggedIn
                    ? "还没有在看的番剧" : "还没有观看记录"
                actionText: bangumi && !page.contentLoading
                    ? (bangumi.loggedIn ? "去探索" : "登录 Bangumi") : ""
                onAction: {
                    if (bangumi && bangumi.loggedIn)
                        page.exploreRequested()
                    else
                        page.loginRequested()
                }
            }

            Loader {
                id: continueSkeletonLoader
                anchors.fill: parent
                active: page.showSkeleton
                sourceComponent: continueSkeletonComponent
                onLoaded: {
                    item.width = Qt.binding(function () {
                        return continueSkeletonLoader.width
                    })
                    item.height = Qt.binding(function () {
                        return continueSkeletonLoader.height
                    })
                }
            }

            Flickable {
                id: contentFlick
                anchors.fill: parent
                visible: page.hasContent
                clip: true
                contentWidth: width
                contentHeight: homeColumn.height + theme.gapLg
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                Column {
                    id: homeColumn
                    x: theme.gapLg
                    width: parent.width - theme.gapLg * 2
                    spacing: theme.gapXl

                    HomeHero {
                        id: homeHero
                        width: homeColumn.width
                        visible: page.previewItem !== null
                        item: page.previewItem !== null ? page.previewItem : ({})
                        detail: page.previewSubject
                        theme: pageTheme
                        onPlayRequested: page.playItem(page.previewItem)
                        onDetailRequested: {
                            if (page.previewItem && page.previewItem.subject_id > 0)
                                page.openSubjectRequested(
                                    page.previewItem.subject_id)
                        }
                        onRemoveRequested: page.hideItem(page.previewItem)
                    }

                    HomePosterShelf {
                        width: homeColumn.width
                        visible: page.upNextItems.length > 0
                        items: page.upNextItems
                        selectedKey: page.activeSelectedKey
                        showRemove: true
                        theme: page.theme
                        onItemPlayRequested: function (item) {
                            page.playItem(item)
                        }
                        onItemOpenRequested: function (item) {
                            if (item && item.subject_id > 0)
                                page.openSubjectRequested(item.subject_id)
                        }
                        onItemRemoveRequested: function (item) {
                            page.removeShelfItem(item)
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.timelineItems.length > 0
                        spacing: 9

                        Text {
                            text: "追番日历"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontHomeHeading
                            font.bold: true
                        }

                        HomeTimeline {
                            width: parent.width
                            groups: page.timelineGroups
                            selectedKey: page.activeSelectedKey
                            theme: page.theme
                            onItemSelected: function (item) {
                                if (item && item.subject_id > 0)
                                    page.openSubjectRequested(item.subject_id)
                            }
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.continueItems.length > 0
                        spacing: 9

                        RowLayout {
                            width: parent.width
                            spacing: 8

                            Text {
                                text: "待看"
                                color: theme.textPrimary
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Item { Layout.fillWidth: true }

                            Text {
                                id: continueAll
                                text: "查看全部 ›"
                                color: theme.accentText
                                font.pixelSize: theme.fontHomeMeta
                                font.underline: continueAllMouse.containsMouse

                                MouseArea {
                                    id: continueAllMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: page.browseLibraryRequested()
                                }
                            }
                        }

                        HomePosterShelf {
                            width: parent.width
                            items: page.continueShelfItems
                            selectedKey: page.activeSelectedKey
                            theme: page.theme
                            onItemPlayRequested: function (item) {
                                page.playItem(item)
                            }
                            onItemOpenRequested: function (item) {
                                if (item && item.subject_id > 0)
                                    page.openSubjectRequested(item.subject_id)
                            }
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.completedItems.length > 0
                                 || page.localItems.length > 0
                        spacing: 2

                        HomeFoldRow {
                            width: parent.width
                            title: "已看完"
                            count: page.completedItems.length
                            expanded: page.completedExpanded
                            visible: page.completedItems.length > 0
                            theme: page.theme
                            onToggled: page.completedExpanded
                                = !page.completedExpanded
                        }

                        Column {
                            width: parent.width
                            visible: page.completedExpanded
                                     && page.completedItems.length > 0
                            spacing: 2

                            Repeater {
                                model: page.completedExpanded ? page.completedItems : []

                                delegate: HomeCompletedRow {
                                    width: homeColumn.width
                                    item: modelData
                                    theme: page.theme
                                    moving: page.bangumi
                                        ? page.bangumi.movingSubjectId
                                          === modelData.subject_id : false
                                    moveBusy: page.bangumi
                                        ? page.bangumi.movingSubjectId > 0 : false
                                    onOpenDetailRequested: page.openSubjectRequested(
                                        modelData.subject_id)
                                    onMoveRequested: {
                                        if (page.bangumi)
                                            page.bangumi.moveSubjectToWatched(
                                                modelData.subject_id)
                                    }
                                }
                            }
                        }

                        HomeFoldRow {
                            width: parent.width
                            title: "本机播放"
                            count: page.localItems.length
                            expanded: page.localExpanded
                            visible: page.localItems.length > 0
                            theme: page.theme
                            onToggled: page.localExpanded = !page.localExpanded
                        }

                        Column {
                            width: parent.width
                            visible: page.localExpanded
                                     && page.localItems.length > 0
                            spacing: 2

                            Repeater {
                                model: page.localExpanded ? page.localItems : []

                                delegate: HomeHistoryRow {
                                    width: homeColumn.width
                                    item: modelData
                                    theme: page.theme
                                    onPlayRequested: page.playItem(modelData)
                                    onRemoveRequested: {
                                        if (modelData.key
                                                && modelData.key.length > 0)
                                            page.removeHistoryRequested(modelData.key)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Component {
        id: continueSkeletonComponent

        ContinueSkeleton {
            theme: page.theme
        }
    }

    // 移至「看过」的成功 / 失败提示，几秒后自动消失。
    Rectangle {
        id: noticeToast
        readonly property string noticeText: page.bangumi
            ? (page.bangumi.collectionNotice || "") : ""

        visible: noticeText.length > 0
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: theme.gapLg
        implicitWidth: noticeLabel.implicitWidth + 32
        implicitHeight: noticeLabel.implicitHeight + 18
        radius: theme.radiusControl
        color: theme.surfaceRaised
        border.width: 1
        border.color: theme.accent
        z: 10

        Text {
            id: noticeLabel
            anchors.centerIn: parent
            text: noticeToast.noticeText
            color: theme.textPrimary
            font.pixelSize: theme.fontBody
        }
    }
}

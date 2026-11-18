import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 首页：一条主推卡 + 待看 / 等更新 / 继续 / 本机播放 四段。
// 所有展示文案（徽标、集数、相对时间）都在 rebuild() 里一次算好，
// 卡片组件只负责画，不再各自解析日期。
Item {
    id: page

    property var backend
    property var bangumi
    property var theme
    property bool active: false
    property var items: []
    property var continueItems: []
    property string lastContinueJson: ""
    property string lastOnDeckJson: ""
    property string lastBacklogJson: ""
    property string lastHiddenJson: ""
    property bool lastSessionChecked: false
    property bool lastLoggedIn: false
    property double lastRefreshAt: 0
    property string lastRefreshHistoryJson: ""
    signal resumeRequested(string key)
    signal removeHistoryRequested(string key)
    signal playEpisodeRequested(var item)
    signal openSubjectRequested(int id)
    signal loginRequested()
    signal browseLibraryRequested()

    // 待看只留活跃的：未看不超过 2 集，或最近 10 天在本机播放过。
    readonly property var pendingAll: {
        var list = []
        for (var i = 0; i < page.items.length; i++) {
            var item = page.items[i]
            if (item.kind === "waiting" || item.hidden)
                continue
            if (item.kind === "history") {
                if (item.subject_id > 0)
                    list.push(item)
                continue
            }
            if (item.tight === true)
                list.push(item)
        }
        return list
    }

    // 主推卡取待看里最近活动的一条；全是「等更新」时留空。
    readonly property var heroItem: {
        return page.pendingAll.length > 0 ? page.pendingAll[0] : null
    }

    readonly property var pendingItems: page.pendingAll.filter(function (item) {
        return item !== page.heroItem
    })

    // subject_id -> 隐藏时间（秒）。条目是否重新出现由 rebuild 比较时间决定。
    readonly property var hiddenMap: {
        var list = parseItems(backend ? (backend.homeHiddenJson || "[]") : "[]")
        var map = {}
        for (var i = 0; i < list.length; i++)
            map[list[i].subject_id] = list[i].hidden_at || 0
        return map
    }

    // 时间线按下一集日期升序；日期待定的条目排在最后。
    readonly property var waitingItems: {
        var list = page.items.filter(function (item) {
            return item.kind === "waiting"
        })
        list.sort(function (left, right) {
            return (left.day_sort || 0) - (right.day_sort || 0)
        })
        return list
    }

    readonly property var waitingGroups: {
        var groups = []
        var current = null
        for (var i = 0; i < page.waitingItems.length; i++) {
            var item = page.waitingItems[i]
            var key = item.day_key || ""
            if (current === null || current.key !== key) {
                current = { key: key, label: item.day_label || "", items: [] }
                groups.push(current)
            }
            current.items.push(item)
        }
        return groups
    }

    readonly property var localItems: page.items.filter(function (item) {
        return item.kind === "history" && !(item.subject_id > 0)
    })

    readonly property var continueVisibleItems: page.continueItems.slice(0, 12)

    readonly property string statsLine: {
        var pending = page.pendingAll.length
        var waiting = page.waitingItems.length
        var local = page.localItems.length
        var backlog = page.continueItems.length
        var parts = []
        if (pending > 0)
            parts.push("待看 " + pending + " 部")
        if (waiting > 0)
            parts.push("等更新 " + waiting + " 部")
        if (backlog > 0)
            parts.push("继续 " + backlog + " 部")
        if (local > 0)
            parts.push("本机 " + local + " 条")
        return parts.join(" · ")
    }

    // 依赖 active：每次切回首页重算当天日期。
    readonly property string dateTitle: {
        page.active
        var now = new Date()
        var names = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
        return (now.getMonth() + 1) + " 月 " + now.getDate() + " 日 · "
            + names[now.getDay()]
    }

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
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

    // 时间线的日期节点：今天 / 明天 / 周X，后面始终跟月/日，
    // 避免「下集周日」被读成「下周日」。
    function describeDay(airdate) {
        var diff = dayDiff(airdate)
        if (isNaN(diff))
            return { key: "none", label: "已播完", sort: 1e12 }
        var date = parseDay(airdate)
        var prefix = diff === 0 ? "今天" : (diff === 1 ? "明天" : weekdayName(airdate))
        return {
            key: airdate.slice(0, 10),
            label: prefix + " " + (date.getMonth() + 1) + "/" + date.getDate(),
            sort: date.getTime()
        }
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

    /// 继续列表把剩余集数并进副标题，多列时右侧不再单独占一列。
    function continueStatus(watched, total, remaining) {
        var text = total > 0
            ? "看到 " + watched + " / " + total + " 集"
            : "看到 " + watched + " 集"
        if (remaining > 0)
            text += " · 还有 " + remaining + " 集"
        return text
    }

    function playItem(item) {
        if (!item)
            return
        if (item.key && item.key.length > 0)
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
        var seenSubjects = {}
        var playbackBySubject = {}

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
            if (update.kind === "waiting") {
                var day = describeDay(update.next_airdate)
                result.push({
                    kind: "waiting",
                    key: "",
                    subject_id: update.subject_id,
                    title: updateTitle(update),
                    cover: update.cover || "",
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
                    day_key: day.key,
                    day_label: day.label,
                    day_sort: day.sort,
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
            status += unwatched > 0 ? " · 还有 " + unwatched + " 集" : " · 已追平"
            // 本机播放过但没标记已看，也算最近在播放，不按积压处理。
            var playedRecently = (playbackBySubject[update.subject_id] || 0)
                >= now - 10 * 86400
            // 落后 3 集以上且 10 天没动静的算积压，移到「继续」。
            var tight = unwatched <= 2 || playedRecently

            result.push({
                kind: update.kind === "continue" ? "continue" : "update",
                key: key,
                subject_id: update.subject_id,
                title: updateTitle(update),
                cover: update.cover || "",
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
                badge: updateBadge(update.latest_airdate),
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
            if (entry.subject_id > 0 && seenSubjects[entry.subject_id] === true
                    && entry.episode_type === 0)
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
            if (entry.episode < previous.episode - 0.01
                    || (Math.abs(entry.episode - previous.episode) < 0.01
                        && entry.updated_at > previous.updated_at))
                picked[group] = k
        }

        for (var m = 0; m < history.length; m++) {
            var chosen = history[m]
            if (chosen.subject_id > 0 && seenSubjects[chosen.subject_id] === true
                    && chosen.episode_type === 0)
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
            continues.push({
                subject_id: movedId,
                title: moved.title,
                cover: moved.cover || "",
                key: moved.key || "",
                episode: moved.episode || 0,
                episode_id: moved.episode_id || 0,
                episode_label: moved.episode_label || "",
                play_label: moved.play_label || "",
                ep_status: movedWatched,
                total_episodes: movedTotal,
                unwatched: moved.unwatched || 0,
                progress: moved.progress || 0,
                status_line: page.continueStatus(movedWatched, movedTotal,
                    moved.unwatched || 0),
                wait_line: "",
                sort_time: moved.sort_time || 0
            })
        }

        for (var q = 0; q < backlog.length; q++) {
            var stale = backlog[q]
            var staleId = stale.subject_id || 0
            var staleTotal = stale.eps || 0
            var staleWatched = Math.max(0, stale.ep_status || 0)
            if (staleTotal <= 0 || staleWatched >= staleTotal)
                continue
            if (waitingIds[staleId] || pendingSubjects[staleId] || continueSeen[staleId])
                continue
            continueSeen[staleId] = true
            continues.push({
                subject_id: staleId,
                title: stale.title || stale.name_cn || stale.name || "",
                cover: stale.cover || "",
                key: "",
                episode: 0,
                episode_id: 0,
                episode_label: "",
                play_label: "",
                ep_status: staleWatched,
                total_episodes: staleTotal,
                unwatched: staleTotal - staleWatched,
                progress: 0,
                status_line: page.continueStatus(staleWatched, staleTotal,
                    staleTotal - staleWatched),
                wait_line: "",
                sort_time: page.timestampSeconds(stale.updated_at)
            })
        }

        continues.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
                || (left.subject_id || 0) - (right.subject_id || 0)
        })
        continueItems = continues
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
        rebuild()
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
            rebuild()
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
        lastRefreshHistoryJson = backend ? backend.continueJson : "[]"
        rebuild()
        if (bangumi && bangumi.loggedIn)
            bangumi.ensureSession()
        requestRefresh(false)
    }

    onActiveChanged: {
        if (!active)
            return
        if (bangumi && bangumi.loggedIn)
            bangumi.ensureSession()
        var historyChanged = backend
            && backend.continueJson !== lastRefreshHistoryJson
        requestRefresh(historyChanged)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapSm

            ColumnLayout {
                spacing: 2

                Label {
                    text: page.dateTitle
                    color: theme.textPrimary
                    font.pixelSize: theme.fontDisplay
                    font.bold: true
                }

                Label {
                    text: page.items.length > 0
                        ? page.statsLine
                        : "正在追的更新与本机播放进度会汇总在这里"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                id: pendingChip
                readonly property int count: bangumi ? bangumi.pendingWatchCount : 0
                visible: count > 0
                Layout.preferredHeight: 22
                Layout.preferredWidth: pendingLabel.implicitWidth + theme.gapMd
                radius: 11
                color: theme.selected

                Label {
                    id: pendingLabel
                    anchors.centerIn: parent
                    text: pendingChip.count + " 条待同步"
                    color: page.theme.accent
                    font.pixelSize: theme.fontCaption
                }
            }

            Label {
                visible: bangumi && bangumi.onDeckError.length > 0
                text: "更新失败，显示上次内容"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }

            RefreshButton {
                visible: bangumi && bangumi.loggedIn
                theme: page.theme
                busy: bangumi ? bangumi.onDeckLoading : false
                enabled: bangumi && bangumi.loggedIn && !bangumi.onDeckLoading
                onClicked: page.requestRefresh(true)
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: page.items.length === 0 && page.continueItems.length === 0
                busy: bangumi && bangumi.restoring && !bangumi.loggedIn
                title: "还没有待看的番剧"
                detail: bangumi && bangumi.loggedIn
                    ? "在追的番更新后会出现在这里，本机播放过的条目也会按进度列出。"
                    : "登录 Bangumi 后，正在追的更新会出现在这里；本机播放记录仍会保留。"
                actionText: bangumi && !bangumi.loggedIn ? "登录 Bangumi" : ""
                onAction: page.loginRequested()
            }

            Flickable {
                anchors.fill: parent
                visible: page.items.length > 0 || page.continueItems.length > 0
                clip: true
                contentWidth: width
                contentHeight: homeColumn.height + theme.gapMd
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                Column {
                    id: homeColumn
                    width: parent.width - theme.gapLg
                    spacing: theme.gapXl

                    HomeHero {
                        width: homeColumn.width
                        visible: page.heroItem !== null
                        item: page.heroItem !== null ? page.heroItem : ({})
                        theme: page.theme
                        onPlayRequested: page.playItem(page.heroItem)
                        onDetailRequested: page.openSubjectRequested(page.heroItem.subject_id)
                        onRemoveRequested: page.hideItem(page.heroItem)
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.pendingItems.length > 0
                        spacing: theme.gapMd

                        Item {
                            width: parent.width
                            height: pendingTitle.implicitHeight

                            Label {
                                id: pendingTitle
                                text: "待看"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontSectionLarge
                                font.bold: true
                            }

                            Label {
                                anchors.left: pendingTitle.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: pendingTitle.verticalCenter
                                text: "有更新或补看中的番"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }
                        }

                        FluidFlow {
                            id: pendingGrid
                            width: parent.width
                            minItemWidth: 320
                            spacing: theme.gapMd

                            Repeater {
                                model: page.pendingItems

                                delegate: ContinueCard {
                                    width: pendingGrid.itemWidth
                                    item: modelData
                                    theme: page.theme
                                    onPlayRequested: page.playItem(modelData)
                                    onOpenDetailRequested: page.openSubjectRequested(modelData.subject_id)
                                    onRemoveRequested: page.hideItem(modelData)
                                }
                            }
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.waitingItems.length > 0
                        spacing: theme.gapSm

                        Item {
                            width: parent.width
                            height: waitingTitle.implicitHeight

                            Label {
                                id: waitingTitle
                                text: "等更新"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontSectionLarge
                                font.bold: true
                            }

                            Label {
                                anchors.left: waitingTitle.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: waitingTitle.verticalCenter
                                text: "已追平，等下一集"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: 0

                            Repeater {
                                model: page.waitingGroups

                                delegate: Item {
                                    id: dayGroup
                                    width: homeColumn.width
                                    height: groupColumn.height + theme.gapSm

                                    // 竖轴：只在还有下一组时向下延伸，
                                    // 最后一组收尾，不画悬空的线。
                                    Rectangle {
                                        x: 4
                                        y: 14
                                        width: 2
                                        height: Math.max(0, dayGroup.height - 14)
                                        radius: 1
                                        color: page.theme.hairline
                                        visible: index < page.waitingGroups.length - 1
                                    }

                                    Rectangle {
                                        x: 0
                                        y: 4
                                        width: 10
                                        height: 10
                                        radius: 5
                                        color: modelData.label.indexOf("今天") === 0
                                            ? page.theme.accent : page.theme.textMuted
                                    }

                                    Column {
                                        id: groupColumn
                                        x: theme.gapXl
                                        width: parent.width - x
                                        spacing: theme.gapXs

                                        Label {
                                            text: modelData.label
                                            color: page.theme.textPrimary
                                            font.pixelSize: theme.fontBody
                                            font.bold: true
                                        }

                                        Repeater {
                                            model: modelData.items

                                            delegate: HomeWaitingRow {
                                                width: groupColumn.width
                                                item: modelData
                                                theme: page.theme
                                                onOpenRequested: page.openSubjectRequested(modelData.subject_id)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.continueItems.length > 0
                        spacing: theme.gapSm

                        Item {
                            width: parent.width
                            height: continueTitle.implicitHeight

                            Label {
                                id: continueTitle
                                text: "继续"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontSectionLarge
                                font.bold: true
                            }

                            Label {
                                anchors.left: continueTitle.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: continueTitle.verticalCenter
                                text: "在看里还没补完的"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }
                        }

                        FluidFlow {
                            id: continueGrid
                            width: parent.width
                            minItemWidth: 320
                            spacing: theme.gapMd

                            Repeater {
                                model: page.continueVisibleItems

                                delegate: HomeContinueCard {
                                    width: continueGrid.itemWidth
                                    item: modelData
                                    theme: page.theme
                                    onPlayRequested: page.playItem(modelData)
                                    onOpenDetailRequested: page.openSubjectRequested(modelData.subject_id)
                                }
                            }
                        }

                        RowLayout {
                            width: parent.width
                            visible: page.continueItems.length > 12

                            Item { Layout.fillWidth: true }

                            KFlatButton {
                                theme: page.theme
                                text: "查看全部 " + page.continueItems.length + " 部"
                                onClicked: page.browseLibraryRequested()
                            }
                        }
                    }

                    Column {
                        width: homeColumn.width
                        visible: page.localItems.length > 0
                        spacing: theme.gapSm

                        Item {
                            width: parent.width
                            height: localTitle.implicitHeight

                            Label {
                                id: localTitle
                                text: "本机播放"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontSectionLarge
                                font.bold: true
                            }

                            Label {
                                anchors.left: localTitle.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: localTitle.verticalCenter
                                text: "本地视频、磁力与秒传记录"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }
                        }

                        Repeater {
                            model: page.localItems

                            delegate: HomeHistoryRow {
                                width: homeColumn.width
                                item: modelData
                                theme: page.theme
                                onPlayRequested: page.playItem(modelData)
                                onRemoveRequested: {
                                    if (modelData.key && modelData.key.length > 0)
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

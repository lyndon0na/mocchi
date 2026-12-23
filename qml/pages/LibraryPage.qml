import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 继续：一条主推卡 + 待看 / 等更新 / 继续 / 已看完 / 本机播放 五段。
// 所有展示文案（徽标、集数、相对时间）都在 rebuild() 里一次算好，
// 卡片组件只负责画，不再各自解析日期。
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
    property string lastContinueJson: ""
    property string lastOnDeckJson: ""
    property string lastBacklogJson: ""
    property string lastHiddenJson: ""
    property string lastCollectionNotice: ""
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

    // 首页铺满主区域；宽屏优先增加列数和可见条数，不放大字号 / 封面。
    readonly property real homeContentWidth: Math.max(0,
        page.width - theme.gapLg * 2)

    // 待看只留活跃的：未看不超过 2 集，或最近 10 天有动静。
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

    // 待看网格按列宽自然换行，活跃条目全部显示，不再只排一行。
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

    // 时间轴由 rebuild 生成：已追平番显示下一集，待看番显示再下一集。
    readonly property var waitingGroups: {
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

    readonly property var localItems: page.items.filter(function (item) {
        return item.kind === "history" && !(item.subject_id > 0)
    })

    readonly property int continueLimit: page.homeContentWidth >= 2100 ? 24
        : page.homeContentWidth >= 1800 ? 20
        : page.homeContentWidth >= 1500 ? 15
        : page.homeContentWidth >= 1200 ? 12 : 8

    readonly property var continueVisibleItems: page.continueItems.slice(
        0, page.continueLimit)

    readonly property int waitingRows: {
        var rows = 0
        for (var i = 0; i < page.waitingGroups.length; i++)
            rows = Math.max(rows, page.waitingGroups[i].items.length)
        return Math.max(1, rows)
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
        list.push({
            kind: "timeline",
            subject_id: update.subject_id,
            title: page.updateTitle(update),
            cover: update.cover || "",
            nsfw: update.nsfw === true,
            episode: episode,
            timeline_airing_at: epoch || 0,
            timeline_airdate: airdate || "",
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
            status += unwatched > 0 ? " · 还有 " + unwatched + " 集" : " · 已追平"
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
            if (entry.episode < previous.episode - 0.01
                    || (Math.abs(entry.episode - previous.episode) < 0.01
                        && entry.updated_at > previous.updated_at))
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
            continues.push({
                subject_id: movedId,
                title: moved.title,
                cover: moved.cover || "",
                nsfw: moved.nsfw === true,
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
            continues.push({
                subject_id: staleId,
                title: stale.title || stale.name_cn || stale.name || "",
                cover: stale.cover || "",
                nsfw: stale.nsfw === true,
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
        completed.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
                || (left.subject_id || 0) - (right.subject_id || 0)
        })
        completedItems = completed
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
        rebuild()
        scheduleAiringTimer()
        var historyChanged = backend
            && backend.continueJson !== lastRefreshHistoryJson
        requestRefresh(historyChanged)
    }

    onWindowActiveChanged: {
        if (!active || !windowActive)
            return
        rebuild()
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
            page.rebuild()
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

        Item { Layout.fillWidth: true }
    }

    ColumnLayout {
        anchors.top: pageTitleRow.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.topMargin: theme.gapMd
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                anchors.leftMargin: theme.gapLg
                anchors.rightMargin: theme.gapLg
                theme: page.theme
                visible: page.items.length === 0 && page.continueItems.length === 0
                         && page.completedItems.length === 0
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
                         || page.completedItems.length > 0
                clip: true
                contentWidth: width
                contentHeight: homeColumn.height + theme.gapMd
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                Column {
                    id: homeColumn
                    x: theme.gapLg
                    width: parent.width - theme.gapLg * 2
                    spacing: theme.gapSection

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
                        spacing: theme.gapCard

                        Item {
                            width: parent.width
                            height: pendingTitle.implicitHeight

                            Label {
                                id: pendingTitle
                                text: "待看"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Rectangle {
                                id: pendingCount
                                anchors.left: pendingTitle.right
                                anchors.leftMargin: 8
                                anchors.verticalCenter: pendingTitle.verticalCenter
                                implicitWidth: pendingCountText.implicitWidth + 14
                                implicitHeight: 18
                                radius: 9
                                color: theme.chipSurface

                                Text {
                                    id: pendingCountText
                                    anchors.centerIn: parent
                                    text: page.pendingAll.length
                                    color: theme.chipText
                                    font.pixelSize: 11
                                }
                            }

                            Label {
                                anchors.left: pendingCount.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: pendingTitle.verticalCenter
                                text: "有更新或补看中的番"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontHomeMeta
                            }
                        }

                        FluidFlow {
                            id: pendingGrid
                            width: parent.width
                            minItemWidth: 280
                            maxColumns: 5
                            spacing: theme.gapCard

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
                        visible: page.timelineItems.length > 0
                        spacing: theme.gapSm

                        Item {
                            width: parent.width
                            height: waitingTitle.implicitHeight

                            Label {
                                id: waitingTitle
                                text: "等更新"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Rectangle {
                                id: waitingCount
                                anchors.left: waitingTitle.right
                                anchors.leftMargin: 8
                                anchors.verticalCenter: waitingTitle.verticalCenter
                                implicitWidth: waitingCountText.implicitWidth + 14
                                implicitHeight: 18
                                radius: 9
                                color: theme.chipSurface

                                Text {
                                    id: waitingCountText
                                    anchors.centerIn: parent
                                    text: page.timelineItems.length
                                    color: theme.chipText
                                    font.pixelSize: 11
                                }
                            }

                            Label {
                                anchors.left: waitingCount.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: waitingTitle.verticalCenter
                                text: "含待看番的下一集"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontHomeMeta
                            }
                        }

                        // 横向日期轴：列宽 300，同一天的番在节点下纵向叠加。
                        // Flickable 负责拖拽，Shift+滚轮映射成横向滚动。
                        Flickable {
                            id: waitingTimeline
                            width: parent.width
                            height: 24 + 14 + page.waitingRows * 56
                                + Math.max(0, page.waitingRows - 1) * 2 + 6
                            contentWidth: Math.max(width,
                                page.waitingGroups.length * 340)
                            contentHeight: height
                            clip: true
                            flickableDirection: Flickable.HorizontalFlick
                            boundsBehavior: Flickable.StopAtBounds

                            WheelHandler {
                                acceptedModifiers: Qt.ShiftModifier
                                onWheel: function (event) {
                                    var limit = Math.max(0,
                                        waitingTimeline.contentWidth
                                            - waitingTimeline.width)
                                    waitingTimeline.contentX = Math.max(0,
                                        Math.min(limit,
                                            waitingTimeline.contentX
                                                - event.angleDelta.y))
                                    event.accepted = true
                                }
                            }

                            Item {
                                width: waitingTimeline.contentWidth
                                height: waitingTimeline.height

                                Rectangle {
                                    x: 0
                                    y: 24
                                    width: parent.width
                                    height: 1
                                    color: page.theme.hairline
                                }

                                Row {
                                    width: parent.width
                                    height: parent.height
                                    spacing: 0

                                    Repeater {
                                        model: page.waitingGroups

                                        delegate: Item {
                                            id: dayColumn
                                            width: 340
                                            height: waitingTimeline.height

                                            Rectangle {
                                                id: node
                                                x: 0
                                                y: 20
                                                width: 9
                                                height: 9
                                                radius: 4.5
                                                color: modelData.isToday
                                                    ? page.theme.accent
                                                    : page.theme.surfaceRaised
                                                border.width: 1.5
                                                border.color: modelData.isToday
                                                    ? page.theme.accent
                                                    : Qt.rgba(page.theme.accent.r,
                                                               page.theme.accent.g,
                                                               page.theme.accent.b, 0.45)
                                            }

                                            Text {
                                                x: 16
                                                y: 0
                                                width: parent.width - 34
                                                text: modelData.label
                                                color: modelData.isToday
                                                    ? page.theme.accentText
                                                    : page.theme.textMuted
                                                font.pixelSize: page.theme.fontHomeMeta
                                                font.bold: modelData.isToday
                                                elide: Text.ElideRight
                                            }

                                            Column {
                                                x: 0
                                                y: 38
                                                width: parent.width - 18
                                                spacing: 2

                                                Repeater {
                                                    model: modelData.items

                                                    delegate: HomeWaitingRow {
                                                        width: dayColumn.width - 18
                                                        item: modelData
                                                        theme: page.theme
                                                        onOpenRequested: page.openSubjectRequested(
                                                            modelData.subject_id)
                                                    }
                                                }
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
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Rectangle {
                                id: continueCount
                                anchors.left: continueTitle.right
                                anchors.leftMargin: 8
                                anchors.verticalCenter: continueTitle.verticalCenter
                                implicitWidth: continueCountText.implicitWidth + 14
                                implicitHeight: 18
                                radius: 9
                                color: theme.chipSurface

                                Text {
                                    id: continueCountText
                                    anchors.centerIn: parent
                                    text: page.continueItems.length
                                    color: theme.chipText
                                    font.pixelSize: 11
                                }
                            }

                            Label {
                                anchors.left: continueCount.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: continueTitle.verticalCenter
                                text: "在看里还没补完的"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontHomeMeta
                            }

                            Text {
                                id: continueAll
                                anchors.right: parent.right
                                anchors.verticalCenter: continueTitle.verticalCenter
                                text: "查看全部 " + page.continueItems.length + " 部 ›"
                                color: page.theme.accentText
                                font.pixelSize: theme.fontHomeMeta

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: page.browseLibraryRequested()
                                }
                            }
                        }

                        FluidFlow {
                            id: continueGrid
                            width: parent.width
                            minItemWidth: 280
                            maxColumns: 12
                            spacing: theme.gapCard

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

                    }

                    Column {
                        width: homeColumn.width
                        visible: page.completedItems.length > 0
                        spacing: theme.gapSm

                        Item {
                            width: parent.width
                            height: completedTitle.implicitHeight

                            Label {
                                id: completedTitle
                                text: "已看完"
                                color: page.theme.textPrimary
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Rectangle {
                                id: completedCount
                                anchors.left: completedTitle.right
                                anchors.leftMargin: 8
                                anchors.verticalCenter: completedTitle.verticalCenter
                                implicitWidth: completedCountText.implicitWidth + 14
                                implicitHeight: 18
                                radius: 9
                                color: theme.chipSurface

                                Text {
                                    id: completedCountText
                                    anchors.centerIn: parent
                                    text: page.completedItems.length
                                    color: theme.chipText
                                    font.pixelSize: 11
                                }
                            }

                            Label {
                                anchors.left: completedCount.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: completedTitle.verticalCenter
                                text: "全部看完，可移至「看过」"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontHomeMeta
                            }
                        }

                        FluidFlow {
                            id: completedGrid
                            width: parent.width
                            minItemWidth: 280
                            maxColumns: 5
                            spacing: theme.gapCard

                            Repeater {
                                model: page.completedItems

                                delegate: HomeCompletedCard {
                                    width: completedGrid.itemWidth
                                    item: modelData
                                    theme: page.theme
                                    moving: bangumi ? bangumi.movingSubjectId
                                        === modelData.subject_id : false
                                    moveBusy: bangumi ? bangumi.movingSubjectId > 0 : false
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
                                font.pixelSize: theme.fontHomeHeading
                                font.bold: true
                            }

                            Label {
                                anchors.left: localTitle.right
                                anchors.leftMargin: theme.gapSm
                                anchors.verticalCenter: localTitle.verticalCenter
                                text: "本地视频、磁力与秒传记录"
                                color: page.theme.textMuted
                                font.pixelSize: theme.fontHomeMeta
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
            color: page.theme.textPrimary
            font.pixelSize: page.theme.fontBody
        }
    }
}

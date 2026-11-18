import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var backend
    property var bangumi
    property var theme
    property bool active: false
    property var items: []
    property string lastContinueJson: ""
    property string lastOnDeckJson: ""
    property bool lastSessionChecked: false
    property bool lastLoggedIn: false
    property double lastRefreshAt: 0
    property string lastRefreshHistoryJson: ""
    signal resumeRequested(string key)
    signal removeHistoryRequested(string key)
    signal playEpisodeRequested(var item)
    signal openSubjectRequested(int id)
    signal loginRequested()

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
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
        var value = Date.parse(text)
        return isNaN(value) ? 0 : value / 1000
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

    function rebuild() {
        var updates = parseItems(lastOnDeckJson)
        var history = parseItems(lastContinueJson)
        var result = []
        var updateSubjects = {}

        for (var i = 0; i < updates.length; i++) {
            var update = updates[i]
            if (updateSubjects[update.subject_id] === true)
                continue
            updateSubjects[update.subject_id] = true
            // 已追平、等下一集：不占待看位，也压住本机残留的旧进度卡。
            if (update.kind === "waiting")
                continue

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
            }

            var unwatched = update.unwatched || 1
            if (usingHistory && best.episode > update.next_episode + 0.01)
                unwatched = Math.max(1, unwatched
                    - Math.round(best.episode - update.next_episode))
            var activity = airdateSeconds(update.latest_airdate)
            if (latest !== null)
                activity = Math.max(activity, latest.updated_at || 0)
            activity = Math.max(activity, timestampSeconds(update.updated_at))

            result.push({
                kind: update.kind === "continue" ? "continue" : "update",
                key: key,
                subject_id: update.subject_id,
                title: updateTitle(update),
                name: update.name || "",
                name_cn: update.name_cn || "",
                cover: update.cover || "",
                episode: targetEpisode,
                episode_id: targetEpisodeId,
                episode_label: targetLabel,
                latest_aired_number: update.latest_aired_number || "",
                next_episode: update.next_episode,
                next_episode_id: update.next_episode_id || 0,
                unwatched: unwatched,
                position: position,
                duration: duration,
                progress: progress,
                sort_time: activity
            })
        }

        var picked = {}
        var latestAt = {}
        for (var k = 0; k < history.length; k++) {
            var entry = history[k]
            if (entry.subject_id > 0 && updateSubjects[entry.subject_id] === true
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
            if (chosen.subject_id > 0 && updateSubjects[chosen.subject_id] === true
                    && chosen.episode_type === 0)
                continue
            var chosenGroup = chosen.subject_id > 0
                ? chosen.subject_id + ":" + chosen.episode_type
                : chosen.key
            if (picked[chosenGroup] !== m)
                continue
            result.push({
                kind: "history",
                key: chosen.key,
                subject_id: chosen.subject_id || 0,
                title: historyTitle(chosen),
                name: "",
                name_cn: "",
                cover: chosen.cover || "",
                episode: chosen.episode || 0,
                episode_id: chosen.episode_id || 0,
                episode_label: chosen.episode_label || "",
                latest_aired_number: "",
                next_episode: 0,
                next_episode_id: 0,
                unwatched: 0,
                position: chosen.position || 0,
                duration: chosen.duration || 0,
                progress: chosen.progress || 0,
                sort_time: latestAt[chosenGroup] || chosen.updated_at || 0
            })
        }

        result.sort(function (left, right) {
            return (right.sort_time || 0) - (left.sort_time || 0)
        })
        items = result
    }

    function syncContinue() {
        var text = backend ? backend.continueJson : "[]"
        if (text === lastContinueJson)
            return
        lastContinueJson = text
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
        if (text !== lastOnDeckJson) {
            lastOnDeckJson = text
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
        lastOnDeckJson = bangumi ? (bangumi.onDeckJson || "[]") : "[]"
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
                    text: "待看"
                    color: theme.textPrimary
                    font.pixelSize: theme.fontDisplay
                    font.bold: true
                }

                Label {
                    text: "正在追的更新与本机进度，按最近活动排序；点卡片看详情"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }
            }

            Item { Layout.fillWidth: true }

            Label {
                visible: bangumi && bangumi.onDeckError.length > 0
                text: "更新失败，显示上次内容"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }

            Label {
                visible: page.items.length > 0
                text: page.items.length + " 项"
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
                visible: page.items.length === 0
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
                visible: page.items.length > 0
                clip: true
                contentWidth: width
                contentHeight: continueGrid.height
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                FluidFlow {
                    id: continueGrid
                    width: parent.width - theme.gapLg
                    minItemWidth: 320
                    spacing: theme.gapMd

                    Repeater {
                        model: page.items

                        delegate: ContinueCard {
                            width: continueGrid.itemWidth
                            item: modelData
                            theme: page.theme
                            onPlayRequested: {
                                if (modelData.key && modelData.key.length > 0)
                                    page.resumeRequested(modelData.key)
                                else
                                    page.playEpisodeRequested(modelData)
                            }
                            onOpenDetailRequested: page.openSubjectRequested(modelData.subject_id)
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

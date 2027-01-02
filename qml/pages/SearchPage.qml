import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var backend
    property var theme
    property bool active: false
    property bool windowActive: true
    property var items: []
    property var browseItems: []
    property var history: []
    property var feed: ({ recent: [], seasonTop: [], recentFinished: [] })
    property string lastSearchJson: ""
    property string lastHistoryJson: ""
    property string lastExploreJson: ""
    property string lastBrowseJson: ""
    property bool searchMode: false
    property bool browseMode: false
    property bool filtersOpen: false
    /// 从「最近完结」进入的筛选结果整组都已完结，不再叠放送状态角标。
    property bool hideResultAirStatus: false

    property string filterRegion: ""
    property string filterKind: ""
    property string filterTag: ""
    property int filterYearFrom: 0
    property int filterYearTo: 0
    property int filterSeason: 0
    property string browseSort: "heat"
    property bool browsePending: false
    property bool lastShowNsfw: true
    property var feedLoaded: ({})
    property var feedPending: ({})
    property var feedRequestedAt: ({})
    property var feedSectionRefs: ({})
    property bool feedScanForce: false
    property bool initialized: false
    property bool activationScheduled: false

    signal openSubject(int id)

    readonly property var sortOptions: [
        { value: "match", label: "匹配" },
        { value: "heat", label: "热度" },
        { value: "score", label: "评分" },
        { value: "rank", label: "排名" }
    ]

    readonly property var browseSortOptions: [
        { value: "heat", label: "热度" },
        { value: "score", label: "评分" },
        { value: "rank", label: "排名" }
    ]

    readonly property var presetOptions: [
        { key: "season", label: "本季新番" },
        { key: "movies", label: "高分剧场版" },
        { key: "classic", label: "经典神作" }
    ]

    readonly property var feedSections: [
        { key: "recent", title: "近期注目", action: "" },
        { key: "seasonTop", title: "本季高分", action: "seasonTop" },
        { key: "recentFinished", title: "最近完结", action: "recentFinished" }
    ]

    readonly property var regionOptions: [
        { value: "", label: "全部地区" },
        { value: "日本", label: "日本" },
        { value: "中国", label: "中国" },
        { value: "欧美", label: "欧美" },
        { value: "韩国", label: "韩国" }
    ]

    readonly property var kindOptions: [
        { value: "", label: "全部类型" },
        { value: "TV", label: "TV" },
        { value: "剧场版", label: "剧场版" },
        { value: "OVA", label: "OVA" },
        { value: "WEB", label: "WEB" }
    ]

    readonly property var genreOptions: [
        { value: "", label: "全部题材" },
        { value: "科幻", label: "科幻" },
        { value: "奇幻", label: "奇幻" },
        { value: "恋爱", label: "恋爱" },
        { value: "日常", label: "日常" },
        { value: "悬疑", label: "悬疑" },
        { value: "热血", label: "热血" },
        { value: "搞笑", label: "搞笑" },
        { value: "治愈", label: "治愈" },
        { value: "机战", label: "机战" },
        { value: "校园", label: "校园" },
        { value: "冒险", label: "冒险" },
        { value: "战斗", label: "战斗" },
        { value: "百合", label: "百合" }
    ]

    readonly property var seasonOptions: [
        { value: 0, label: "全部季度" },
        { value: 1, label: "1 月" },
        { value: 2, label: "4 月" },
        { value: 3, label: "7 月" },
        { value: 4, label: "10 月" }
    ]

    readonly property var yearOptions: {
        var current = new Date().getFullYear()
        var options = [{ label: "全部时间", from: 0, to: 0 }]
        var oldest = Math.min(2010, current)
        for (var year = current + 1; year >= oldest; year--) {
            options.push({ label: year + " 年", from: year, to: year })
        }
        options.push({ label: "2000 年代", from: 2000, to: 2009 })
        options.push({ label: "2000 年以前", from: 1900, to: 1999 })
        return options
    }

    readonly property bool showingResults: searchMode || browseMode
    readonly property var resultItems: searchMode ? items : browseItems
    readonly property int resultTotal: searchMode ? bangumi.searchTotal : bangumi.browseTotal
    readonly property bool resultBusy: searchMode ? bangumi.searchBusy
        : (bangumi.browseBusy || browsePending)
    readonly property bool resultHasMore: searchMode ? bangumi.searchHasMore : bangumi.browseHasMore
    readonly property bool singleYearSelected: filterYearFrom > 0
        && filterYearFrom === filterYearTo
    readonly property real feedGridWidth: Math.max(0, page.width - page.theme.gapLg)
    readonly property int feedColumns: Math.max(1, Math.floor(
        (feedGridWidth + page.theme.gapLg) / (190 + page.theme.gapLg)))
    readonly property real feedItemWidth: feedColumns > 0
        ? Math.max(0, (feedGridWidth - page.theme.gapLg * (feedColumns - 1))
            / feedColumns - 0.01)
        : feedGridWidth
    readonly property real feedRowHeight: Math.max(1,
        feedItemWidth * 1.42
        + page.theme.gapSm * 2
        + Math.ceil(page.theme.fontBody * 2.4)
        + page.theme.fontMeta
        + page.theme.gapLg)
    readonly property int feedVisibleRows: Math.max(1, Math.ceil(
        feedFlick.height / feedRowHeight))
    readonly property int feedSectionLimit: Math.min(24,
        Math.max(1, feedColumns * feedVisibleRows))

    readonly property int activeFilterCount: {
        var count = 0
        if (page.filterRegion.length > 0)
            count++
        if (page.filterKind.length > 0)
            count++
        if (page.filterTag.length > 0)
            count++
        if (page.filterYearFrom > 0)
            count++
        if (page.filterSeason > 0)
            count++
        return count
    }

    readonly property string filterSummary: {
        var parts = []
        if (page.filterRegion.length > 0)
            parts.push(page.filterRegion)
        if (page.filterKind.length > 0)
            parts.push(page.filterKind)
        if (page.filterTag.length > 0)
            parts.push(page.filterTag)
        if (page.filterYearFrom > 0) {
            var date = page.filterYearFrom === page.filterYearTo
                ? page.filterYearFrom + " 年"
                : page.filterYearFrom + "–" + page.filterYearTo + " 年"
            if (page.filterSeason > 0)
                date += " " + page.seasonLabel(page.filterSeason)
            parts.push(date)
        }
        return parts.join(" · ")
    }

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function parseFeed(text) {
        var empty = { recent: [], seasonTop: [], recentFinished: [] }
        try {
            var value = JSON.parse(text || "{}")
            if (!value || typeof value !== "object")
                return empty
            return {
                recent: Array.isArray(value.recent) ? value.recent : [],
                seasonTop: Array.isArray(value.seasonTop) ? value.seasonTop : [],
                recentFinished: Array.isArray(value.recentFinished)
                    ? value.recentFinished : []
            }
        } catch (error) {
            return empty
        }
    }

    function feedSectionItems(key) {
        var value = page.feed ? page.feed[key] : null
        return Array.isArray(value) ? value : []
    }

    function feedSectionVisibleItems(key) {
        return page.feedSectionItems(key).slice(0, page.feedSectionLimit)
    }

    function feedSectionLoaded(key) {
        return page.feedSectionItems(key).length > 0 || page.feedLoaded[key] === true
    }

    function feedAllLoaded() {
        for (var i = 0; i < page.feedSections.length; i++) {
            if (!page.feedSectionLoaded(page.feedSections[i].key))
                return false
        }
        return true
    }

    function feedEmptyState() {
        return page.feedTotal() === 0 && page.feedAllLoaded()
    }

    function feedExploreVisible() {
        return page.active && page.windowActive && !!page.bangumi
            && !page.searchMode && !page.browseMode
    }

    function feedVisibleKeys() {
        var keys = []
        if (!page.feedExploreVisible())
            return keys
        var top = feedFlick.contentY
        var bottom = top + feedFlick.height
        for (var i = 0; i < page.feedSections.length; i++) {
            var key = page.feedSections[i].key
            var item = page.feedSectionRefs[key]
            if (!item || !item.visible || item.height <= 0)
                continue
            if (item.y < bottom && item.y + item.height > top)
                keys.push(key)
        }
        if (keys.length === 0 && page.feedTotal() === 0)
            keys.push("recent")
        return keys
    }

    function cloneFeedMap(source) {
        var copy = {}
        for (var key in source)
            copy[key] = source[key]
        return copy
    }

    function scheduleFeedScan(force) {
        if (!page.feedExploreVisible())
            return
        if (force)
            page.feedScanForce = true
        if (!feedScanTimer.running)
            feedScanTimer.start()
    }

    function requestVisibleFeed(force) {
        if (!page.feedExploreVisible())
            return
        var keys = page.feedVisibleKeys()
        if (keys.length === 0)
            return
        var now = Date.now()
        var due = []
        for (var i = 0; i < keys.length; i++) {
            var key = keys[i]
            if (force || now - (page.feedRequestedAt[key] || 0) >= 10 * 60 * 1000)
                due.push(key)
        }
        if (due.length === 0)
            return
        var requested = page.cloneFeedMap(page.feedRequestedAt)
        var pending = page.cloneFeedMap(page.feedPending)
        for (var j = 0; j < due.length; j++) {
            requested[due[j]] = now
            pending[due[j]] = true
        }
        page.feedRequestedAt = requested
        page.feedPending = pending
        page.bangumi.explore(due.join(","))
    }

    function completeFeedRequests() {
        if (Object.keys(page.feedPending).length === 0)
            return false
        var loaded = page.cloneFeedMap(page.feedLoaded)
        for (var key in page.feedPending)
            loaded[key] = true
        page.feedLoaded = loaded
        page.feedPending = {}
        return true
    }

    function resetFeedRequests() {
        page.feedRequestedAt = ({})
        page.feedPending = ({})
        var loaded = ({})
        for (var i = 0; i < page.feedSections.length; i++) {
            var key = page.feedSections[i].key
            if (page.feedSectionItems(key).length > 0)
                loaded[key] = true
        }
        page.feedLoaded = loaded
    }

    function feedTotal() {
        return page.feedSectionItems("recent").length
            + page.feedSectionItems("seasonTop").length
            + page.feedSectionItems("recentFinished").length
    }

    function seasonLabel(season) {
        for (var i = 0; i < seasonOptions.length; i++) {
            if (seasonOptions[i].value === season)
                return seasonOptions[i].label
        }
        return ""
    }

    function doSearch(remember) {
        var keyword = field.text.trim()
        if (keyword.length === 0) {
            searchMode = false
            items = []
            return
        }
        searchMode = true
        if (remember)
            bangumi.rememberSearch(field.text)
        bangumi.search(field.text, 0)
    }

    function searchFor(keyword) {
        var text = String(keyword || "").trim()
        if (text.length === 0)
            return
        field.text = text
        doSearch(false)
    }

    function chooseHistory(keyword) {
        historyPopup.close()
        field.text = keyword
        field.forceActiveFocus()
        doSearch(true)
    }

    function loadMoreResults() {
        if (page.searchMode) {
            bangumi.search(field.text, bangumi.searchOffset)
        } else if (page.browseMode) {
            bangumi.browse(page.filterRegion, page.filterKind, page.filterTag,
                           page.filterYearFrom, page.filterYearTo, page.filterSeason,
                           page.browseSort, bangumi.browseOffset)
        }
    }

    function reloadBrowse() {
        browseTimer.stop()
        browsePending = false
        resultFlick.contentY = 0
        bangumi.browse(page.filterRegion, page.filterKind, page.filterTag,
                       page.filterYearFrom, page.filterYearTo, page.filterSeason,
                       page.browseSort, 0)
    }

    function startBrowse(hideAirStatus) {
        page.hideResultAirStatus = hideAirStatus === true
        page.browseMode = true
        if (field.text.length > 0)
            field.text = ""
        historyPopup.close()
        bangumi.clearError()
        page.browsePending = true
        browseTimer.restart()
    }

    function setBrowseSort(value) {
        if (page.browseSort === value)
            return
        page.browseSort = value
        if (page.browseMode)
            page.reloadBrowse()
    }

    function resetFilters() {
        filterRegion = ""
        filterKind = ""
        filterTag = ""
        filterYearFrom = 0
        filterYearTo = 0
        filterSeason = 0
    }

    function selectRegion(value) {
        if (page.filterRegion === value)
            return
        page.filterRegion = value
        page.startBrowse()
    }

    function selectKind(value) {
        if (page.filterKind === value)
            return
        page.filterKind = value
        page.startBrowse()
    }

    function selectTag(value) {
        if (page.filterTag === value)
            return
        page.filterTag = value
        page.startBrowse()
    }

    function chooseYear(option) {
        if (page.filterYearFrom === option.from && page.filterYearTo === option.to)
            return
        page.filterYearFrom = option.from
        page.filterYearTo = option.to
        if (option.from === 0 || option.from !== option.to)
            page.filterSeason = 0
        page.startBrowse()
    }

    function selectSeason(value) {
        if (!page.singleYearSelected || page.filterSeason === value)
            return
        page.filterSeason = value
        page.startBrowse()
    }

    function currentSeason() {
        var now = new Date()
        return {
            year: now.getFullYear(),
            season: Math.floor(now.getMonth() / 3) + 1
        }
    }

    function previousSeason(base) {
        if (base.season > 1)
            return { year: base.year, season: base.season - 1 }
        return { year: base.year - 1, season: 4 }
    }

    function presetActive(key) {
        if (page.filterRegion !== "日本" || page.filterTag !== "")
            return false
        var current = page.currentSeason()
        if (key === "season") {
            return page.filterKind === "TV"
                && page.filterYearFrom === current.year
                && page.filterYearTo === current.year
                && page.filterSeason === current.season
                && page.browseSort === "heat"
        }
        if (key === "movies") {
            return page.filterKind === "剧场版"
                && page.filterYearFrom === 0 && page.filterYearTo === 0
                && page.filterSeason === 0
                && page.browseSort === "score"
        }
        if (key === "classic") {
            return page.filterKind === ""
                && page.filterYearFrom === 0 && page.filterYearTo === 0
                && page.filterSeason === 0
                && page.browseSort === "rank"
        }
        return false
    }

    function applyPreset(key) {
        if (page.presetActive(key))
            return
        var current = page.currentSeason()
        page.filterRegion = "日本"
        page.filterTag = ""
        if (key === "season") {
            page.filterKind = "TV"
            page.filterYearFrom = current.year
            page.filterYearTo = current.year
            page.filterSeason = current.season
            page.browseSort = "heat"
        } else if (key === "movies") {
            page.filterKind = "剧场版"
            page.filterYearFrom = 0
            page.filterYearTo = 0
            page.filterSeason = 0
            page.browseSort = "score"
        } else if (key === "classic") {
            page.filterKind = ""
            page.filterYearFrom = 0
            page.filterYearTo = 0
            page.filterSeason = 0
            page.browseSort = "rank"
        } else {
            return
        }
        page.startBrowse()
    }

    function openFeedSection(key) {
        var current = page.currentSeason()
        if (key === "seasonTop") {
            page.filterRegion = "日本"
            page.filterKind = "TV"
            page.filterTag = ""
            page.filterYearFrom = current.year
            page.filterYearTo = current.year
            page.filterSeason = current.season
            page.browseSort = "score"
        } else if (key === "recentFinished") {
            var previous = page.previousSeason(current)
            page.filterRegion = "日本"
            page.filterKind = "TV"
            page.filterTag = ""
            page.filterYearFrom = previous.year
            page.filterYearTo = previous.year
            page.filterSeason = previous.season
            page.browseSort = "heat"
        } else {
            return
        }
        page.filtersOpen = false
        page.startBrowse(key === "recentFinished")
    }

    function resetFiltersAndReload() {
        var hadFilters = page.activeFilterCount > 0
        page.resetFilters()
        if (hadFilters)
            page.startBrowse()
    }

    function toggleFilters() {
        page.filtersOpen = !page.filtersOpen
    }

    function exitBrowse() {
        browseTimer.stop()
        browsePending = false
        browseMode = false
        hideResultAirStatus = false
        filtersOpen = false
        resetFilters()
    }

    function scheduleActivation() {
        if (page.activationScheduled)
            return
        page.activationScheduled = true
        Qt.callLater(function () {
            page.activationScheduled = false
            if (!page.initialized) {
                page.initialized = true
                lastShowNsfw = backend ? backend.showNsfw : true
                lastSearchJson = bangumi.searchJson
                items = parseItems(lastSearchJson)
                lastHistoryJson = bangumi.searchHistoryJson
                history = parseItems(lastHistoryJson)
                lastExploreJson = bangumi.exploreJson
                feed = parseFeed(lastExploreJson)
                lastBrowseJson = bangumi.browseJson
                browseItems = parseItems(lastBrowseJson)
            }
            if (!page.active)
                return
            page.syncFromBackend()
            if (bangumi && bangumi.loggedIn)
                bangumi.ensureSession()
            var nsfwChanged = false
            if (backend && backend.showNsfw !== lastShowNsfw) {
                lastShowNsfw = backend.showNsfw
                nsfwChanged = true
                page.resetFeedRequests()
                if (page.searchMode && field.text.trim().length > 0)
                    doSearch(false)
                else if (page.browseMode)
                    reloadBrowse()
            }
            if (nsfwChanged)
                requestFeedRefresh(true)
            else
                ensureFeed()
        })
    }

    function syncFromBackend() {
        var feedChanged = false
        if (bangumi.searchJson !== lastSearchJson) {
            lastSearchJson = bangumi.searchJson
            items = parseItems(lastSearchJson)
        }
        if (bangumi.searchHistoryJson !== lastHistoryJson) {
            lastHistoryJson = bangumi.searchHistoryJson
            history = parseItems(lastHistoryJson)
        }
        if (bangumi.exploreJson !== lastExploreJson) {
            lastExploreJson = bangumi.exploreJson
            feed = parseFeed(lastExploreJson)
            feedChanged = true
            var loaded = page.cloneFeedMap(page.feedLoaded)
            for (var i = 0; i < page.feedSections.length; i++) {
                var key = page.feedSections[i].key
                if (page.feedSectionItems(key).length > 0)
                    loaded[key] = true
            }
            page.feedLoaded = loaded
        }
        if (bangumi.browseJson !== lastBrowseJson) {
            lastBrowseJson = bangumi.browseJson
            browseItems = parseItems(lastBrowseJson)
        }
        var completed = false
        if (!bangumi.exploreBusy)
            completed = page.completeFeedRequests()
        if (completed || feedChanged)
            page.scheduleFeedScan(false)
    }

    function ensureFeed() {
        page.scheduleFeedScan(false)
    }

    function requestFeedRefresh(force) {
        page.scheduleFeedScan(force)
    }

    function openHistory() {
        if (!page.active || !field.activeFocus
                || field.text.trim().length > 0 || history.length === 0) {
            historyPopup.close()
            return
        }
        historyPopup.open()
    }

    onActiveChanged: {
        if (active) {
            page.scheduleActivation()
        } else {
            historyPopup.close()
            field.focus = false
        }
    }

    onWindowActiveChanged: {
        if (active && windowActive)
            page.scheduleFeedScan(false)
    }

    onSearchModeChanged: {
        if (!searchMode)
            page.scheduleFeedScan(false)
    }

    onBrowseModeChanged: {
        if (!browseMode)
            page.scheduleFeedScan(false)
    }

    Connections {
        target: bangumi
        function onChanged() {
            if (page.active)
                page.syncFromBackend()
        }
    }

    Timer {
        id: feedScanTimer
        interval: 60
        repeat: false
        onTriggered: {
            var force = page.feedScanForce
            page.feedScanForce = false
            page.requestVisibleFeed(force)
        }
    }

    Timer {
        id: exploreRefreshTimer
        interval: 10 * 60 * 1000
        repeat: true
        running: page.active && page.windowActive && !!page.bangumi
        onTriggered: page.requestFeedRefresh(true)
    }

    Timer {
        id: browseTimer
        interval: 150
        repeat: false
        onTriggered: page.reloadBrowse()
    }

    Component.onCompleted: page.scheduleActivation()

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapMd

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "探索"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                id: searchBox
                Layout.alignment: Qt.AlignVCenter
                Layout.preferredWidth: 320
                Layout.minimumWidth: 160
                Layout.preferredHeight: 32
                radius: theme.radiusButton
                color: theme.chipSurface
                border.width: field.activeFocus ? 1 : 0
                border.color: Qt.rgba(theme.accent.r, theme.accent.g,
                                      theme.accent.b, 0.55)

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 8
                    anchors.rightMargin: 6
                    spacing: 6

                    Button {
                        id: searchButton
                        Layout.alignment: Qt.AlignVCenter
                        Layout.preferredWidth: 18
                        Layout.preferredHeight: 18
                        padding: 0
                        flat: true
                        focusPolicy: Qt.NoFocus
                        hoverEnabled: true
                        enabled: field.text.trim().length > 0
                        Accessible.name: "搜索"
                        onClicked: {
                            historyPopup.close()
                            page.doSearch(true)
                        }

                        contentItem: Item {
                            NavIcon {
                                anchors.centerIn: parent
                                width: 16
                                height: 16
                                name: "search"
                                color: searchButton.enabled && searchButton.hovered
                                    ? page.theme.accentText
                                    : page.theme.textMuted
                            }
                        }

                        background: Item {}
                    }

                    TextField {
                        id: field
                        Accessible.name: qsTr("搜索番剧")
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        padding: 0
                        background: Rectangle { color: "transparent" }
                        placeholderText: "搜索番剧名、原名或别名"
                        placeholderTextColor: page.theme.textMuted
                        color: page.theme.textPrimary
                        selectionColor: page.theme.accent
                        selectedTextColor: page.theme.accentForeground
                        font.pixelSize: page.theme.fontBody
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        onAccepted: {
                            historyPopup.close()
                            page.doSearch(true)
                        }
                        onActiveFocusChanged: {
                            if (activeFocus)
                                page.openHistory()
                            else
                                historyPopup.close()
                        }
                        onTextChanged: {
                            if (text.trim().length === 0) {
                                page.searchMode = false
                                page.items = []
                                if (activeFocus)
                                    page.openHistory()
                            } else {
                                historyPopup.close()
                            }
                        }
                    }

                    Item {
                        visible: field.text.length > 0
                        Layout.preferredWidth: 18
                        Layout.preferredHeight: 18

                        Rectangle {
                            anchors.fill: parent
                            radius: 9
                            color: clearHover.hovered ? page.theme.hover : "transparent"

                            HoverHandler {
                                id: clearHover
                            }

                            Text {
                                anchors.centerIn: parent
                                text: "×"
                                color: page.theme.textMuted
                                font.pixelSize: 15
                            }

                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    field.text = ""
                                    field.forceActiveFocus()
                                }
                            }
                        }
                    }
                }

                // 最近搜索：只在输入框获得焦点且还没输入时浮在它下面。
                Popup {
                    id: historyPopup

                    parent: searchBox
                    x: 0
                    y: searchBox.height + 6
                    width: searchBox.width
                    padding: page.theme.gapMd
                    focus: false
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

                    background: Rectangle {
                        radius: page.theme.radiusCard
                        color: page.theme.surfaceRaised
                        border.width: 1
                        border.color: page.theme.hairline
                    }

                    contentItem: ColumnLayout {
                        spacing: page.theme.gapSm

                        RowLayout {
                            Layout.fillWidth: true

                            Label {
                                Layout.alignment: Qt.AlignVCenter
                                text: "最近搜索"
                                color: page.theme.textMuted
                                font.pixelSize: page.theme.fontMeta
                            }

                            Item { Layout.fillWidth: true }

                            KFlatButton {
                                text: "清空"
                                Accessible.name: "清空搜索历史"
                                focusPolicy: Qt.NoFocus
                                theme: page.theme
                                onClicked: {
                                    bangumi.clearSearchHistory()
                                    historyPopup.close()
                                }
                            }
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: page.theme.gapXs

                            Repeater {
                                model: page.history

                                delegate: Button {
                                    id: historyChip

                                    text: modelData
                                    Accessible.name: "历史搜索 " + modelData
                                    focusPolicy: Qt.NoFocus
                                    hoverEnabled: true
                                    implicitHeight: 26
                                    leftPadding: 10
                                    rightPadding: 10
                                    topPadding: 0
                                    bottomPadding: 0
                                    onClicked: page.chooseHistory(modelData)

                                    contentItem: Text {
                                        text: historyChip.text
                                        color: page.theme.textPrimary
                                        font.pixelSize: page.theme.fontMeta
                                        horizontalAlignment: Text.AlignHCenter
                                        verticalAlignment: Text.AlignVCenter
                                    }

                                    background: Rectangle {
                                        radius: page.theme.radiusButton
                                        color: historyChip.hovered || historyChip.down
                                            ? page.theme.selected
                                            : page.theme.chipSurface
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Button {
                id: filterButton
                Layout.alignment: Qt.AlignVCenter
                implicitWidth: filterRow.implicitWidth + leftPadding + rightPadding
                implicitHeight: 32
                leftPadding: 10
                rightPadding: 10
                focusPolicy: Qt.NoFocus
                hoverEnabled: true
                Accessible.name: "筛选"
                onClicked: page.toggleFilters()

                contentItem: Row {
                    id: filterRow
                    spacing: 6

                    NavIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 16
                        height: 16
                        name: "filter"
                        color: page.filtersOpen || page.activeFilterCount > 0
                            ? page.theme.accentText
                            : page.theme.textMuted
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: "筛选"
                        color: page.theme.textPrimary
                        font.pixelSize: page.theme.fontBody
                    }

                    Rectangle {
                        visible: page.activeFilterCount > 0
                        anchors.verticalCenter: parent.verticalCenter
                        width: filterCount.implicitWidth + 10
                        height: 18
                        radius: 9
                        color: page.theme.accent

                        Text {
                            id: filterCount
                            anchors.centerIn: parent
                            text: page.activeFilterCount
                            color: page.theme.accentForeground
                            font.pixelSize: page.theme.fontCaption
                            font.bold: true
                        }
                    }
                }

                background: Rectangle {
                    radius: page.theme.radiusButton
                    color: page.filtersOpen || page.activeFilterCount > 0
                        ? page.theme.selected
                        : filterButton.hovered ? page.theme.hover : page.theme.chipSurface
                    border.width: page.filtersOpen || page.activeFilterCount > 0 ? 1 : 0
                    border.color: Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                                          page.theme.accent.b, 0.55)
                }
            }
        }

        // —— 筛选面板 ——
        Rectangle {
            id: filterPanel
            property real expand: page.filtersOpen ? 1.0 : 0.0

            Behavior on expand {
                NumberAnimation {
                    duration: page.theme.motionNormal
                    easing.type: Easing.OutCubic
                }
            }

            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            Layout.preferredHeight: visible
                ? ((filterLoader.item ? filterLoader.item.implicitHeight : 0)
                    + theme.gapMd * 2) * expand : 0
            visible: page.filtersOpen || expand > 0
            clip: true
            opacity: expand
            radius: theme.radiusCard
            color: theme.surfaceRaised
            border.width: 1
            border.color: theme.hairline

            Loader {
                id: filterLoader
                x: page.theme.gapMd
                y: page.theme.gapMd
                width: filterPanel.width - page.theme.gapMd * 2
                height: item ? item.height : 0
                active: page.filtersOpen || filterPanel.expand > 0.001
                sourceComponent: filterPanelComponent
                onLoaded: {
                    item.width = Qt.binding(function () {
                        return filterLoader.width
                    })
                    item.height = Qt.binding(function () {
                        return item.implicitHeight
                    })
                }
            }
        }

        ErrorBanner {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            theme: page.theme
            text: page.browseMode && !page.searchMode
                ? bangumi.browseError
                : bangumi.error
            onDismissed: {
                if (page.browseMode && !page.searchMode)
                    bangumi.clearBrowseError()
                else
                    bangumi.clearError()
            }
        }

        // —— 搜索结果 / 筛选结果 ——
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: theme.gapMd
            visible: page.showingResults
                && (page.resultItems.length > 0 || page.resultBusy)

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: theme.gapLg
                spacing: theme.gapSm

                Label {
                    Layout.alignment: Qt.AlignVCenter
                    text: page.resultItems.length === 0 && page.resultBusy
                        ? "正在加载…"
                        : "共 " + page.resultTotal + " 条结果"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }

                ElidedLabel {
                    Layout.alignment: Qt.AlignVCenter
                    visible: !page.searchMode && page.browseMode
                        && page.filterSummary.length > 0
                    Layout.maximumWidth: 220
                    text: "· " + page.filterSummary
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                    elide: Text.ElideRight
                }

                Item { Layout.fillWidth: true }

                KFlatButton {
                    Layout.alignment: Qt.AlignVCenter
                    visible: !page.searchMode && page.browseMode
                    text: "返回推荐"
                    theme: page.theme
                    focusPolicy: Qt.NoFocus
                    font.pixelSize: theme.fontMeta
                    onClicked: page.exitBrowse()
                }

                ChipTabBar {
                    Layout.alignment: Qt.AlignVCenter
                    theme: page.theme
                    options: page.searchMode ? page.sortOptions : page.browseSortOptions
                    currentValue: page.searchMode ? bangumi.searchSort : page.browseSort
                    spacing: theme.gapXs
                    onSelected: function (value) {
                        if (page.searchMode)
                            bangumi.setSearchSort(value)
                        else
                            page.setBrowseSort(value)
                    }
                }
            }

            Flickable {
                id: resultFlick
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: page.resultItems.length > 0
                clip: true
                contentWidth: width
                contentHeight: resultGrid.height
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                function maybeLoadMore() {
                    if (!page.showingResults || page.resultBusy || !page.resultHasMore)
                        return
                    if (contentY + height < contentHeight - 160)
                        return
                    page.loadMoreResults()
                }

                onContentYChanged: maybeLoadMore()
                onContentHeightChanged: maybeLoadMore()
                onHeightChanged: maybeLoadMore()

                FluidFlow {
                    id: resultGrid
                    width: parent.width - theme.gapLg
                    minItemWidth: 190
                    spacing: theme.gapLg

                    Repeater {
                        model: page.resultItems

                        delegate: SubjectCard {
                            width: resultGrid.itemWidth
                            item: modelData
                            theme: page.theme
                            showAirStatus: page.searchMode
                                || !page.hideResultAirStatus
                            onClicked: page.openSubject(modelData.id)
                        }
                    }
                }
            }

            Loader {
                id: resultSkeletonLoader
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.rightMargin: theme.gapLg
                visible: active
                active: page.resultItems.length === 0 && page.resultBusy
                asynchronous: true
                sourceComponent: subjectSkeletonComponent
                onLoaded: {
                    item.width = Qt.binding(function () {
                        return resultSkeletonLoader.width
                    })
                    item.height = Qt.binding(function () {
                        return resultSkeletonLoader.height
                    })
                }
            }
        }

        // —— 探索推荐 ——
        Flickable {
            id: feedFlick
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.searchMode && !page.browseMode && !page.feedEmptyState()
            clip: true
            contentWidth: width
            contentHeight: feedColumn.height + theme.gapSm
            ScrollBar.vertical: KScrollBar { theme: page.theme }

            onContentYChanged: page.scheduleFeedScan(false)
            onHeightChanged: page.scheduleFeedScan(false)
            onWidthChanged: page.scheduleFeedScan(false)
            onContentHeightChanged: page.scheduleFeedScan(false)

            Column {
                id: feedColumn
                width: parent.width - page.theme.gapLg
                spacing: page.theme.gapSection

                Repeater {
                    model: page.feedSections

                    delegate: Column {
                        id: feedSection

                        readonly property string sectionKey: modelData.key
                        readonly property bool loaded: page.feedSectionLoaded(sectionKey)
                        readonly property var sectionItems:
                            page.feedSectionVisibleItems(sectionKey)
                        readonly property bool nearViewport: page.active
                            && feedSection.y < feedFlick.contentY + feedFlick.height + 160
                        visible: loaded ? sectionItems.length > 0 : true
                        width: feedColumn.width
                        spacing: page.theme.gapSm

                        Component.onCompleted: {
                            page.feedSectionRefs[sectionKey] = feedSection
                            page.scheduleFeedScan(false)
                        }

                        Component.onDestruction: {
                            if (page.feedSectionRefs[sectionKey] === feedSection)
                                page.feedSectionRefs[sectionKey] = null
                        }

                        onYChanged: page.scheduleFeedScan(false)
                        onHeightChanged: page.scheduleFeedScan(false)

                        RowLayout {
                            width: parent.width
                            spacing: page.theme.gapSm

                            Label {
                                text: modelData.title
                                color: page.theme.textPrimary
                                font.pixelSize: page.theme.fontHomeHeading
                                font.bold: true
                            }

                            Item { Layout.fillWidth: true }

                            KFlatButton {
                                visible: feedSection.loaded && modelData.action.length > 0
                                text: "查看全部"
                                theme: page.theme
                                focusPolicy: Qt.NoFocus
                                font.pixelSize: page.theme.fontMeta
                                onClicked: page.openFeedSection(modelData.action)
                            }
                        }

                        FluidFlow {
                            id: feedSectionGrid
                            width: parent.width
                            minItemWidth: 190
                            spacing: page.theme.gapLg

                            Repeater {
                                model: feedSection.sectionItems

                                delegate: SubjectCard {
                                    width: feedSectionGrid.itemWidth
                                    item: modelData
                                    theme: page.theme
                                    showAirStatus: feedSection.sectionKey
                                        !== "recentFinished"
                                    onClicked: page.openSubject(modelData.id)
                                }
                            }
                        }

                        Item {
                            visible: !feedSection.loaded
                            width: parent.width
                            height: Math.max(page.feedRowHeight, feedFlick.height)

                            Loader {
                                id: feedSectionSkeletonLoader
                                anchors.fill: parent
                                visible: active
                                active: !feedSection.loaded && feedSection.nearViewport
                                asynchronous: true
                                sourceComponent: subjectSkeletonComponent
                                onLoaded: {
                                    item.width = Qt.binding(function () {
                                        return feedSectionSkeletonLoader.width
                                    })
                                    item.height = Qt.binding(function () {
                                        return feedSectionSkeletonLoader.height
                                    })
                                }
                            }
                        }
                    }
                }
            }
        }

        Loader {
            id: emptySkeletonLoader
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: theme.gapLg
            visible: active
            active: !page.searchMode && !page.browseMode
                && page.feedEmptyState() && bangumi.exploreBusy
            asynchronous: true
            sourceComponent: subjectSkeletonComponent
            onLoaded: {
                item.width = Qt.binding(function () {
                    return emptySkeletonLoader.width
                })
                item.height = Qt.binding(function () {
                    return emptySkeletonLoader.height
                })
            }
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: !page.searchMode && !page.browseMode
                && page.feedEmptyState() && !bangumi.exploreBusy
                && bangumi.exploreError.length > 0
            title: "加载失败"
            detail: bangumi.exploreError
            actionText: "重试"
            onAction: page.requestFeedRefresh(true)
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: !page.searchMode && !page.browseMode
                && page.feedEmptyState() && !bangumi.exploreBusy
                && bangumi.exploreError.length === 0
            title: "暂无内容"
            detail: "用筛选查看全部番剧，或直接搜索。"
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: page.searchMode && page.items.length === 0 && !bangumi.searchBusy
            title: "没有找到匹配的番剧"
            detail: "换个名称或别名再试。"
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: page.browseMode && !page.searchMode
                && page.browseItems.length === 0 && !page.resultBusy
                && bangumi.browseError.length > 0
            title: "筛选加载失败"
            actionText: "重试"
            onAction: page.reloadBrowse()
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: page.browseMode && !page.searchMode
                && page.browseItems.length === 0 && !page.resultBusy
                && bangumi.browseError.length === 0
            title: "没有符合条件的番剧"
            detail: "调整筛选条件，或返回推荐。"
            actionText: "返回推荐"
            onAction: page.exitBrowse()
        }
    }


    Component {
        id: filterPanelComponent

        ColumnLayout {
            spacing: page.theme.gapSm

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "快捷"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.presetOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            selected: page.presetActive(modelData.key)
                            onClicked: page.applyPreset(modelData.key)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "地区"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.regionOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            selected: page.filterRegion === modelData.value
                            onClicked: page.selectRegion(modelData.value)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "类型"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.kindOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            selected: page.filterKind === modelData.value
                            onClicked: page.selectKind(modelData.value)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "题材"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.genreOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            selected: page.filterTag === modelData.value
                            onClicked: page.selectTag(modelData.value)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "年份"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.yearOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            selected: page.filterYearFrom === modelData.from
                                && page.filterYearTo === modelData.to
                            onClicked: page.chooseYear(modelData)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                Label {
                    Layout.preferredWidth: 36
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 6
                    text: "季度"
                    color: page.theme.textMuted
                    font.pixelSize: page.theme.fontMeta
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: page.theme.gapXs

                    Repeater {
                        model: page.seasonOptions

                        delegate: FilterChip {
                            theme: page.theme
                            text: modelData.label
                            enabled: page.singleYearSelected
                            selected: page.filterSeason === modelData.value
                            onClicked: page.selectSeason(modelData.value)
                        }
                    }

                    Label {
                        visible: !page.singleYearSelected
                        height: 28
                        text: "先选择单一年份"
                        color: page.theme.textMuted
                        font.pixelSize: page.theme.fontCaption
                        verticalAlignment: Text.AlignVCenter
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: page.theme.gapSm

                KFlatButton {
                    text: "重置"
                    theme: page.theme
                    focusPolicy: Qt.NoFocus
                    font.pixelSize: page.theme.fontBody
                    onClicked: page.resetFiltersAndReload()
                }

                Item { Layout.fillWidth: true }

                KFlatButton {
                    text: "收起"
                    theme: page.theme
                    focusPolicy: Qt.NoFocus
                    font.pixelSize: page.theme.fontBody
                    onClicked: page.filtersOpen = false
                }
            }
        }
    }

    Component {
        id: subjectSkeletonComponent

        SubjectSkeletonGrid {
            theme: page.theme
            minItemWidth: 190
            gap: page.theme.gapLg
        }
    }

}

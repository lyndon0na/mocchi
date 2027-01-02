import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var theme
    property bool active: false
    property var items: []
    property int activeType: 3
    property real contentSlide: 0
    property string sortMode: "updated"
    property string searchQuery: ""
    property bool lastLoggedIn: false
    property bool lastRestoring: false
    property bool lastBusy: false
    property bool collectionsSucceeded: false
    property string lastCollectionsJson: ""
    property string lastOnDeckJson: ""
    property string lastCollectionNotice: ""
    property var onDeckMap: ({})
    property int clockTick: 0
    property double lastOnDeckRequestAt: 0
    property bool initialized: false
    property bool activationScheduled: false
    signal openSubject(int id)
    signal playRequested(var item)
    signal loginRequested()

    readonly property var categoryOptions: [
        { type: 3, label: "在看" },
        { type: 1, label: "想看" },
        { type: 2, label: "看过" },
        { type: 4, label: "搁置" },
        { type: 5, label: "抛弃" },
        { type: 0, label: "全部" }
    ]
    readonly property bool loadingCollections: page.items.length === 0
        && page.bangumi
        && (page.bangumi.restoring
            || (page.bangumi.loggedIn && page.bangumi.busy))

    readonly property var sortOptions: [
        { key: "updated", label: "最近更新" },
        { key: "date", label: "播出日期" },
        { key: "score", label: "评分" }
    ]

    readonly property var displayItems: {
        var now = page.currentTimeMs
        var query = page.searchQuery.trim().toLowerCase()
        var source = page.items
        if (query.length > 0) {
            source = source.filter(function (item) {
                var fields = [item.title, item.name, item.name_cn]
                for (var i = 0; i < fields.length; i++) {
                    if (String(fields[i] || "").toLowerCase().indexOf(query) >= 0)
                        return true
                }
                return false
            })
        }
        var list = []
        for (var i = 0; i < source.length; i++)
            list.push(page.decorateItem(source[i], now))
        if (page.sortMode === "updated") {
            list.sort(function (left, right) {
                return String(right.updated_at || "").localeCompare(
                    String(left.updated_at || ""))
            })
        } else if (page.sortMode === "date") {
            list.sort(function (left, right) {
                var a = left.date || ""
                var b = right.date || ""
                if (a === b)
                    return 0
                if (a === "")
                    return 1
                if (b === "")
                    return -1
                return a < b ? 1 : -1
            })
        } else if (page.sortMode === "score") {
            list.sort(function (left, right) {
                return (right.score || 0) - (left.score || 0)
            })
        }
        return list
    }

    readonly property real currentTimeMs: {
        page.clockTick
        return Date.now()
    }

    component SortButton: Button {
        id: control

        property var theme
        property bool opened: false

        focusPolicy: Qt.NoFocus
        hoverEnabled: true
        implicitHeight: 30
        leftPadding: 12
        rightPadding: 10

        Accessible.role: Accessible.Button
        Accessible.name: control.text

        background: Rectangle {
            radius: control.theme.radiusButton
            color: control.opened
                ? control.theme.selected
                : control.hovered ? control.theme.hover : control.theme.chipSurface
            border.width: control.opened ? 1 : 0
            border.color: Qt.rgba(control.theme.accent.r, control.theme.accent.g,
                                  control.theme.accent.b, 0.55)
        }

        contentItem: Row {
            spacing: 6

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: control.text
                color: control.theme.textPrimary
                font.pixelSize: control.theme.fontMeta
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "▾"
                color: control.theme.textMuted
                font.pixelSize: control.theme.fontCaption
            }
        }
    }

    function clearSearch() {
        searchField.text = ""
        page.searchQuery = ""
    }

    function sortLabel(key) {
        for (var i = 0; i < sortOptions.length; i++) {
            if (sortOptions[i].key === key)
                return sortOptions[i].label
        }
        return ""
    }

    function playItem(item) {
        if (!item || !item.id)
            return
        var total = item.eps || 0
        var watched = item.ep_status || 0
        var next = watched + 1
        if (total > 0 && next > total)
            next = 1
        if (next < 1)
            next = 1
        playRequested({
            subject_id: item.id,
            title: item.title || "",
            name: item.name || "",
            name_cn: item.name_cn || "",
            cover: item.cover || "",
            episode: next,
            episode_label: "第 " + next + " 集",
            episode_id: 0
        })
    }

    function moveItemToWatched(item) {
        if (!item || !(item.id > 0) || !bangumi)
            return
        if (bangumi.movingSubjectId > 0)
            return
        bangumi.moveSubjectToWatched(item.id)
    }

    function parseOnDeck(text) {
        var list = parseItems(text)
        var map = {}
        for (var i = 0; i < list.length; i++) {
            if (list[i] && list[i].subject_id > 0)
                map[list[i].subject_id] = list[i]
        }
        return map
    }

    function parseLocalDay(text) {
        if (!text || text.length < 10)
            return NaN
        var parts = String(text).slice(0, 10).split("-")
        if (parts.length !== 3)
            return NaN
        var date = new Date(Number(parts[0]), Number(parts[1]) - 1,
                            Number(parts[2]))
        return isNaN(date.getTime()) ? NaN : date
    }

    function localDayStart(value) {
        var date = new Date(value)
        return new Date(date.getFullYear(), date.getMonth(), date.getDate())
    }

    function updateHint(airdate, airingAt, nowMs) {
        var target = airingAt > 0 ? new Date(airingAt * 1000)
            : page.parseLocalDay(airdate)
        if (!target || isNaN(target.getTime()))
            return "待更新"
        var targetDay = page.localDayStart(target.getTime())
        var today = page.localDayStart(nowMs)
        var diff = Math.round((targetDay.getTime() - today.getTime()) / 86400000)
        if (diff <= 0)
            return "今天更新"
        if (diff === 1)
            return "明天更新"
        if (diff < 7)
            return ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][
                target.getDay()] + "更新"
        if (diff < 14)
            return "下周更新"
        return Math.ceil(diff / 7) + "周后更新"
    }

    function waitingState(deck, finished, nowMs) {
        if (!deck || deck.kind !== "waiting" || finished)
            return { waiting: false, text: "" }
        var nowSec = nowMs / 1000
        var airingAt = (deck.next_airing_at || 0) > 0
            ? (deck.next_airing_at || 0) : (deck.upcoming_airing_at || 0)
        var airdate = deck.next_airdate && String(deck.next_airdate).length > 0
            ? String(deck.next_airdate) : String(deck.upcoming_airdate || "")
        if (airingAt > 0) {
            if (airingAt <= nowSec)
                return { waiting: false, text: "" }
            return { waiting: true,
                text: page.updateHint(airdate, airingAt, nowMs) }
        }
        var target = page.parseLocalDay(airdate)
        if (!isNaN(target)) {
            if (target.getTime() <= page.localDayStart(nowMs).getTime())
                return { waiting: false, text: "" }
            return { waiting: true,
                text: page.updateHint(airdate, 0, nowMs) }
        }
        return { waiting: true, text: "待更新" }
    }

    function decorateItem(raw, nowMs) {
        var item = {}
        for (var key in raw)
            item[key] = raw[key]
        var total = raw.eps || 0
        var watched = Math.max(0, raw.ep_status || 0)
        var finished = total > 0 && watched >= total
        var collectionType = raw.collection_type > 0
            ? raw.collection_type : page.activeType
        var waiting = page.waitingState(page.onDeckMap[raw.id], finished, nowMs)
        item.card_waiting = waiting.waiting
        item.card_wait_text = waiting.text
        item.card_move = finished && collectionType !== 2
        return item
    }

    function shouldShowAirStatus(item) {
        if (!item)
            return false
        var type = item.collection_type > 0
            ? item.collection_type : page.activeType
        if (type === 2 || type === 5)
            return false
        var total = item.eps || 0
        var watched = Math.max(0, item.ep_status || 0)
        if (total > 0 && watched >= total)
            return false
        return true
    }

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function reload(force) {
        if (!active)
            return
        bangumi.ensureSession()
        if (bangumi.loggedIn && bangumi.sessionChecked && !bangumi.restoring) {
            if (force === true)
                bangumi.refreshCollections()
            else
                bangumi.loadCollections(activeType, 0)
        }
        refreshSchedule(false)
    }

    function refreshSchedule(force) {
        if (!active || !bangumi || !bangumi.loggedIn
                || !bangumi.sessionChecked || bangumi.restoring
                || bangumi.onDeckLoading)
            return
        var now = Date.now() / 1000
        var updatedAt = bangumi.onDeckUpdatedAt || 0
        if (!force && updatedAt > 0 && now - updatedAt < 600)
            return
        if (!force && page.lastOnDeckRequestAt > 0
                && now - page.lastOnDeckRequestAt < 60)
            return
        page.lastOnDeckRequestAt = now
        bangumi.refreshOnDeck()
    }

    function ensureLoaded() {
        if (!active)
            return
        if (bangumi.sessionChecked) {
            reload()
        } else {
            bangumi.ensureSession()
        }
    }

    function categoryIndex(type) {
        for (var i = 0; i < categoryOptions.length; i++) {
            if (categoryOptions[i].type === type)
                return i
        }
        return -1
    }

    function switchType(type, animate) {
        var changed = activeType !== type
        if (changed) {
            var fromIndex = categoryIndex(activeType)
            var toIndex = categoryIndex(type)
            contentSlide = toIndex < fromIndex
                ? -contentArea.slideDistance : contentArea.slideDistance
        }
        activeType = type
        bangumi.rememberCollectionType(type)
        if (animate)
            reload()
        if (changed && animate)
            contentTransition.restart()
    }

    function selectType(type) {
        switchType(type, true)
    }

    /// 首页「继续」的查看全部入口：固定落到在看分类再切页。
    function showWatching() {
        switchType(3, active)
    }

    function emptyTitle() {
        return activeType === 3 ? "还没有在看的番剧" : "这个分类还没有番剧"
    }

    function scheduleActivation() {
        if (page.activationScheduled)
            return
        page.activationScheduled = true
        Qt.callLater(function () {
            page.activationScheduled = false
            if (!page.active)
                return
            if (!page.initialized) {
                page.initialized = true
                lastCollectionsJson = bangumi.collectionsJson
                lastOnDeckJson = bangumi.onDeckJson || "[]"
                onDeckMap = parseOnDeck(lastOnDeckJson)
                items = parseItems(lastCollectionsJson)
            } else {
                page.syncFromBackend()
            }
            page.clockTick += 1
            page.ensureLoaded()
        })
    }

    function syncFromBackend() {
        var becameReady = false
        if (bangumi.loggedIn !== lastLoggedIn) {
            lastLoggedIn = bangumi.loggedIn
            if (lastLoggedIn) {
                if (!bangumi.restoring)
                    becameReady = true
            } else {
                items = []
                lastCollectionsJson = ""
                lastOnDeckJson = ""
                onDeckMap = ({})
                collectionsSucceeded = false
            }
        }
        if (bangumi.busy !== lastBusy) {
            lastBusy = bangumi.busy
            if (bangumi.busy) {
                collectionsSucceeded = false
            } else if (bangumi.loggedIn && bangumi.error.length === 0) {
                collectionsSucceeded = true
            }
        }
        if (bangumi.restoring !== lastRestoring) {
            lastRestoring = bangumi.restoring
            if (!lastRestoring && bangumi.loggedIn && bangumi.error.length === 0)
                becameReady = true
        }
        if (becameReady && active && bangumi.sessionChecked)
            reload()
        if (bangumi.collectionsJson !== lastCollectionsJson) {
            lastCollectionsJson = bangumi.collectionsJson
            items = parseItems(lastCollectionsJson)
        }
        var deckText = bangumi.onDeckJson || "[]"
        if (deckText !== lastOnDeckJson) {
            lastOnDeckJson = deckText
            onDeckMap = parseOnDeck(deckText)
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
        target: bangumi
        function onChanged() {
            if (page.active)
                page.syncFromBackend()
        }
    }

    Component.onCompleted: {
        activeType = bangumi.collectionType
        lastLoggedIn = bangumi.loggedIn
        lastRestoring = bangumi.restoring
        lastBusy = bangumi.busy
        lastCollectionNotice = bangumi.collectionNotice || ""
        page.scheduleActivation()
    }

    onActiveChanged: {
        if (active)
            page.scheduleActivation()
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
            spacing: theme.gapMd

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "追番"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            ChipTabBar {
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                options: page.categoryOptions
                valueRole: "type"
                currentValue: page.activeType
                spacing: theme.gapSm
                onSelected: function (value) {
                    page.selectType(value)
                }
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                Layout.alignment: Qt.AlignVCenter
                // 可收缩但不超过原设计宽度：窗口缩到最小时标题栏不会把整页撑宽，
                // 网格才能照常降列，而不是右侧被裁掉。
                Layout.fillWidth: true
                Layout.preferredWidth: 210
                Layout.minimumWidth: 120
                Layout.maximumWidth: 210
                Layout.preferredHeight: 32
                radius: theme.radiusButton
                color: theme.chipSurface
                border.width: searchField.activeFocus ? 1 : 0
                border.color: Qt.rgba(theme.accent.r, theme.accent.g,
                                      theme.accent.b, 0.55)

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 8
                    spacing: 6

                    Canvas {
                        id: searchGlyph
                        Layout.alignment: Qt.AlignVCenter
                        width: 15
                        height: 15

                        property color strokeColor: page.theme.textMuted
                        onStrokeColorChanged: requestPaint()

                        onPaint: {
                            var ctx = getContext("2d")
                            ctx.clearRect(0, 0, width, height)
                            ctx.strokeStyle = searchGlyph.strokeColor
                            ctx.lineWidth = 1.6
                            ctx.lineCap = "round"
                            ctx.beginPath()
                            ctx.arc(6.2, 6.2, 4.3, 0, Math.PI * 2)
                            ctx.stroke()
                            ctx.beginPath()
                            ctx.moveTo(9.4, 9.4)
                            ctx.lineTo(13, 13)
                            ctx.stroke()
                        }
                    }

                    TextField {
                        id: searchField
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        padding: 0
                        background: Rectangle { color: "transparent" }
                        color: page.theme.textPrimary
                        placeholderText: "搜索收藏…"
                        placeholderTextColor: page.theme.textMuted
                        selectionColor: page.theme.accent
                        selectedTextColor: page.theme.accentForeground
                        font.pixelSize: page.theme.fontBody
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        onTextChanged: page.searchQuery = text
                        Keys.onEscapePressed: page.clearSearch()
                    }

                    Item {
                        visible: searchField.text.length > 0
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
                                onClicked: page.clearSearch()
                            }
                        }
                    }
                }
            }

            SortButton {
                id: sortButton
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                text: page.sortLabel(page.sortMode)
                opened: sortPopup.opened
                onClicked: sortPopup.open()
            }

            Label {
                Layout.alignment: Qt.AlignVCenter
                visible: bangumi.loggedIn && page.items.length > 0
                text: {
                    if (page.searchQuery.trim().length > 0)
                        return page.displayItems.length + " 部"
                    return page.items.length >= bangumi.collectionsTotal
                        ? "共 " + bangumi.collectionsTotal + " 部"
                        : page.items.length + " / " + bangumi.collectionsTotal + " 部"
                }
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }

            RefreshButton {
                Layout.alignment: Qt.AlignVCenter
                theme: page.theme
                busy: bangumi.busy
                succeeded: page.collectionsSucceeded
                enabled: bangumi.loggedIn && !bangumi.busy
                onClicked: page.reload(true)
            }
        }

        ErrorBanner {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            theme: page.theme
            text: bangumi.error
            onDismissed: bangumi.clearError()
        }

        Item {
            id: contentArea
            Layout.fillWidth: true
            Layout.fillHeight: true

            transform: Translate {
                id: contentMotion
            }

            readonly property int slideDistance: page.theme
                ? Math.round(page.theme.motionPageSlide * 0.6) : 24

            // 分类切换时按选项左右方向滑入，与页面切换保持同一动效语言。
            ParallelAnimation {
                id: contentTransition

                NumberAnimation {
                    target: contentArea
                    property: "opacity"
                    from: 0.5
                    to: 1
                    duration: page.theme ? page.theme.motionNormal : 200
                    easing.type: Easing.OutCubic
                }

                NumberAnimation {
                    target: contentMotion
                    property: "x"
                    from: page.contentSlide
                    to: 0
                    duration: page.theme ? page.theme.motionNormal : 200
                    easing.type: Easing.OutCubic
                }
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: !bangumi.loggedIn && !bangumi.restoring
                title: "登录后查看收藏"
                actionText: "登录 Bangumi"
                onAction: page.loginRequested()
            }

            SubjectSkeletonGrid {
                anchors.fill: parent
                anchors.rightMargin: theme.gapLg
                theme: page.theme
                visible: page.loadingCollections
                minItemWidth: 190
                gap: theme.gapLg
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: bangumi.loggedIn && page.items.length === 0
                    && !bangumi.busy && !bangumi.restoring
                    && bangumi.error.length === 0
                title: page.emptyTitle()
                detail: "在 Bangumi 网页端添加，或在搜索页浏览。"
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: bangumi.loggedIn && page.items.length > 0
                    && page.searchQuery.trim().length > 0
                    && page.displayItems.length === 0
                title: "没有匹配的收藏"
                actionText: "清除搜索"
                onAction: page.clearSearch()
            }

            SubjectCard {
                id: cardMetrics
                visible: false
                width: Math.max(0, grid.cellWidth - grid.gap)
                height: implicitHeight
                theme: page.theme
                showMeta: true
                item: ({
                    id: 0,
                    eps: 12,
                    ep_status: 0,
                    score: 0,
                    title: "度量",
                    date: "",
                    platform: "",
                    card_move: false,
                    card_waiting: false
                })
            }

            GridView {
                id: grid
                readonly property real gap: page.theme ? page.theme.gapLg : 16
                readonly property int columns: Math.max(1, Math.floor(
                    width / (190 + gap)))

                x: 0
                y: 0
                width: parent.width
                height: parent.height
                visible: bangumi.loggedIn && page.items.length > 0
                    && page.displayItems.length > 0
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                cellWidth: columns > 0 ? Math.max(0, width / columns - 0.01) : 0
                cellHeight: cardMetrics.implicitHeight + gap
                cacheBuffer: Math.max(360, cardMetrics.implicitHeight)
                model: page.displayItems
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                function maybeLoadMore() {
                    if (!bangumi.loggedIn || bangumi.busy || !bangumi.collectionsHasMore)
                        return
                    if (page.searchQuery.trim().length > 0)
                        return
                    if (contentY + height >= contentHeight - 160)
                        bangumi.loadCollections(page.activeType, bangumi.collectionsOffset)
                }

                onContentYChanged: maybeLoadMore()
                onContentHeightChanged: maybeLoadMore()
                onHeightChanged: maybeLoadMore()

                delegate: SubjectCard {
                    required property var modelData

                    width: Math.max(0, grid.cellWidth - grid.gap)
                    height: cardMetrics.implicitHeight
                    item: modelData
                    theme: page.theme
                    showMeta: true
                    showAirStatus: page.shouldShowAirStatus(modelData)
                    moving: page.bangumi
                        ? page.bangumi.movingSubjectId === modelData.id
                        : false
                    moveBusy: page.bangumi
                        ? page.bangumi.movingSubjectId > 0 : false
                    onClicked: page.openSubject(modelData.id)
                    onPlayRequested: page.playItem(modelData)
                    onMoveRequested: page.moveItemToWatched(modelData)
                }

                footer: Item {
                    width: grid.width
                    height: visible ? 44 : 0
                    visible: bangumi.collectionsHasMore

                    KFlatButton {
                        anchors.centerIn: parent
                        text: bangumi.busy ? "加载中…" : "加载更多"
                        enabled: !bangumi.busy
                        theme: page.theme
                        focusPolicy: Qt.NoFocus
                        implicitHeight: 32
                        leftPadding: 16
                        rightPadding: 16
                        font.pixelSize: theme.fontBody
                        onClicked: bangumi.loadCollections(page.activeType, bangumi.collectionsOffset)
                    }
                }
            }
        }
    }

    Popup {
        id: sortPopup
        parent: sortButton
        x: 0
        y: sortButton.height + 6
        width: 178
        height: 124
        padding: 6
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        background: Rectangle {
            radius: page.theme.radiusCard
            color: page.theme.surfaceRaised
            border.width: 1
            border.color: page.theme.hairline
        }

        contentItem: Column {
            spacing: 2

            Repeater {
                model: page.sortOptions

                delegate: Rectangle {
                    required property var modelData
                    width: parent.width
                    height: 36
                    radius: page.theme.radiusControl
                    color: page.sortMode === modelData.key
                        ? page.theme.selected
                        : optionHover.hovered ? page.theme.hover : "transparent"

                    HoverHandler {
                        id: optionHover
                        cursorShape: Qt.PointingHandCursor
                    }

                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            page.sortMode = modelData.key
                            sortPopup.close()
                        }
                    }

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 6

                        ElidedText {
                            Layout.fillWidth: true
                            text: modelData.label
                            color: page.sortMode === modelData.key
                                ? page.theme.accentText : page.theme.textPrimary
                            font.pixelSize: page.theme.fontBody
                            font.bold: page.sortMode === modelData.key
                            elide: Text.ElideRight
                        }

                        Text {
                            visible: page.sortMode === modelData.key
                            text: "✓"
                            color: page.theme.accentText
                            font.pixelSize: page.theme.fontBody
                            font.bold: true
                        }
                    }
                }
            }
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

    Timer {
        interval: 60000
        running: page.active
        repeat: true
        onTriggered: page.clockTick += 1
    }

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

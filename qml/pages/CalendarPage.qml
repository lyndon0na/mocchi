import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 新番更新表：AniList 发现本周实际放送，bangumi-data 补首播时间与固定档，
// Bangumi 日历补中文名、封面与评分；不把下周开播的作品提前投到本周。
Item {
    id: page

    property var bangumi
    property var backend
    property var theme
    property bool active: false
    property bool windowActive: true

    property string lastCalendarJson: ""
    property var calendarDays: []
    property var nowDate: new Date()
    property double lastRequestAt: 0
    property bool lastBusy: false
    property bool refreshPending: false
    property bool refreshSucceeded: false
    property bool autoScrollDone: false

    signal openSubject(int id)
    signal searchRequested(string title)

    readonly property bool showNsfw: backend ? backend.showNsfw : true
    readonly property string errorText: bangumi ? bangumi.calendarError : ""
    readonly property bool calendarBusy: bangumi ? bangumi.calendarBusy : false
    readonly property bool calendarLoaded: bangumi ? bangumi.calendarLoaded : false
    readonly property bool loading: calendarBusy || !calendarLoaded
    readonly property bool hasBackendData: calendarDays.length > 0
    readonly property bool showSkeleton: !hasBackendData && loading
        && errorText.length === 0
    readonly property bool showError: !hasBackendData && !loading
        && errorText.length > 0

    readonly property var weekModel: page.buildWeekModel(
        page.calendarDays, page.showNsfw, page.nowDate)

    readonly property int timeAxisWidth: 56
    readonly property int boardPad: 8
    readonly property int chipHeight: 36
    readonly property int chipGap: 4
    readonly property int rowTopPad: 7
    readonly property int rowBottomPad: 7
    readonly property int headerHeight: 58

    readonly property real boardInnerWidth: Math.max(0, board.width - 2)
    readonly property real timelineDayWidth: {
        var available = page.boardInnerWidth - page.boardPad * 2
            - page.timeAxisWidth
        return available > 0 ? available / 7 : 0
    }

    readonly property int totalCount: weekModel.totalCount || 0
    readonly property int timedCount: weekModel.timedCount || 0
    readonly property int thisWeekCount: weekModel.thisWeekCount || 0
    readonly property int fixedSlotCount: weekModel.fixedSlotCount || 0
    readonly property int untimedCount: weekModel.untimedCount || 0
    readonly property int hiddenTotalCount: weekModel.hiddenTotalCount || 0
    readonly property int rawTotalCount: totalCount + hiddenTotalCount
    readonly property bool showEmpty: !showSkeleton && !showError
        && totalCount === 0
    readonly property string nowLabel: weekModel.nowLabel || ""

    readonly property color boardColor: theme
        ? Qt.tint(theme.surface, Qt.rgba(0, 0, 0, theme.darkMode ? 0.08 : 0.035))
        : "transparent"
    readonly property color liveTextColor: theme
        ? (theme.darkMode ? theme.surface : theme.base)
        : "white"

    function pad2(value) {
        return value < 10 ? "0" + value : String(value)
    }

    function slotLabel(slot) {
        return page.pad2(Math.floor(slot / 2)) + ":"
            + (slot % 2 === 0 ? "00" : "30")
    }

    function weekdayName(id) {
        switch (id) {
        case 1: return "周一"
        case 2: return "周二"
        case 3: return "周三"
        case 4: return "周四"
        case 5: return "周五"
        case 6: return "周六"
        case 7: return "周日"
        default: return ""
        }
    }

    function weekStart(value) {
        var date = new Date(value.getFullYear(), value.getMonth(), value.getDate())
        var offset = (date.getDay() + 6) % 7
        date.setDate(date.getDate() - offset)
        return date
    }

    function itemTitle(item) {
        if (!item)
            return ""
        if (item.title)
            return String(item.title)
        if (item.name_cn)
            return String(item.name_cn)
        return item.name ? String(item.name) : ""
    }

    function posterGlyph(item) {
        var title = page.itemTitle(item).trim()
        return title.length > 0 ? title.charAt(0) : "?"
    }

    function chipTooltip(entry) {
        var item = entry && entry.item ? entry.item : ({})
        var lines = [page.itemTitle(item)]
        if (entry && entry.state === "unknown") {
            lines.push("放送时刻待定")
        } else if (entry && entry.exact !== true) {
            lines.push("固定档 " + entry.timeText + " · 本周无更新记录")
        } else if (entry) {
            var timeLine = entry.timeText
            if (entry.episode > 0)
                timeLine += " · 第 " + entry.episode + " 话"
            if (entry.state === "live")
                timeLine += " · 播出中"
            else if (entry.isToday && entry.state === "past")
                timeLine += " · 已播"
            lines.push(timeLine)
        }
        var meta = []
        if (item.platform)
            meta.push(String(item.platform))
        if (item.eps && item.eps > 0)
            meta.push(item.eps + " 集")
        if (meta.length > 0)
            lines.push(meta.join(" · "))
        if (item.id < 0)
            lines.push("Bangumi 未收录，点击搜索")
        return lines.join("\n")
    }

    function chipAccessibleName(entry) {
        if (!entry)
            return ""
        var item = entry.item || ({})
        var name = page.itemTitle(item)
        if (entry.state === "unknown")
            return name + "，放送时刻待定"
        if (entry.exact !== true)
            return name + "，固定档 " + entry.timeText + "，本周无更新记录"
        var detail = entry.timeText
        if (entry.episode > 0)
            detail += "，第 " + entry.episode + " 话"
        if (entry.state === "live")
            detail += "，正在放送"
        else if (entry.isToday && entry.state === "past")
            detail += "，已播"
        return name + "，" + detail
    }

    function buildWeekModel(source, showNsfw, now) {
        var monday = page.weekStart(now)
        var weekStartMs = monday.getTime()
        var nextMonday = new Date(monday.getFullYear(), monday.getMonth(),
                                  monday.getDate() + 7)
        var weekEndMs = nextMonday.getTime()
        var nowMs = now.getTime()
        var jsDay = now.getDay()
        var todayId = jsDay === 0 ? 7 : jsDay
        var todayIndex = todayId - 1

        var days = []
        for (var id = 1; id <= 7; ++id) {
            var date = new Date(monday.getFullYear(), monday.getMonth(),
                                monday.getDate() + id - 1)
            days.push({
                id: id,
                label: page.weekdayName(id),
                month: date.getMonth() + 1,
                day: date.getDate(),
                dateText: (date.getMonth() + 1) + "/" + date.getDate(),
                today: id === todayId,
                count: 0
            })
        }

        var rawById = {}
        for (var dayIndex = 0; dayIndex < source.length; ++dayIndex) {
            var sourceDay = source[dayIndex]
            if (!sourceDay || !sourceDay.weekday)
                continue
            var sourceId = sourceDay.weekday.id
            if (sourceId >= 1 && sourceId <= 7)
                rawById[sourceId] = Array.isArray(sourceDay.items)
                    ? sourceDay.items : []
        }

        var timedByDay = [[], [], [], [], [], [], []]
        var untimedByDay = [[], [], [], [], [], [], []]
        var hiddenTotal = 0
        var totalCount = 0
        var timedCount = 0
        var untimedCount = 0
        var thisWeekCount = 0
        var fixedSlotCount = 0
        var hasTimed = false

        for (var weekday = 1; weekday <= 7; ++weekday) {
            var rawItems = rawById[weekday] || []
            for (var itemIndex = 0; itemIndex < rawItems.length; ++itemIndex) {
                var item = rawItems[itemIndex]
                if (!item)
                    continue
                if (!showNsfw && item.nsfw === true) {
                    hiddenTotal += 1
                    continue
                }
                totalCount += 1
                var airAt = Number(item.air_at || 0)
                var placed = false
                if (airAt > 0) {
                    var airMs = airAt * 1000
                    if (airMs >= weekStartMs && airMs < weekEndMs) {
                        var airDate = new Date(airMs)
                        var airJsDay = airDate.getDay()
                        var targetIndex = (airJsDay + 6) % 7
                        var minutes = airDate.getHours() * 60 + airDate.getMinutes()
                        var exact = item.air_this_week === true
                        var state = "slot"
                        if (exact) {
                            state = "future"
                            if (nowMs >= airMs + 30 * 60 * 1000)
                                state = "past"
                            else if (nowMs >= airMs)
                                state = "live"
                            thisWeekCount += 1
                        } else {
                            fixedSlotCount += 1
                        }
                        timedByDay[targetIndex].push({
                            item: item,
                            airAt: airAt,
                            timeText: page.pad2(airDate.getHours()) + ":"
                                + page.pad2(airDate.getMinutes()),
                            slot: Math.floor(minutes / 30),
                            episode: Number(item.air_episode || 0),
                            state: state,
                            exact: exact,
                            isToday: targetIndex === todayIndex
                        })
                        timedCount += 1
                        hasTimed = true
                        placed = true
                    }
                }
                if (!placed) {
                    untimedByDay[weekday - 1].push({
                        item: item,
                        airAt: 0,
                        timeText: "",
                        slot: -1,
                        episode: Number(item.air_episode || 0),
                        state: "unknown",
                        isToday: weekday - 1 === todayIndex
                    })
                    untimedCount += 1
                }
            }
        }

        for (var countIndex = 0; countIndex < 7; ++countIndex) {
            days[countIndex].count = timedByDay[countIndex].length
                + untimedByDay[countIndex].length
            timedByDay[countIndex].sort(function (left, right) {
                if (left.airAt !== right.airAt)
                    return left.airAt - right.airAt
                var leftTitle = page.itemTitle(left.item)
                var rightTitle = page.itemTitle(right.item)
                return leftTitle < rightTitle ? -1 : (leftTitle > rightTitle ? 1 : 0)
            })
            untimedByDay[countIndex].sort(function (left, right) {
                var leftTitle = page.itemTitle(left.item)
                var rightTitle = page.itemTitle(right.item)
                return leftTitle < rightTitle ? -1 : (leftTitle > rightTitle ? 1 : 0)
            })
        }

        var nowMinutes = now.getHours() * 60 + now.getMinutes()
        var nowSlot = Math.floor(nowMinutes / 30)
        var minSlot = 48
        var maxSlot = -1
        if (hasTimed) {
            minSlot = Math.min(minSlot, nowSlot)
            maxSlot = Math.max(maxSlot, nowSlot)
        }
        for (var slotDay = 0; slotDay < 7; ++slotDay) {
            for (var slotEntry = 0; slotEntry < timedByDay[slotDay].length; ++slotEntry) {
                var itemSlot = timedByDay[slotDay][slotEntry].slot
                minSlot = Math.min(minSlot, itemSlot)
                maxSlot = Math.max(maxSlot, itemSlot)
            }
        }

        var slotInfos = []
        for (var slot = minSlot; slot <= maxSlot; ++slot) {
            var cells = [[], [], [], [], [], [], []]
            var maxCount = 0
            for (var cellDay = 0; cellDay < 7; ++cellDay) {
                for (var entryIndex = 0; entryIndex < timedByDay[cellDay].length; ++entryIndex) {
                    var entry = timedByDay[cellDay][entryIndex]
                    if (entry.slot === slot)
                        cells[cellDay].push(entry)
                }
                if (cells[cellDay].length > maxCount)
                    maxCount = cells[cellDay].length
            }
            slotInfos.push({
                slot: slot,
                cells: cells,
                maxCount: maxCount
            })
        }

        var rows = []
        var y = 0
        var nowLineY = -1
        var nowBoundaryY = -1
        for (var slotIndex = 0; slotIndex < slotInfos.length; ++slotIndex) {
            var info = slotInfos[slotIndex]
            if (info.maxCount === 0)
                continue
            var rowSlot = info.slot
            var rowMaxCount = info.maxCount
            if (hasTimed && nowLineY < 0 && nowBoundaryY < 0
                    && nowSlot < rowSlot)
                nowBoundaryY = y
            var contentHeight = rowMaxCount * page.chipHeight
                + (rowMaxCount - 1) * page.chipGap
            var rowHeight = page.rowTopPad + contentHeight + page.rowBottomPad
            var row = {
                isUntimed: false,
                slot: rowSlot,
                label: page.slotLabel(rowSlot),
                days: info.cells,
                height: rowHeight,
                y: y,
                isCurrent: rowSlot === nowSlot && hasTimed
            }
            if (row.isCurrent) {
                var fraction = Math.max(0, Math.min(1,
                    (nowMinutes - rowSlot * 30) / 30))
                nowLineY = y + page.rowTopPad
                    + fraction * (rowHeight - page.rowTopPad - page.rowBottomPad)
            }
            rows.push(row)
            y += rowHeight
        }
        if (hasTimed && nowLineY < 0)
            nowLineY = nowBoundaryY >= 0 ? nowBoundaryY : y

        if (untimedCount > 0) {
            var maxUnknown = 0
            for (var unknownDay = 0; unknownDay < 7; ++unknownDay) {
                if (untimedByDay[unknownDay].length > maxUnknown)
                    maxUnknown = untimedByDay[unknownDay].length
            }
            var untimedHeight = page.rowTopPad + page.rowBottomPad
                + maxUnknown * page.chipHeight
                + Math.max(0, maxUnknown - 1) * page.chipGap
            rows.push({
                isUntimed: true,
                slot: -1,
                label: "待定",
                days: untimedByDay,
                height: untimedHeight,
                y: y,
                isCurrent: false
            })
            y += untimedHeight
        }

        var sunday = new Date(monday.getFullYear(), monday.getMonth(),
                              monday.getDate() + 6)
        var rangeText = (monday.getMonth() + 1) + "/" + monday.getDate() + " – "
            + (sunday.getMonth() + 1) + "/" + sunday.getDate()
        var todayChipText = "今天 · " + page.weekdayName(todayId) + " "
            + (now.getMonth() + 1) + "/" + now.getDate()

        return {
            days: days,
            rows: rows,
            contentHeight: y,
            totalCount: totalCount,
            timedCount: timedCount,
            untimedCount: untimedCount,
            thisWeekCount: thisWeekCount,
            fixedSlotCount: fixedSlotCount,
            hiddenTotalCount: hiddenTotal,
            hasTimed: hasTimed,
            todayIndex: todayIndex,
            nowLineY: nowLineY,
            nowLabel: page.pad2(now.getHours()) + ":"
                + page.pad2(now.getMinutes()),
            weekRangeText: rangeText,
            todayChipText: todayChipText
        }
    }

    function parseCalendar(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function syncFromBackend() {
        if (!page.bangumi)
            return
        if (page.bangumi.calendarJson !== page.lastCalendarJson) {
            page.lastCalendarJson = page.bangumi.calendarJson
            page.calendarDays = page.parseCalendar(page.lastCalendarJson)
        }
        var wasBusy = page.lastBusy
        page.lastBusy = page.bangumi.calendarBusy
        if (wasBusy && !page.lastBusy) {
            if (page.refreshPending && page.bangumi.calendarError.length === 0) {
                page.refreshSucceeded = true
                refreshSuccessTimer.restart()
            }
            page.refreshPending = false
        }
    }

    function requestCalendar(force) {
        if (!page.bangumi || page.bangumi.calendarBusy)
            return
        page.lastRequestAt = Date.now()
        page.refreshSucceeded = false
        page.refreshPending = force === true
        if (force)
            page.bangumi.refreshCalendar()
        else
            page.bangumi.loadCalendar()
    }

    function ensureLoaded(force) {
        if (!page.active || !page.bangumi)
            return
        if (force)
            page.requestCalendar(true)
        else if (page.lastRequestAt <= 0
                 || Date.now() - page.lastRequestAt >= 10 * 60 * 1000)
            page.requestCalendar(false)
    }

    function scrollToNow(force) {
        if (!boardFlick || !page.active)
            return
        if (!force && page.autoScrollDone)
            return
        if (!page.weekModel.hasTimed || page.weekModel.nowLineY < 0) {
            boardFlick.contentY = 0
            if (page.weekModel.totalCount > 0)
                page.autoScrollDone = true
            return
        }
        var maxY = Math.max(0, boardFlick.contentHeight - boardFlick.height)
        var target = page.weekModel.nowLineY - boardFlick.height * 0.42
        boardFlick.contentY = Math.max(0, Math.min(maxY, target))
        page.autoScrollDone = true
    }

    function emptyTitle() {
        if (page.hiddenTotalCount > 0)
            return "当前设置下没有可显示的番剧"
        if (page.hasBackendData && page.rawTotalCount === 0)
            return "本周暂无放送数据"
        if (!page.hasBackendData)
            return "暂无放送数据"
        return "本周没有可显示的放送"
    }

    function emptyDetail() {
        if (page.hiddenTotalCount > 0)
            return "在设置中开启显示 NSFW 内容，或稍后刷新。"
        if (page.hasBackendData && page.rawTotalCount === 0)
            return "稍后刷新；放送数据来自 AniList 与 bangumi-data，也会用 Bangumi 日历补齐。"
        if (!page.hasBackendData)
            return "稍后刷新，或检查网络与 Bangumi、AniList 服务状态。"
        return "稍后刷新看看。"
    }

    onActiveChanged: {
        if (page.active) {
            page.syncFromBackend()
            page.nowDate = new Date()
            page.ensureLoaded(false)
            if (!page.autoScrollDone)
                autoScrollTimer.restart()
        }
    }

    onWindowActiveChanged: {
        if (page.active && page.windowActive) {
            page.nowDate = new Date()
            page.ensureLoaded(false)
        }
    }

    onCalendarDaysChanged: {
        if (page.active && !page.autoScrollDone)
            autoScrollTimer.restart()
    }

    Connections {
        target: page.bangumi
        function onChanged() {
            if (page.active)
                page.syncFromBackend()
        }
    }

    Timer {
        interval: 60 * 1000
        repeat: true
        running: page.active && page.windowActive
        onTriggered: page.nowDate = new Date()
    }

    Timer {
        interval: 10 * 60 * 1000
        repeat: true
        running: page.active && page.windowActive
        onTriggered: {
            if (!page.bangumi || page.bangumi.calendarBusy)
                return
            page.requestCalendar(false)
        }
    }

    Timer {
        id: autoScrollTimer
        interval: 30
        repeat: false
        onTriggered: page.scrollToNow()
    }

    Timer {
        id: refreshSuccessTimer
        interval: 1800
        repeat: false
        onTriggered: page.refreshSucceeded = false
    }

    Component.onCompleted: {
        page.nowDate = new Date()
        page.syncFromBackend()
        page.lastBusy = page.bangumi ? page.bangumi.calendarBusy : false
        page.ensureLoaded(false)
        autoScrollTimer.restart()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.rightMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            spacing: theme.gapMd

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "时刻表"
                color: page.theme.textPrimary
                font.pixelSize: page.theme.fontDisplay
                font.bold: true
            }

            Flow {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                spacing: 6

                Rectangle {
                    height: 24
                    width: weekRangeLabel.implicitWidth + 18
                    radius: 12
                    color: page.theme.chipSurface

                    Text {
                        id: weekRangeLabel
                        anchors.centerIn: parent
                        text: page.weekModel.weekRangeText
                        color: page.theme.chipText
                        font.pixelSize: page.theme.fontCaption
                        font.bold: true
                        textFormat: Text.PlainText
                    }
                }

                Rectangle {
                    visible: !page.showSkeleton
                    height: 24
                    width: totalLabel.implicitWidth + 18
                    radius: 12
                    color: page.theme.selected
                    border.width: 1
                    border.color: Qt.rgba(page.theme.accent.r,
                                          page.theme.accent.g,
                                          page.theme.accent.b, 0.3)

                    Text {
                        id: totalLabel
                        anchors.centerIn: parent
                        text: "全周 " + page.totalCount + " 部排期"
                        color: page.theme.accentText
                        font.pixelSize: page.theme.fontCaption
                        font.bold: true
                        textFormat: Text.PlainText
                    }
                }

                Rectangle {
                    visible: page.showSkeleton
                    height: 24
                    width: 96
                    radius: 12
                    color: page.theme.chipSurface

                    Rectangle {
                        anchors.centerIn: parent
                        width: 62
                        height: 8
                        radius: 4
                        color: Qt.rgba(page.theme.textPrimary.r,
                                       page.theme.textPrimary.g,
                                       page.theme.textPrimary.b, 0.16)
                    }
                }

                Rectangle {
                    height: 24
                    width: todayLabel.implicitWidth + 18
                    radius: 12
                    color: "transparent"
                    border.width: 1
                    border.color: Qt.rgba(page.theme.accent.r,
                                          page.theme.accent.g,
                                          page.theme.accent.b, 0.6)

                    Text {
                        id: todayLabel
                        anchors.centerIn: parent
                        text: page.weekModel.todayChipText
                        color: page.theme.accentText
                        font.pixelSize: page.theme.fontCaption
                        font.bold: true
                        textFormat: Text.PlainText
                    }
                }

                Rectangle {
                    visible: page.hiddenTotalCount > 0
                    height: 24
                    width: hiddenLabel.implicitWidth + 18
                    radius: 12
                    color: page.theme.chipSurface

                    Text {
                        id: hiddenLabel
                        anchors.centerIn: parent
                        text: "已隐藏 " + page.hiddenTotalCount + " 部"
                        color: page.theme.textMuted
                        font.pixelSize: page.theme.fontCaption
                        textFormat: Text.PlainText
                    }
                }
            }

            RowLayout {
                Layout.alignment: Qt.AlignVCenter
                spacing: page.theme.gapMd

                Label {
                    visible: page.hasBackendData && page.errorText.length > 0
                    text: "部分数据刷新失败"
                    color: page.theme.danger
                    font.pixelSize: page.theme.fontCaption

                    HoverHandler {
                        id: refreshErrorHover
                    }

                    ToolTip.visible: refreshErrorHover.hovered
                    ToolTip.text: page.errorText
                    ToolTip.delay: 500
                }

                RowLayout {
                    visible: page.timedCount > 0 || page.untimedCount > 0
                    spacing: 10

                    Row {
                        visible: page.thisWeekCount > 0
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 4
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 7
                            height: 7
                            radius: 3.5
                            color: page.theme.textPrimary
                            opacity: 0.35
                        }
                        Text {
                            text: "已播"
                            color: page.theme.textMuted
                            font.pixelSize: page.theme.fontCaption
                        }
                    }

                    Row {
                        visible: page.thisWeekCount > 0
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 4
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 7
                            height: 7
                            radius: 3.5
                            color: "transparent"
                            border.width: 1.5
                            border.color: page.theme.danger
                        }
                        Text {
                            text: "播出中"
                            color: page.theme.textMuted
                            font.pixelSize: page.theme.fontCaption
                        }
                    }

                    Row {
                        visible: page.fixedSlotCount > 0
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 4
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 7
                            height: 7
                            radius: 1.5
                            color: page.theme.chipSurface
                            border.width: 1
                            border.color: page.theme.hairline
                        }
                        Text {
                            text: "固定档"
                            color: page.theme.textMuted
                            font.pixelSize: page.theme.fontCaption
                        }
                    }

                    Row {
                        visible: page.untimedCount > 0
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 4
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 7
                            height: 7
                            radius: 3.5
                            color: "transparent"
                            border.width: 1
                            border.color: page.theme.textMuted
                        }
                        Text {
                            text: "待定"
                            color: page.theme.textMuted
                            font.pixelSize: page.theme.fontCaption
                        }
                    }
                }

                Button {
                    id: nowButton
                    Layout.alignment: Qt.AlignVCenter
                    visible: page.weekModel.hasTimed
                    implicitWidth: 32
                    implicitHeight: 32
                    padding: 0
                    focusPolicy: Qt.NoFocus
                    hoverEnabled: true

                    Accessible.name: "定位到当前时间"
                    Accessible.role: Accessible.Button

                    ToolTip.visible: hovered
                    ToolTip.text: "定位到当前时间"
                    ToolTip.delay: 700

                    onClicked: page.scrollToNow(true)

                    contentItem: Item {
                        implicitWidth: 18
                        implicitHeight: 18

                        NavIcon {
                            anchors.centerIn: parent
                            width: 18
                            height: 18
                            name: "current-location"
                            color: page.theme.textPrimary
                        }
                    }

                    background: Rectangle {
                        radius: page.theme.radiusControl
                        color: nowButton.hovered || nowButton.down
                            ? page.theme.hover : "transparent"

                        Behavior on color {
                            ColorAnimation {
                                duration: page.theme.motionFast
                                easing.type: Easing.OutCubic
                            }
                        }
                    }
                }

                RefreshButton {
                    Layout.alignment: Qt.AlignVCenter
                    theme: page.theme
                    subject: "时刻表"
                    busy: page.calendarBusy
                    succeeded: page.refreshSucceeded
                    enabled: !page.calendarBusy
                    onClicked: page.ensureLoaded(true)
                }
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true

            Rectangle {
                id: board
                anchors.fill: parent
                visible: page.hasBackendData && page.totalCount > 0
                radius: page.theme.radiusCard
                color: page.boardColor
                border.width: 1
                border.color: page.theme.hairline
                clip: true

                Item {
                    id: boardHeader
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 1
                    height: page.headerHeight

                    Column {
                        x: page.boardPad
                        y: 9
                        width: page.timeAxisWidth
                        spacing: 1

                        Text {
                            anchors.right: parent.right
                            text: "时间"
                            color: page.theme.textSecondary
                            font.pixelSize: page.theme.fontCaption
                            font.bold: true
                        }

                        Text {
                            anchors.right: parent.right
                            text: "每格 30′"
                            color: page.theme.textMuted
                            font.pixelSize: Math.max(9, page.theme.fontCaption - 2)
                        }
                    }

                    Repeater {
                        model: page.weekModel.days

                        delegate: Item {
                            id: dayHeader
                            required property var modelData
                            required property int index

                            x: page.boardPad + page.timeAxisWidth
                                + index * page.timelineDayWidth
                            y: 0
                            width: page.timelineDayWidth
                            height: boardHeader.height

                            Rectangle {
                                anchors.fill: parent
                                color: dayHeader.modelData.today
                                    ? page.theme.selected : "transparent"
                            }

                            Rectangle {
                                x: 0
                                y: 0
                                width: 1
                                height: parent.height
                                color: page.theme.hairline
                                opacity: 0.65
                            }

                            Column {
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                anchors.leftMargin: 8
                                anchors.rightMargin: 4
                                anchors.topMargin: 8
                                anchors.bottomMargin: 6
                                spacing: 2

                                Row {
                                    spacing: 4

                                    Text {
                                        id: weekdayLabel
                                        text: dayHeader.modelData.label
                                        color: dayHeader.modelData.today
                                            ? page.theme.accentText
                                            : page.theme.textPrimary
                                        font.pixelSize: page.theme.fontBody
                                        font.bold: true
                                        textFormat: Text.PlainText
                                    }

                                    Text {
                                        anchors.baseline: weekdayLabel.baseline
                                        text: dayHeader.modelData.dateText
                                        color: page.theme.textMuted
                                        font.pixelSize: Math.max(9, page.theme.fontCaption - 1)
                                        textFormat: Text.PlainText
                                    }
                                }

                                Text {
                                    width: parent.width
                                    text: (dayHeader.modelData.today ? "今天 · " : "")
                                        + dayHeader.modelData.count + " 部"
                                    color: dayHeader.modelData.today
                                        ? page.theme.accentText : page.theme.textMuted
                                    font.pixelSize: Math.max(9, page.theme.fontCaption - 1)
                                    font.bold: dayHeader.modelData.today
                                    elide: Text.ElideRight
                                    textFormat: Text.PlainText
                                }
                            }
                        }
                    }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        height: 1
                        color: page.theme.hairline
                        opacity: 0.75
                    }
                }

                Item {
                    id: boardBody
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: boardHeader.bottom
                    anchors.bottom: parent.bottom
                    anchors.margins: 1
                    clip: true

                    Flickable {
                        id: boardFlick
                        anchors.fill: parent
                        clip: true
                        contentWidth: width
                        contentHeight: timelineContent.height + page.boardPad
                        boundsBehavior: Flickable.StopAtBounds
                        flickableDirection: Flickable.VerticalFlick
                        ScrollBar.vertical: KScrollBar { theme: page.theme }

                        Item {
                            id: timelineContent
                            width: boardFlick.width
                            height: rowsColumn.height

                            Item {
                                id: rowsColumn
                                width: parent.width
                                height: page.weekModel.contentHeight || 0

                                Repeater {
                                    model: page.weekModel.rows

                                    delegate: Item {
                                        id: timeRow
                                        required property var modelData
                                        required property int index

                                        width: rowsColumn.width
                                        height: timeRow.modelData.height
                                        y: timeRow.modelData.y

                                        Rectangle {
                                            visible: timeRow.index > 0
                                            x: page.boardPad
                                            y: 0
                                            width: Math.max(0,
                                                page.boardInnerWidth
                                                    - page.boardPad * 2)
                                            height: 1
                                            color: page.theme.hairline
                                            opacity: 0.55
                                        }

                                        Column {
                                            x: page.boardPad
                                            y: 8
                                            width: page.timeAxisWidth - 6
                                            spacing: 1

                                            Text {
                                                anchors.right: parent.right
                                                text: timeRow.modelData.label
                                                color: timeRow.modelData.isCurrent
                                                    ? page.theme.danger
                                                    : page.theme.textSecondary
                                                font.pixelSize: page.theme.fontCaption
                                                font.bold: timeRow.modelData.isCurrent
                                                    || timeRow.modelData.isUntimed
                                                font.family: "monospace"
                                                textFormat: Text.PlainText
                                            }

                                            Text {
                                                visible: timeRow.modelData.isUntimed
                                                anchors.right: parent.right
                                                text: "无时刻"
                                                color: page.theme.textMuted
                                                font.pixelSize: Math.max(9,
                                                    page.theme.fontCaption - 2)
                                                textFormat: Text.PlainText
                                            }
                                        }

                                        Repeater {
                                            model: timeRow.modelData.days

                                            delegate: Item {
                                                id: dayCell
                                                required property var modelData
                                                required property int index

                                                x: page.boardPad + page.timeAxisWidth
                                                    + index * page.timelineDayWidth
                                                y: 0
                                                width: page.timelineDayWidth
                                                height: timeRow.height

                                                Rectangle {
                                                    anchors.fill: parent
                                                    color: index === page.weekModel.todayIndex
                                                        ? (timeRow.modelData.isCurrent
                                                            ? page.theme.dangerSurface
                                                            : page.theme.selected)
                                                        : "transparent"
                                                }

                                                Rectangle {
                                                    x: 0
                                                    y: 0
                                                    width: 1
                                                    height: parent.height
                                                    color: page.theme.hairline
                                                    opacity: 0.55
                                                }

                                                Column {
                                                    x: 5
                                                    y: page.rowTopPad
                                                    width: Math.max(0, parent.width - 10)
                                                    spacing: page.chipGap

                                                    Repeater {
                                                        model: dayCell.modelData

                                                        delegate: Button {
                                                            id: chip
                                                            required property var modelData

                                                            readonly property var entry: modelData
                                                            readonly property var item:
                                                                entry && entry.item
                                                                    ? entry.item : ({})
                                                            readonly property string titleText:
                                                                page.itemTitle(item)
                                                            readonly property bool isLive:
                                                                entry.isToday
                                                                    && entry.state === "live"
                                                            readonly property bool isPast:
                                                                entry.isToday
                                                                    && entry.state === "past"
                                                            readonly property bool isFixedSlot:
                                                                entry.exact !== true
                                                            readonly property bool hidesNsfwCover:
                                                                item.nsfw === true
                                                                    && page.theme.nsfwBlur

                                                            width: parent.width
                                                            height: page.chipHeight
                                                            leftPadding: 4
                                                            rightPadding: 4
                                                            topPadding: 2
                                                            bottomPadding: 2
                                                            flat: true
                                                            hoverEnabled: true
                                                            focusPolicy: Qt.TabFocus

                                                            opacity: isPast ? 0.48 : 1.0

                                                            Accessible.role: Accessible.Button
                                                            Accessible.name:
                                                                page.chipAccessibleName(entry)
                                                            Accessible.onPressAction: chip.clicked()

                                                            ToolTip.visible: hovered
                                                            ToolTip.delay: 450
                                                            ToolTip.text: page.chipTooltip(entry)

                                                            onClicked: {
                                                                if (item.id > 0)
                                                                    page.openSubject(item.id)
                                                                else
                                                                    page.searchRequested(
                                                                        page.itemTitle(item))
                                                            }

                                                            background: Rectangle {
                                                                radius: 6
                                                                color: chip.isLive
                                                                    ? page.theme.dangerSurface
                                                                    : chip.isFixedSlot
                                                                        ? page.theme.chipSurface
                                                                        : page.theme.surfaceRaised
                                                                border.width: 1
                                                                border.color: chip.isLive
                                                                    ? page.theme.danger
                                                                    : chip.activeFocus
                                                                        ? page.theme.accent
                                                                        : chip.hovered
                                                                            ? Qt.rgba(
                                                                                page.theme.accent.r,
                                                                                page.theme.accent.g,
                                                                                page.theme.accent.b,
                                                                                0.55)
                                                                            : page.theme.hairline

                                                                Behavior on color {
                                                                    ColorAnimation {
                                                                        duration: page.theme.motionFast
                                                                    }
                                                                }
                                                            }

                                                            contentItem: RowLayout {
                                                                spacing: 4

                                                                Rectangle {
                                                                    Layout.preferredWidth: 20
                                                                    Layout.preferredHeight: 28
                                                                    Layout.alignment: Qt.AlignVCenter
                                                                    radius: 3
                                                                    color: page.theme.chipSurface
                                                                    clip: true

                                                                    Text {
                                                                        anchors.centerIn: parent
                                                                        visible: !posterImage.visible
                                                                        text: page.posterGlyph(chip.item)
                                                                        color: page.theme.textSecondary
                                                                        font.pixelSize: 11
                                                                        font.bold: true
                                                                        textFormat: Text.PlainText
                                                                    }

                                                                    Image {
                                                                        id: posterImage
                                                                        anchors.fill: parent
                                                                        visible: status === Image.Ready
                                                                        source: chip.item.cover
                                                                            && !chip.hidesNsfwCover
                                                                            ? chip.item.cover : ""
                                                                        sourceSize.width: 40
                                                                        sourceSize.height: 56
                                                                        asynchronous: true
                                                                        cache: true
                                                                        fillMode: Image.PreserveAspectCrop
                                                                        horizontalAlignment: Image.AlignHCenter
                                                                        verticalAlignment: Image.AlignVCenter
                                                                    }

                                                                    Rectangle {
                                                                        anchors.fill: parent
                                                                        radius: 3
                                                                        color: "transparent"
                                                                        border.width: 1
                                                                        border.color: Qt.rgba(0, 0, 0, 0.14)
                                                                    }
                                                                }

                                                                Text {
                                                                    Layout.fillWidth: true
                                                                    Layout.fillHeight: true
                                                                    text: chip.titleText
                                                                    color: chip.isFixedSlot
                                                                        ? page.theme.textSecondary
                                                                        : page.theme.textPrimary
                                                                    font.pixelSize: page.theme.fontCaption
                                                                    font.bold: chip.isLive
                                                                    wrapMode: Text.Wrap
                                                                    maximumLineCount: 2
                                                                    elide: Text.ElideRight
                                                                    verticalAlignment: Text.AlignVCenter
                                                                    lineHeight: 1.05
                                                                    textFormat: Text.PlainText
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            Rectangle {
                                id: nowLine
                                visible: page.weekModel.hasTimed
                                    && page.weekModel.nowLineY >= 0
                                x: page.boardPad + page.timeAxisWidth
                                y: page.weekModel.nowLineY
                                width: Math.max(0, timelineContent.width - x
                                    - page.boardPad)
                                height: 2
                                radius: 1
                                color: page.theme.danger
                                opacity: 0.9
                                z: 4
                            }

                            Rectangle {
                                id: nowPill
                                visible: nowLine.visible
                                x: page.boardPad
                                y: Math.max(0, page.weekModel.nowLineY - height / 2)
                                width: Math.max(page.timeAxisWidth,
                                    nowPillText.implicitWidth + 12)
                                height: 18
                                radius: 9
                                color: page.theme.danger
                                z: 5

                                Text {
                                    id: nowPillText
                                    anchors.centerIn: parent
                                    text: "现在 " + page.nowLabel
                                    color: page.liveTextColor
                                    font.pixelSize: Math.max(9,
                                        page.theme.fontCaption - 2)
                                    font.bold: true
                                    font.family: "monospace"
                                    textFormat: Text.PlainText
                                }
                            }

                            Rectangle {
                                visible: nowLine.visible
                                x: page.boardPad + page.timeAxisWidth
                                    + (page.weekModel.todayIndex + 0.5)
                                        * page.timelineDayWidth - 5
                                y: page.weekModel.nowLineY - 4
                                width: 10
                                height: 10
                                radius: 5
                                color: page.theme.danger
                                border.width: 2
                                border.color: page.theme.surfaceRaised
                                z: 6
                            }
                        }
                    }
                }
            }

            AiringScheduleSkeleton {
                anchors.fill: parent
                visible: page.showSkeleton
                theme: page.theme
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: page.showError
                title: "加载失败"
                detail: page.errorText
                actionText: "重试"
                onAction: page.ensureLoaded(true)
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: page.showEmpty
                title: page.emptyTitle()
                detail: page.emptyDetail()
                actionText: "刷新"
                onAction: page.ensureLoaded(true)
            }
        }
    }
}

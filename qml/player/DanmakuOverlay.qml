import QtQuick

// 弹幕渲染层：只负责按视频时间计算位置与轨道，不拦截鼠标事件。
// 输入 comments 来自 Danmaku.commentsJson，字段：timeMs / mode / color / text。
Item {
    id: overlay

    property var comments: []
    property real position: 0
    property bool playing: false
    property real playbackRate: 1.0
    property int offsetMs: 0
    property int fontSize: 34
    property int opacityPercent: 90
    property int areaPercent: 40
    property int scrollSeconds: 8
    property string blockedWords: ""
    property real topInset: 8
    property real bottomInset: 72
    property bool active: false
    property int poolSize: 96

    clip: true
    enabled: false
    visible: active && scheduleCount > 0

    property var schedule: []
    property int scheduleCount: 0
    property var activeItems: []
    property int cursor: 0
    property real lastTime: -1
    property real anchorPos: 0
    property real anchorMono: 0
    property int shownCount: 0

    Timer {
        interval: 16
        repeat: true
        running: overlay.active && overlay.playing && overlay.scheduleCount > 0
        onTriggered: overlay.tick()
    }

    Item {
        id: layer

        anchors.fill: parent
        opacity: Math.max(0, Math.min(1, overlay.opacityPercent / 100))

        Repeater {
            id: pool

            model: overlay.poolSize

            Text {
                visible: false
                textFormat: Text.PlainText
                wrapMode: Text.NoWrap
                style: Text.Outline
                styleColor: "#CC000000"
                color: "#FFFFFF"
                font.pixelSize: 24
                font.weight: Font.Medium
            }
        }
    }

    function validColor(value) {
        return /^#[0-9a-fA-F]{6}$/.test(String(value || "")) ? String(value) : "#FFFFFF"
    }

    function isBlocked(text, words) {
        if (words.length === 0)
            return false
        var lower = text.toLowerCase()
        for (var i = 0; i < words.length; ++i) {
            if (lower.indexOf(words[i]) >= 0)
                return true
        }
        return false
    }

    function estimateWidth(text, px) {
        var units = 0
        for (var i = 0; i < text.length; ++i) {
            var code = text.charCodeAt(i)
            if (code >= 0x2E80)
                units += 1.0
            else if (code >= 0x20 && code < 0x7F)
                units += (code === 0x20 ? 0.32 : 0.56)
            else
                units += 0.86
        }
        return Math.max(px, Math.ceil(units * px))
    }

    function hidePool() {
        for (var i = 0; i < shownCount; ++i) {
            var item = pool.itemAt(i)
            if (item)
                item.visible = false
        }
        shownCount = 0
    }

    function rebuild() {
        hidePool()
        activeItems = []
        cursor = 0
        lastTime = -1
        schedule = []
        scheduleCount = 0
        if (!active || width <= 1 || height <= 1 || !comments || comments.length === 0)
            return

        var w = width
        var h = height
        var basePx = Math.max(12, Math.round(fontSize * h / 1080))
        var laneH = Math.max(18, Math.round(basePx * 1.42))
        var top = Math.max(0, topInset)
        var bottom = Math.max(0, bottomInset)
        var available = Math.max(laneH, Math.floor(h - top - bottom))
        var scrollArea = Math.max(laneH, Math.floor(available * Math.max(10, Math.min(100, areaPercent)) / 100))
        var scrollLanes = Math.max(1, Math.floor(scrollArea / laneH))
        var staticArea = Math.max(laneH, Math.floor(Math.min(available, h * 0.36)))
        var staticLanes = Math.max(1, Math.floor(staticArea / laneH))
        var speed = Math.max(w, 80) / Math.max(3, scrollSeconds)
        var gap = Math.max(8, Math.round(basePx * 0.55))
        var staticSeconds = 4.5

        var blocked = String(blockedWords || "").split(/[\n,，]+/)
        var words = []
        for (var bi = 0; bi < blocked.length; ++bi) {
            var word = blocked[bi].trim().toLowerCase()
            if (word.length > 0)
                words.push(word)
        }

        var scrollLastStart = []
        var scrollLastWidth = []
        var topEnd = []
        var bottomEnd = []
        for (var li = 0; li < scrollLanes; ++li) {
            scrollLastStart.push(-1000000)
            scrollLastWidth.push(0)
        }
        for (var si = 0; si < staticLanes; ++si) {
            topEnd.push(-1000000)
            bottomEnd.push(-1000000)
        }

        var list = comments.slice()
        list.sort(function (a, b) {
            return Number(a && a.timeMs || 0) - Number(b && b.timeMs || 0)
        })

        for (var ci = 0; ci < list.length; ++ci) {
            var comment = list[ci]
            if (!comment)
                continue
            var start = Number(comment.timeMs) / 1000
            if (!isFinite(start) || start < 0)
                continue
            var rawText = String(comment.text || "").trim()
            if (rawText.length === 0)
                continue
            if (rawText.length > 120)
                rawText = rawText.substring(0, 120)
            if (isBlocked(rawText, words))
                continue
            var textWidth = estimateWidth(rawText, basePx)
            var color = validColor(comment.color)
            var mode = String(comment.mode || "scroll")

            if (mode === "top" || mode === "bottom") {
                var lane = -1
                var ends = mode === "top" ? topEnd : bottomEnd
                for (var tl = 0; tl < staticLanes; ++tl) {
                    if (start >= ends[tl]) {
                        lane = tl
                        break
                    }
                }
                if (lane < 0)
                    continue
                ends[lane] = start + staticSeconds
                var y = mode === "top"
                    ? top + lane * laneH
                    : h - bottom - (lane + 1) * laneH
                schedule.push({
                    start: start,
                    end: start + staticSeconds,
                    mode: mode,
                    x: Math.max(0, (w - textWidth) / 2),
                    y: y,
                    width: textWidth,
                    text: rawText,
                    color: color,
                    px: basePx,
                    speed: 0
                })
                continue
            }

            var scrollLane = -1
            for (var sl = 0; sl < scrollLanes; ++sl) {
                var clear = (start - scrollLastStart[sl]) * speed >= scrollLastWidth[sl] + gap
                if (clear) {
                    scrollLane = sl
                    break
                }
            }
            if (scrollLane < 0)
                continue
            scrollLastStart[scrollLane] = start
            scrollLastWidth[scrollLane] = textWidth
            var duration = (w + textWidth) / speed
            schedule.push({
                start: start,
                end: start + duration,
                mode: "scroll",
                x: 0,
                y: top + scrollLane * laneH,
                width: textWidth,
                text: rawText,
                color: color,
                px: basePx,
                speed: speed
            })
        }

        scheduleCount = schedule.length
        anchorPos = position
        anchorMono = Date.now()
        lastTime = -1
        tick()
    }

    function rebuildActiveAt(time) {
        activeItems = []
        var low = 0
        var high = schedule.length
        while (low < high) {
            var mid = Math.floor((low + high) / 2)
            if (schedule[mid].start <= time)
                low = mid + 1
            else
                high = mid
        }
        cursor = low
        for (var i = 0; i < cursor; ++i) {
            if (schedule[i].end > time)
                activeItems.push(schedule[i])
        }
    }

    function advanceActive(time) {
        while (cursor < schedule.length && schedule[cursor].start <= time) {
            var entry = schedule[cursor]
            cursor += 1
            if (entry.end > time)
                activeItems.push(entry)
        }
        if (activeItems.length === 0)
            return
        var kept = []
        for (var i = 0; i < activeItems.length; ++i) {
            if (activeItems[i].end > time)
                kept.push(activeItems[i])
        }
        activeItems = kept
    }

    function renderActive(time) {
        var count = Math.min(activeItems.length, poolSize)
        var w = width
        for (var i = 0; i < count; ++i) {
            var entry = activeItems[i]
            var item = pool.itemAt(i)
            if (!item) {
                count = i
                break
            }
            var x = entry.mode === "scroll"
                ? w - entry.speed * (time - entry.start)
                : entry.x
            if (item.text !== entry.text) {
                item.text = entry.text
            }
            if (item.color !== entry.color)
                item.color = entry.color
            if (item.font.pixelSize !== entry.px)
                item.font.pixelSize = entry.px
            item.x = x
            item.y = entry.y
            item.visible = true
        }
        for (var j = count; j < shownCount; ++j) {
            var hidden = pool.itemAt(j)
            if (hidden)
                hidden.visible = false
        }
        shownCount = count
    }

    function tick() {
        if (!active || schedule.length === 0) {
            hidePool()
            activeItems = []
            return
        }
        var now = Date.now()
        var time = anchorPos
        if (playing)
            time += Math.max(0, (now - anchorMono) / 1000) * Math.max(0.1, playbackRate)
        // 正数偏移让弹幕延后出现（与面板里的「+ 秒」语义一致）。
        time -= offsetMs / 1000

        if (lastTime < 0 || time < lastTime - 0.6 || time > lastTime + 2.0) {
            rebuildActiveAt(time)
        } else {
            advanceActive(time)
        }
        lastTime = time
        renderActive(time)
    }

    onCommentsChanged: rebuild()
    onActiveChanged: {
        if (active) {
            rebuild()
        } else {
            hidePool()
            activeItems = []
            schedule = []
            scheduleCount = 0
        }
    }
    onWidthChanged: rebuild()
    onHeightChanged: rebuild()
    onFontSizeChanged: rebuild()
    onAreaPercentChanged: rebuild()
    onScrollSecondsChanged: rebuild()
    onBlockedWordsChanged: rebuild()
    onTopInsetChanged: rebuild()
    onBottomInsetChanged: rebuild()
    onOffsetMsChanged: {
        lastTime = -1
        if (active)
            tick()
    }
    onPositionChanged: {
        anchorPos = position
        anchorMono = Date.now()
        if (active)
            tick()
    }
    onPlayingChanged: {
        anchorPos = position
        anchorMono = Date.now()
        if (active)
            tick()
    }
    onPlaybackRateChanged: {
        anchorPos = position
        anchorMono = Date.now()
    }

    Component.onCompleted: {
        anchorPos = position
        anchorMono = Date.now()
        rebuild()
    }
}

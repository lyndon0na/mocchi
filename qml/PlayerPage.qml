import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Shapes

import io.ani 1.0

Item {
    id: page

    property var backend
    property var theme
    property var episodePage: null
    property var playContext: null
    property var bangumi: null
    property bool active: false
    property bool isFullscreen: false
    signal back()
    signal toggleFullscreen()
    signal retrySearchRequested()
    signal chooseSourceRequested()
    signal sourceSearchRequested()
    signal backgroundDownloadRequested()
    signal nextPlayRequested(var item)
    signal episodePlayRequested(var item)

    property string currentVideo: ""
    property bool chromeVisible: true
    property string lastSourcesJson: ""
    property var sources: []
    property var sourceMenuAnchor: null
    readonly property real sourceMenuPreferredWidth: {
        var itemPadding = page.theme.gapSm * 2
        var markerWidth = 32
        var widest = sourceMetrics.advanceWidth("换下一个源") + itemPadding
        for (var i = 0; i < page.sources.length; ++i) {
            var label = page.sources[i].label || ""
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
        if (episodePage && playContext && playContext.subjectId > 0
                && episodePage.subjectId !== playContext.subjectId)
            episodePage.ensureSubject(playContext.subjectId)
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
    // 悬停目标与“由悬停展开”的菜单：后者在鼠标移出后自动收起；
    // 点击展开的菜单仍保持原来的常驻行为。
    property string hoverMenuTarget: ""
    property string hoverMenuOpened: ""
    property string hoverMenuInside: ""
    property int speedPercent: 100
    property string osdText: ""
    property var chapters: []
    property string lastCacheRangesJson: ""
    property var cacheRanges: []
    property int hoveredChapter: -1
    property real chapterHoverX: 0
    property real chapterTipY: 0

    readonly property bool menuOpen: trackMenu.opened
    readonly property bool overlayOpen: volumeOpen || speedOpen || subStyleOpen
                                        || menuOpen || sourceMenu.opened || moreMenu.opened
    readonly property bool chromePinned: backend === null || !backend.hasVideo
        || backend.paused || backend.ended
        || seekSlider.pressed || volumeOpen || speedOpen || subStyleOpen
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
        if (backend.btActive && !backend.hasVideo)
            return backend.btStatus
        if (backend.hasVideo && backend.fileName.length > 0
                && backend.fileName !== backend.title)
            return backend.fileName
        return backend.hasVideo ? backend.status : ""
    }

    function refreshSources() {
        if (backend === null)
            return
        if (episodeSearchBusy)
            return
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

    function refreshChapters() {
        if (backend === null) {
            chapters = []
            return
        }
        try {
            var value = JSON.parse(backend.chaptersJson() || "[]")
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
        nextTimer.stop()
        pendingNext = null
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
        if (backend === null)
            return
        refreshSources()
        refreshCacheRanges()
        syncEpisodeContext()
        if (!page.speedOpen)
            page.speedPercent = Math.round(backend.speed * 100)
        if (page.active)
            refreshChapters()
    }

    // 从“继续观看”进入播放器时，详情页可能还停在上一条目；
    // 这里按播放上下文把详情页切到当前番剧，右侧面板才能列出本篇。
    function syncEpisodeContext() {
        if (backend === null || episodePage === null)
            return
        var id = contextSubjectId
        if (id > 0 && episodePage.subjectId !== id)
            episodePage.ensureSubject(id)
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

    function chapterLabel(chapter, index) {
        if (!chapter)
            return ""
        var title = chapter.title ? chapter.title.trim() : ""
        return title.length > 0 ? title : qsTr("第 %1 章").arg(index + 1)
    }

    function updateChapterHover(x) {
        chapterHoverX = x
        chapterTipY = seekSlider.mapToItem(page, 0, seekSlider.height / 2).y
        if (x < 0 || backend === null || backend.duration <= 0 || seeking
                || overlayOpen || chapters.length === 0) {
            hoveredChapter = -1
            return
        }
        var usable = seekSlider.availableWidth
        if (usable <= 0) {
            hoveredChapter = -1
            return
        }
        var left = seekSlider.mapToItem(page, seekSlider.leftPadding, 0).x
        var nearest = -1
        var best = 6
        for (var i = 0; i < chapters.length; ++i) {
            var time = chapters[i].time
            if (time <= 0.5 || time >= backend.duration)
                continue
            var distance = Math.abs(left + time / backend.duration * usable - x)
            if (distance <= 6 && distance < best) {
                best = distance
                nearest = i
            }
        }
        hoveredChapter = nearest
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
        trackMenu.close()
        sourceMenu.close()
        moreMenu.close()
        subStyleOpen = true
        page.showChrome()
    }

    function showSourceMenu() {
        if (backend === null)
            return
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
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
        if (trackMenu.opened || sourceMenu.opened || moreMenu.opened)
            return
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

    /// 点击浮层外部：先收起音量 / 倍速 / 字幕样式，不顺手暂停或切全屏。
    function closeFloatingPanels() {
        page.cancelHoverMenu()
        if (!volumeOpen && !speedOpen && !subStyleOpen)
            return false
        volumeOpen = false
        speedOpen = false
        subStyleOpen = false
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

        padding: page.theme.gapSm
        spacing: page.theme.gapSm

        property bool elideText: false

        FontMetrics {
            id: itemMetrics
            font: control.font
        }

        contentItem: IconLabel {
            spacing: control.spacing
            display: control.display
            icon.name: control.icon.name
            icon.width: 20
            icon.height: 20
            icon.color: control.enabled ? page.theme.mediaText : page.theme.mediaTextMuted
            text: control.elideText
                ? itemMetrics.elidedText(control.text, Text.ElideRight,
                    Math.max(0, control.availableWidth
                        - ((control.icon.name || "").length > 0
                            ? control.icon.width + control.spacing : 0)))
                : control.text
            font: control.font
            color: control.enabled ? page.theme.mediaText : page.theme.mediaTextMuted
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
            implicitHeight: 30
            radius: page.theme.radiusControl
            color: control.down
                ? page.theme.mediaPressed
                : (control.highlighted ? page.theme.mediaHover : "transparent")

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
        enabled: page.active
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

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "打开本地文件，或粘贴磁力链接开始观看"
                    color: page.theme.videoTextMuted
                    font.pixelSize: 12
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

        Column {
            anchors.centerIn: parent
            spacing: 10
            visible: page.episodeSearchBusy && !page.backend.hasVideo

            ChromeSpinner {
                anchors.horizontalCenter: parent.horizontalCenter
                running: parent.visible
            }

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                text: page.episodeSearchMessage
                color: page.theme.chromeTextMuted
                font.pixelSize: 12
            }
        }

        Column {
            anchors.centerIn: parent
            width: Math.min(parent.width - 48, 440)
            spacing: 10
            visible: page.episodeSearchFailed
                     && !page.backend.hasVideo
                     && !page.backend.resolving && !page.backend.btActive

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

        Column {
            anchors.centerIn: parent
            spacing: 10
            visible: (page.backend.btActive || page.backend.resolving) && !page.backend.hasVideo

            ChromeSpinner {
                anchors.horizontalCenter: parent.horizontalCenter
                running: parent.visible
            }

            ProgressBar {
                id: btProgressBar
                anchors.horizontalCenter: parent.horizontalCenter
                width: 220
                from: 0
                to: 1
                value: page.backend.btProgress
                visible: page.backend.btActive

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

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                text: page.backend.resolving
                    ? page.backend.resolveStatus
                    : page.backend.btStatus
                color: page.theme.chromeTextMuted
                font.pixelSize: 12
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
        theme: page.theme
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
            if (page.backend !== null)
                page.backend.playSource(index)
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
            if (!page.backend.ended)
                page.cancelNext()
        }
    }

    Component.onCompleted: {
        refreshSources()
        refreshChapters()
        refreshCacheRanges()
        speedPercent = Math.round(backend.speed * 100)
        syncEpisodeContext()
    }

    onActiveChanged: {
        if (active) {
            page.showChrome()
            page.refreshChapters()
            page.speedPercent = Math.round(page.backend.speed * 100)
            page.syncEpisodeContext()
        } else {
            page.cancelNext()
            page.cancelHoverMenu()
            page.chromeVisible = true
            page.volumeOpen = false
            page.speedOpen = false
            page.subStyleOpen = false
            hideTimer.stop()
            trackMenu.close()
        }
    }

    onVolumeOpenChanged: if (!volumeOpen) page.noteMenuClosed()
    onSpeedOpenChanged: if (!speedOpen) page.noteMenuClosed()

    onEpisodePageChanged: {
        if (page.active)
            page.syncEpisodeContext()
    }

    onEpisodeSearchBusyChanged: {
        if (!page.episodeSearchBusy || page.backend === null)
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
            anchors.topMargin: page.theme.gapLg
            anchors.bottomMargin: page.theme.gapMd
            spacing: page.theme.gapMd

            PlayerIconButton {
                theme: page.theme
                iconName: "skip-back"
                iconOpacity: 0.9
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("快退 10 秒")
                onClicked: {
                    page.closeFloatingPanels()
                    page.seekBy(-10)
                }
            }

            PlayerIconButton {
                theme: page.theme
                iconName: page.backend.paused ? "play" : "pause"
                iconFilled: true
                iconSize: 20
                iconOpacity: 1
                enabled: page.backend.hasVideo
                Accessible.name: page.backend.paused ? qsTr("继续播放") : qsTr("暂停")
                onClicked: {
                    page.closeFloatingPanels()
                    page.backend.ended
                        ? page.backend.replay() : page.backend.togglePause()
                }
            }

            PlayerIconButton {
                theme: page.theme
                iconName: "skip-forward"
                iconOpacity: 0.9
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("快进 10 秒")
                onClicked: {
                    page.closeFloatingPanels()
                    page.seekBy(10)
                }
            }

            Label {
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
                        page.updateChapterHover(local.x)
                    }
                    onHoveredChanged: if (!hovered) page.updateChapterHover(-1)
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
                text: page.clockText(page.backend.duration)
                color: page.theme.mediaText
                font.pixelSize: page.theme.fontMeta
                font.features: ({ "tnum": 1 })
            }

            Rectangle {
                id: speedButton
                implicitWidth: 44
                implicitHeight: 30
                radius: page.theme.radiusSmall
                color: speedHover.containsMouse ? page.theme.mediaHover : "transparent"
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("播放速度 %1").arg(page.speedLabel(page.speedPercent))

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
                    opacity: page.speedPercent === 100 ? 0.75 : 1
                    font.pixelSize: page.theme.fontMeta
                    font.weight: page.speedPercent === 100 ? Font.Normal : Font.Medium
                }
            }

            PlayerIconButton {
                id: audioButton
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
                theme: page.theme
                iconName: "subtitle"
                iconOpacity: 0.9
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("字幕")
                onHoveredChanged: page.updateMenuHover("sub", hovered)
                onClicked: page.openTrackMenu("sub", subtitleButton)
            }

            PlayerIconButton {
                id: volumeButton
                theme: page.theme
                iconName: page.volumeIconName()
                iconOpacity: 1
                enabled: page.backend.hasVideo
                Accessible.name: qsTr("音量控制")
                onHoveredChanged: page.updateMenuHover("volume", hovered)
                onClicked: page.toggleVolumePanel()
            }

            PlayerIconButton {
                theme: page.theme
                iconName: page.isFullscreen ? "minimize" : "maximize"
                iconOpacity: 1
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
        id: chapterTip

        readonly property var chapter: page.hoveredChapter >= 0
                                       && page.hoveredChapter < page.chapters.length
                                       ? page.chapters[page.hoveredChapter] : null
        readonly property bool shown: chapter !== null && !page.seeking
                                      && !page.overlayOpen && page.osdText.length === 0
        y: Math.round(page.chapterTipY - height - page.theme.gapMd)
        width: tipLabel.implicitWidth + page.theme.gapXl
        height: 32
        radius: page.theme.radiusControl
        color: page.theme.mediaSurface
        visible: shown
        z: 7
        x: Math.max(page.theme.gapSm, Math.min(videoArea.width - width - page.theme.gapSm,
                                                page.chapterHoverX - width / 2))

        Label {
            id: tipLabel
            anchors.centerIn: parent
            text: chapterTip.chapter
                  ? page.chapterLabel(chapterTip.chapter, page.hoveredChapter) + " · "
                    + page.clockText(chapterTip.chapter.time)
                  : ""
            color: page.theme.mediaText
            font.pixelSize: page.theme.fontMeta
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
            onTriggered: page.backend.playNextSource()
        }

        Repeater {
            model: page.sources

            delegate: PlayerMenuItem {
                required property var modelData

                text: modelData.label
                elideText: true
                checkable: true
                checked: modelData.active
                onTriggered: page.backend.playSource(modelData.index)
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
            enabled: page.backend.hasVideo || page.backend.btActive || page.backend.resolving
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

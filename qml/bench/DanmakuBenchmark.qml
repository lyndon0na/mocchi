import QtQuick

import io.mocchi 1.0

Window {
    id: root

    property string benchMode: argument("--bench-mode", "blank")
    property string benchContent: argument("--bench-content", "empty")
    property int benchWidth: Math.max(320, Number(argument("--bench-width", "1920")))
    property int benchHeight: Math.max(240, Number(argument("--bench-height", "1080")))
    property int benchHz: Math.max(1, Number(argument("--bench-hz", "60")))
    property int benchSeconds: Math.max(1, Number(argument("--bench-seconds", "6")))
    property int benchWarmupMs: Math.max(100, Number(argument("--bench-warmup-ms", "1500")))
    property int benchTier: Math.max(0, Number(argument("--bench-tier", "0")))
    property int benchFontSize: Math.max(12, Number(argument("--bench-font-size", "16")))
    property bool benchFullscreen: argument("--bench-fullscreen", "0") === "1"
    property string videoPath: argument("--bench-video", "")
    property string outputPath: argument("--bench-output", "")
    property string screenshotPath: argument("--bench-screenshot", "")
    property string resizeMode: argument("--bench-resize-mode", "none")
    property int resizeIntervalMs: Math.max(8, Number(argument("--bench-resize-interval", "32")))
    property real startPosition: 4.0
    readonly property bool usesCppRenderer:
        benchMode === "new" || benchMode === "text" || benchMode === "sdf"
    readonly property int rendererMode: benchMode === "text" ? 0 : 1

    property var syntheticComments: []
    property bool ready: false
    property bool measuring: false
    property bool videoReadyAtWarmup: false
    property int videoWaitTicks: 0
    property int activeSampleCount: 0
    property int activeSampleSum: 0
    property int activeSampleMax: 0
    property int resizeActionCount: 0
    property int resizeStep: 0

    width: benchWidth
    height: benchHeight
    visible: true
    color: "transparent"
    title: "Mocchi Danmaku Benchmark"
    flags: Qt.Window | Qt.FramelessWindowHint
    visibility: benchFullscreen ? Window.FullScreen : Window.Windowed

    function argument(name, fallback) {
        var args = Qt.application.arguments
        for (var i = 0; i < args.length; ++i) {
            if (args[i] === name && i + 1 < args.length)
                return args[i + 1]
            if (String(args[i]).indexOf(name + "=") === 0)
                return String(args[i]).slice(name.length + 1)
        }
        return fallback
    }

    function applyStressStyle() {
        danmaku.setEnabled(true)
        danmaku.setBilibiliEnabled(true)
        danmaku.setBahamutEnabled(false)
        danmaku.setFontSize(benchFontSize)
        danmaku.setOpacity(90)
        danmaku.setAreaPercent(100)
        danmaku.setScrollSeconds(3)
        danmaku.setBlockedWords("")
        danmaku.setOffsetMs(0)
    }

    function startScene() {
        videoReadyAtWarmup = false
        videoWaitTicks = 0
        if (benchMode !== "blank") {
            applyStressStyle()
            danmaku.setLayoutViewport(root.width, root.height, 8, 56)
            danmaku.loadSynthetic(benchTier, startPosition + benchSeconds + 6.0, 20261230)
            syntheticComments = JSON.parse(danmaku.commentsJson || "[]")
        }
        if (benchContent === "video" && videoPath.length > 0) {
            backend.openFile(videoPath, "")
            videoReadyTimer.start()
            return
        }
        ready = true
        warmupTimer.restart()
    }

    function checkVideoReady() {
        videoWaitTicks += 1
        var layerReady = videoLayer.item !== null && videoLayer.item !== undefined
                && videoLayer.item.hasFrame && backend.hasVideo
        if (layerReady || videoWaitTicks >= 120) {
            videoReadyTimer.stop()
            videoReadyAtWarmup = layerReady
            ready = true
            warmupTimer.restart()
        }
    }

    function beginMeasure() {
        measuring = true
        activeSampleCount = 0
        activeSampleSum = 0
        activeSampleMax = 0
        resizeActionCount = 0
        resizeStep = 0
        if (resizeMode !== "none") {
            root.visibility = Window.Windowed
            root.width = benchWidth
            root.height = benchHeight
        }
        probe.reset()
        probe.running = true
        stopTimer.restart()
    }

    function resizeWindow() {
        resizeActionCount += 1
        if (resizeMode === "burst") {
            resizeStep += 1
            var compact = (resizeStep % 2) === 1
            root.width = compact ? Math.max(640, Math.floor(benchWidth * 0.82)) : benchWidth
            root.height = compact ? Math.max(420, Math.floor(benchHeight * 0.82)) : benchHeight
            return
        }
        if (resizeMode === "size") {
            resizeStep += 1
            var compactSize = (resizeStep % 2) === 1
            root.width = compactSize ? Math.max(640, Math.floor(benchWidth * 0.82)) : benchWidth
            root.height = compactSize ? Math.max(420, Math.floor(benchHeight * 0.82)) : benchHeight
            return
        }
        if (resizeMode === "fullscreen") {
            if (root.visibility === Window.FullScreen) {
                root.visibility = Window.Windowed
                root.width = benchWidth
                root.height = benchHeight
            } else {
                root.visibility = Window.FullScreen
            }
        }
    }

    function sampleActive() {
        var count = 0
        if (usesCppRenderer)
            count = newOverlay.renderedActiveCount()
        else if (benchMode === "legacy")
            count = legacyOverlay.shownCount
        activeSampleCount += 1
        activeSampleSum += count
        activeSampleMax = Math.max(activeSampleMax, count)
    }

    function finishMeasure() {
        measuring = false
        probe.running = false
        var metrics = JSON.parse(probe.reportJson())
        var rendered = 0
        if (usesCppRenderer)
            rendered = newOverlay.renderedActiveCount()
        else if (benchMode === "legacy")
            rendered = Math.min(96, danmaku.layoutMaxActive)
        var scenario = {
            "mode": benchMode,
            "rendererMode": rendererMode,
            "content": benchContent,
            "requestedWidth": benchWidth,
            "requestedHeight": benchHeight,
            "windowWidth": root.width,
            "windowHeight": root.height,
            "targetHz": benchHz,
            "measureSeconds": benchSeconds,
            "warmupMs": benchWarmupMs,
            "tier": benchTier,
            "startPosition": startPosition,
            "stressStyle": {
                "fontSize": benchFontSize,
                "areaPercent": 100,
                "scrollSeconds": 3,
                "topInset": 8,
                "bottomInset": 56
            },
            "layoutItemCount": danmaku.layoutItemCount,
            "layoutMaxActive": danmaku.layoutMaxActive,
            "renderedActiveAtEnd": rendered,
            "renderedActiveSampleCount": activeSampleCount,
            "renderedActiveMean": activeSampleCount > 0
                ? activeSampleSum / activeSampleCount : 0,
            "renderedActiveMax": activeSampleMax,
            "resizeMode": resizeMode,
            "resizeIntervalMs": resizeIntervalMs,
            "resizeActionCount": resizeActionCount,
            "legacyPoolLimit": 96,
            "videoHasVideo": backend.hasVideo,
            "videoHasFrame": videoLayer.item ? videoLayer.item.hasFrame : false,
            "videoReadyAtWarmup": videoReadyAtWarmup
        }
        var payload = {
            "scenario": scenario,
            "metrics": metrics
        }
        var text = JSON.stringify(payload, null, 2)
        if (outputPath.length > 0)
            probe.writeTextFile(outputPath, text)
        else
            console.log("MOCHI_BENCH_RESULT " + text)
        if (screenshotPath.length > 0)
            probe.grabWindowToPng(screenshotPath)
        quitTimer.restart()
    }

    Timer {
        id: initTimer
        interval: 150
        running: true
        onTriggered: root.startScene()
    }

    Timer {
        id: videoReadyTimer
        interval: 50
        repeat: true
        onTriggered: root.checkVideoReady()
    }

    Timer {
        id: warmupTimer
        interval: root.benchWarmupMs
        onTriggered: root.beginMeasure()
    }

    Timer {
        id: stopTimer
        interval: root.benchSeconds * 1000
        onTriggered: root.finishMeasure()
    }

    Timer {
        interval: root.resizeIntervalMs
        repeat: true
        running: root.measuring && root.resizeMode !== "none"
        onTriggered: root.resizeWindow()
    }

    Timer {
        interval: 100
        repeat: true
        running: root.measuring
        onTriggered: root.sampleActive()
    }

    Timer {
        id: quitTimer
        interval: 120
        onTriggered: Qt.quit()
    }

    Timer {
        interval: 100
        repeat: true
        running: root.benchContent === "video" && root.ready
        onTriggered: backend.tick()
    }

    Player {
        id: backend
    }

    Danmaku {
        id: danmaku
    }

    Item {
        id: scene

        anchors.fill: parent

        Rectangle {
            anchors.fill: parent
            visible: root.benchContent === "solid"
            color: "#101010"
        }

        Loader {
            id: videoLayer
            anchors.fill: parent
            active: root.benchContent === "video"
            sourceComponent: Component {
                MpvVideo {
                    anchors.fill: parent
                    active: backend.hasVideo
                }
            }
        }

        Rectangle {
            anchors.fill: parent
            visible: root.benchMode === "blank"
            color: "transparent"
        }

        LegacyDanmakuOverlay {
            id: legacyOverlay
            anchors.fill: parent
            active: root.ready && root.benchMode === "legacy"
            comments: root.syntheticComments
            position: root.startPosition
            playing: true
            playbackRate: 1.0
            offsetMs: 0
            fontSize: root.benchFontSize
            opacityPercent: 90
            areaPercent: 100
            scrollSeconds: 3
            blockedWords: ""
            topInset: 8
            bottomInset: 56
        }

        DanmakuOverlay {
            id: newOverlay
            anchors.fill: parent
            visible: root.usesCppRenderer
            active: root.ready && root.usesCppRenderer
            danmaku: danmaku
            rendererMode: root.rendererMode
            position: root.startPosition
            playing: true
            playbackRate: 1.0
            offsetMs: 0
            opacityPercent: 90
            topInset: 8
            bottomInset: 56
        }

        FrameProbe {
            id: probe
            anchors.fill: parent
            animate: root.benchMode === "blank"
            targetHz: root.benchHz
        }
    }
}

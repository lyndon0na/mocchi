import QtQuick

import io.mocchi 1.0

Window {
    id: root

    property bool testPlaying: true
    property real testPosition: 2.0
    property real testRate: 1.0
    property int testOffsetMs: 0
    property string outputPath: argument("--bench-output", "")
    property int rendererMode: argument("--danmaku-renderer", "1") === "0" ? 0 : 1
    property var pendingCallback: null
    property var checks: []
    property bool passed: true
    property bool clockHealthy: true
    property string clockDetail: ""

    width: 1280
    height: 720
    visible: true
    color: "#101010"
    title: "Mocchi Danmaku Self Test"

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

    function state() {
        return JSON.parse(overlay.debugStateJson())
    }

    function check(name, condition, detail) {
        var ok = !!condition
        if (!ok)
            passed = false
        checks.push({ "name": name, "passed": ok, "detail": detail || "" })
    }

    function schedule(delay, callback) {
        pendingCallback = callback
        stepTimer.interval = delay
        stepTimer.restart()
    }

    function finish() {
        var result = {
            "passed": passed,
            "checks": checks,
            "layoutItemCount": danmaku.layoutItemCount,
            "layoutMaxActive": danmaku.layoutMaxActive
        }
        var text = JSON.stringify(result, null, 2)
        if (outputPath.length > 0)
            writer.writeTextFile(outputPath, text)
        else
            console.log("MOCHI_SELFTEST_RESULT " + text)
        quitTimer.restart()
    }

    function checkSmoothClockStep(step) {
        if (step >= 4) {
            check("stale position updates keep a smooth clock",
                  root.clockHealthy, root.clockDetail)
            finish()
            return
        }
        var before = state().time
        var stalePosition = 2.0 + (step + 1) * 0.1 - 0.08
        root.testPosition = stalePosition
        schedule(45, function() {
            var after = state().time
            var advance = after - before
            if (advance < 0.015 || advance > 0.13) {
                root.clockHealthy = false
                root.clockDetail += "step=" + step + " dt=" + advance + "; "
            }
            schedule(55, function() {
                checkSmoothClockStep(step + 1)
            })
        })
    }

    function run() {
        danmaku.setEnabled(true)
        danmaku.setBilibiliEnabled(true)
        danmaku.setBahamutEnabled(false)
        danmaku.setFontSize(16)
        danmaku.setOpacity(90)
        danmaku.setAreaPercent(100)
        danmaku.setScrollSeconds(3)
        danmaku.setBlockedWords("")
        danmaku.setOffsetMs(0)
        danmaku.setLayoutViewport(root.width, root.height, 8, 56)
        danmaku.loadSynthetic(120, 24.0, 4242)
        overlay.setDebugTracking(true)
        root.testRate = 1.0
        root.testOffsetMs = 0
        root.testPosition = 3.0
        root.testPlaying = true

        schedule(500, function() {
            var run1a = state()
            check("initial active items", run1a.activeCount > 0,
                  "active=" + run1a.activeCount)
            schedule(600, function() {
                var run1b = state()
                check("playing advances time", run1b.time > run1a.time + 0.40,
                      "dt=" + (run1b.time - run1a.time))
                var moved = false
                for (var i = 0; i < run1a.entries.length && !moved; ++i) {
                    for (var j = 0; j < run1b.entries.length; ++j) {
                        if (run1a.entries[i].index === run1b.entries[j].index
                                && run1b.entries[j].x < run1a.entries[i].x - 5.0) {
                            moved = true
                            break
                        }
                    }
                }
                check("scrolling item advances", moved, "")

                root.testPosition = run1b.time
                root.testPlaying = false
                schedule(150, function() {
                    var pause1 = state()
                    schedule(450, function() {
                        var pause2 = state()
                        check("pause freezes time",
                              Math.abs(pause2.time - pause1.time) < 0.001,
                              "dt=" + (pause2.time - pause1.time))
                        check("pause freezes positions",
                              JSON.stringify(pause2.entries) === JSON.stringify(pause1.entries),
                              "")

                        root.testPlaying = true
                        schedule(500, function() {
                            var resume = state()
                            check("resume advances time", resume.time > pause2.time + 0.35,
                                  "dt=" + (resume.time - pause2.time))

                            root.testPosition = 1.0
                            schedule(220, function() {
                                var seekBack = state()
                                check("seek backward resets time",
                                      seekBack.time >= 1.0 && seekBack.time < 1.5
                                          && seekBack.time < resume.time - 1.0,
                                      "time=" + seekBack.time + " prev=" + resume.time)
                                check("seek backward rebuilds active set",
                                      seekBack.activeCount > 0, "active=" + seekBack.activeCount)

                                root.testPosition = 15.0
                                schedule(250, function() {
                                    var seekForward = state()
                                    check("seek forward resets time",
                                          seekForward.time >= 15.0 && seekForward.time < 15.6,
                                          "time=" + seekForward.time)
                                    check("seek forward rebuilds active set",
                                          seekForward.activeCount > 0,
                                          "active=" + seekForward.activeCount)

                                    root.testPosition = seekForward.time
                                    root.testRate = 1.0
                                    schedule(100, function() {
                                        var rate1a = state()
                                        schedule(600, function() {
                                            var rate1b = state()
                                            var delta1 = rate1b.time - rate1a.time
                                            check("1x rate advances", delta1 > 0.4,
                                                  "delta1=" + delta1)

                                            root.testPosition = rate1b.time
                                            root.testRate = 2.0
                                            schedule(100, function() {
                                                var rate2a = state()
                                                schedule(600, function() {
                                                    var rate2b = state()
                                                    var delta2 = rate2b.time - rate2a.time
                                                    var ratio = delta1 > 0 ? delta2 / delta1 : 0
                                                    check("2x rate doubles time slope",
                                                          ratio > 1.55 && ratio < 2.45,
                                                          "ratio=" + ratio
                                                              + " delta1=" + delta1
                                                              + " delta2=" + delta2)

                                                    root.testRate = 1.0
                                                    root.testPosition = rate2b.time
                                                    root.testOffsetMs = 1000
                                                    schedule(220, function() {
                                                        var offset = state()
                                                        check("positive offset delays time",
                                                              offset.time < rate2b.time - 0.5,
                                                              "time=" + offset.time
                                                                  + " prev=" + rate2b.time)
                                                        root.testOffsetMs = 0

                                                        var blockedBefore = danmaku.layoutItemCount
                                                        danmaku.setBlockedWords("好耶,笑死")
                                                        schedule(120, function() {
                                                            var blockedAfter = danmaku.layoutItemCount
                                                            check("blocked words rebuild layout",
                                                                  blockedAfter < blockedBefore,
                                                                  "before=" + blockedBefore
                                                                      + " after=" + blockedAfter)
                                                            danmaku.setBlockedWords("")
                                                            var previousRevision = state().layoutRevision
                                                            var previousItemCount = danmaku.layoutItemCount

                                                            danmaku.loadSynthetic(80, 24.0, 987654)
                                                            schedule(300, function() {
                                                                var switched = state()
                                                                check("episode switch publishes new layout",
                                                                      switched.layoutRevision > previousRevision
                                                                          && switched.activeCount > 0,
                                                                      "rev=" + switched.layoutRevision
                                                                          + " active=" + switched.activeCount)
                                                                check("episode switch item count changes",
                                                                      danmaku.layoutItemCount > 0
                                                                          && danmaku.layoutItemCount !== previousItemCount,
                                                                      "before=" + previousItemCount
                                                                          + " after=" + danmaku.layoutItemCount)

                                                                var resizeRevision = switched.layoutRevision
                                                                var resizeStep = 0
                                                                function resizeBurst() {
                                                                    if (resizeStep >= 6) {
                                                                        root.width = 1200
                                                                        root.height = 680
                                                                        schedule(700, function() {
                                                                            var resized = state()
                                                                            check("viewport resize coalesces to one layout",
                                                                                  resized.layoutRevision
                                                                                      === resizeRevision + 1,
                                                                                  "before=" + resizeRevision
                                                                                      + " after="
                                                                                      + resized.layoutRevision)
                                                                            check("resized layout renders active items",
                                                                                  resized.activeCount > 0,
                                                                                  "active="
                                                                                      + resized.activeCount)

                                                                            danmaku.loadSynthetic(0, 24.0, 0)
                                                                            schedule(250, function() {
                                                                                var cleared = state()
                                                                                check("empty episode clears rendered items",
                                                                                      cleared.activeCount === 0,
                                                                                      "active="
                                                                                          + cleared.activeCount)
                                                                                root.testPlaying = false
                                                                                root.testPosition = 2.0
                                                                                schedule(80, function() {
                                                                                    root.testRate = 1.0
                                                                                    root.testOffsetMs = 0
                                                                                    root.testPlaying = true
                                                                                    root.clockHealthy = true
                                                                                    root.clockDetail = ""
                                                                                    schedule(100, function() {
                                                                                        checkSmoothClockStep(0)
                                                                                    })
                                                                                })
                                                                            })
                                                                        })
                                                                        return
                                                                    }
                                                                    resizeStep += 1
                                                                    var narrow = (resizeStep % 2) === 1
                                                                    root.width = narrow ? 1120 : 1280
                                                                    root.height = narrow ? 630 : 720
                                                                    schedule(16, resizeBurst)
                                                                }
                                                                resizeBurst()
                                                            })
                                                        })
                                                    })
                                                })
                                            })
                                        })
                                    })
                                })
                            })
                        })
                    })
                })
            })
        })
    }

    Timer {
        id: stepTimer
        repeat: false
        onTriggered: {
            var callback = root.pendingCallback
            root.pendingCallback = null
            if (callback)
                callback()
        }
    }

    Timer {
        id: startTimer
        interval: 180
        running: true
        onTriggered: root.run()
    }

    Timer {
        id: quitTimer
        interval: 120
        onTriggered: Qt.quit()
    }

    Danmaku {
        id: danmaku
    }

    DanmakuOverlay {
        id: overlay

        anchors.fill: parent
        active: true
        danmaku: danmaku
        rendererMode: root.rendererMode
        position: root.testPosition
        playing: root.testPlaying
        playbackRate: root.testRate
        offsetMs: root.testOffsetMs
        opacityPercent: 90
        topInset: 8
        bottomInset: 56
    }

    FrameProbe {
        id: writer
        visible: false
    }
}

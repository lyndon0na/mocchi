import QtQuick

import io.mocchi 1.0

// 弹幕层只负责向 C++ 渲染项转发播放状态与视口信息；布局和逐帧滚动都在
// Rust 紧凑快照与场景图线程中完成，不在 QML 里维护对象池或定时器。
Item {
    id: overlay

    property var danmaku: null
    property real position: 0
    property bool playing: false
    property real playbackRate: 1.0
    property int offsetMs: 0
    property int opacityPercent: 90
    property real topInset: 8
    property real bottomInset: 72
    property bool active: false
    property int rendererMode: 1

    clip: true
    enabled: false

    function commitLayoutViewport() {
        layoutViewportTimer.stop()
        if (!danmaku || width <= 0 || height <= 0)
            return
        danmaku.setLayoutViewport(width, height, topInset, bottomInset)
    }

    function syncLayoutViewport() {
        if (!danmaku || width <= 0 || height <= 0) {
            layoutViewportTimer.stop()
            return
        }
        // 拖动或全屏过渡期间不反复重排；旧布局由渲染项按实时宽度平移，
        // 稳定后再按最终尺寸一次性重建，保证字形仍按目标像素尺寸栅格化。
        layoutViewportTimer.restart()
    }

    function renderedActiveCount() {
        return renderer.renderedActiveCount()
    }

    function debugStateJson() {
        return renderer.debugStateJson()
    }

    function setDebugTracking(enabled) {
        renderer.debugTracking = enabled
    }

    Timer {
        id: layoutViewportTimer
        interval: 100
        repeat: false
        onTriggered: overlay.commitLayoutViewport()
    }

    onDanmakuChanged: commitLayoutViewport()
    onWidthChanged: syncLayoutViewport()
    onHeightChanged: syncLayoutViewport()
    onTopInsetChanged: syncLayoutViewport()
    onBottomInsetChanged: syncLayoutViewport()
    Component.onCompleted: commitLayoutViewport()

    DanmakuItem {
        id: renderer
        anchors.fill: parent
        source: overlay.danmaku
        active: overlay.active
        position: overlay.position
        playing: overlay.playing
        playbackRate: overlay.playbackRate
        offsetMs: overlay.offsetMs
        renderer: overlay.rendererMode
        opacity: Math.max(0, Math.min(1, overlay.opacityPercent / 100))
    }
}

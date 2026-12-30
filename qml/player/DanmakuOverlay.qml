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

    function syncLayoutViewport() {
        if (!danmaku || width <= 0 || height <= 0)
            return
        danmaku.setLayoutViewport(width, height, topInset, bottomInset)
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

    onDanmakuChanged: syncLayoutViewport()
    onWidthChanged: syncLayoutViewport()
    onHeightChanged: syncLayoutViewport()
    onTopInsetChanged: syncLayoutViewport()
    onBottomInsetChanged: syncLayoutViewport()
    Component.onCompleted: syncLayoutViewport()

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

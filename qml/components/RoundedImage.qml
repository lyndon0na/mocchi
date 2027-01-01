import QtQuick
import QtQuick.Effects
import io.mocchi.mask 1.0

// 圆角图片：Qt Quick 的 clip 只裁矩形，图片圆角通过共享遮罩纹理裁剪。
// 这里集中处理遮罩采样和边缘抗锯齿，页面里不要再手写这一套。
Item {
    id: root

    property string source: ""
    property alias fillMode: image.fillMode
    property alias horizontalAlignment: image.horizontalAlignment
    property alias verticalAlignment: image.verticalAlignment
    property alias asynchronous: image.asynchronous
    property alias cache: image.cache

    /// 已成功加载的 source；尺寸变化触发重新解码时据此继续显示旧纹理。
    property string loadedSource: ""
    readonly property bool hasImage: root.loadedSource.length > 0
        && root.source === root.loadedSource
        && (image.status === Image.Ready || image.status === Image.Loading)
    /// 重新解码期间仍视为 Ready，避免占位字符和遮罩层短暂隐藏造成闪烁。
    readonly property int status: root.hasImage ? Image.Ready : image.status

    property real radius: 10
    property real borderWidth: 1
    property color borderColor: "transparent"
    property color backgroundColor: "transparent"
    /// NSFW 封面默认模糊，避免在列表或弹窗中直接露出敏感图片。
    property bool blur: false
    /// Wayland 分数缩放下 Screen.devicePixelRatio 可能只报整数；Qt 6.11+
    /// 提供窗口级真实 DPR，旧版 Qt 回退到 Screen。
    readonly property real pixelRatio: {
        var win = Window.window
        return win && typeof win.devicePixelRatio === "number"
            && win.devicePixelRatio > 0
            ? win.devicePixelRatio
            : (Screen.devicePixelRatio > 0 ? Screen.devicePixelRatio : 1)
    }
    // 遮罩按物理像素尺寸生成并在同尺寸卡片间共享纹理，不再为每张图片
    // 创建离屏 layer 和 4x MSAA 纹理。
    readonly property int maskWidth: Math.max(1, Math.ceil(image.width * root.pixelRatio))
    readonly property int maskHeight: Math.max(1, Math.ceil(image.height * root.pixelRatio))
    readonly property int maskRadius: Math.max(0, Math.round(
        Math.max(0, root.radius - root.borderWidth) * root.pixelRatio))

    Rectangle {
        anchors.fill: parent
        radius: root.radius
        color: root.backgroundColor
        border.width: root.borderWidth
        border.color: root.borderColor
        antialiasing: true
    }

    Image {
        id: image
        anchors.fill: parent
        anchors.margins: root.borderWidth
        visible: false
        smooth: true
        // sourceSize 改变时保留上一张纹理，直到新尺寸解码完成，避免缩放闪烁。
        retainWhileLoading: true
        source: root.source
        // 按实际物理像素同时限制宽高，让 PreserveAspectCrop 直接解码出
        // 裁剪所需尺寸，避免只限宽后按高度二次放大。
        readonly property size requestedPixels: {
            if (!(image.width > 0) || !(image.height > 0))
                return Qt.size(0, 0)
            var w = Math.max(1, Math.ceil(image.width * root.pixelRatio))
            var h = Math.max(1, Math.ceil(image.height * root.pixelRatio))
            // 布局稳定前容器可能短暂给整页尺寸；限制解码目标避免把封面放大
            // 成数 MB 的 QImage（网络异步取消时 Qt 还会泄漏已解码的图）。
            var limit = 768
            var longest = Math.max(w, h)
            if (longest > limit) {
                var fit = limit / longest
                w = Math.max(1, Math.round(w * fit))
                h = Math.max(1, Math.round(h * fit))
                longest = Math.max(w, h)
            }
            // 量化到 64px 物理像素桶：拖动窗口时只在跨桶时重新解码，
            // 避免每个尺寸变化都触发所有封面重载。
            var bucket = Math.min(limit, Math.ceil(longest / 64) * 64)
            if (bucket > longest) {
                var scale = bucket / longest
                w = Math.max(1, Math.round(w * scale))
                h = Math.max(1, Math.round(h * scale))
            }
            return Qt.size(w, h)
        }
        sourceSize: requestedPixels
        onStatusChanged: {
            if (status === Image.Ready)
                root.loadedSource = root.source
            else if (status === Image.Null)
                root.loadedSource = ""
        }
    }
    onSourceChanged: {
        if (source !== loadedSource)
            loadedSource = ""
    }

    RoundedMask {
        id: mask
        anchors.fill: image
        visible: false
        pixelWidth: root.maskWidth
        pixelHeight: root.maskHeight
        radius: root.maskRadius
    }

    MultiEffect {
        anchors.fill: image
        source: image
        visible: root.status === Image.Ready
        autoPaddingEnabled: false
        maskEnabled: true
        maskSource: mask
        maskThresholdMin: 0.5
        maskSpreadAtMin: 1.0
        blurEnabled: root.blur
        blur: 1.0
        blurMax: 32
    }
}

import QtQuick
import QtQuick.Effects

// 圆角图片：Qt Quick 的 clip 只裁矩形，图片圆角必须走 offscreen mask。
// 这里集中处理遮罩采样和边缘抗锯齿，页面里不要再手写这一套。
Item {
    id: root

    property alias source: image.source
    property alias fillMode: image.fillMode
    property alias horizontalAlignment: image.horizontalAlignment
    property alias verticalAlignment: image.verticalAlignment
    property alias asynchronous: image.asynchronous
    property alias cache: image.cache
    property alias status: image.status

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
        // 按实际物理像素同时限制宽高，让 PreserveAspectCrop 直接解码出
        // 裁剪所需尺寸，避免只限宽后按高度二次放大。
        sourceSize.width: image.width > 0 && image.height > 0
            ? Math.max(1, Math.ceil(image.width * root.pixelRatio)) : 0
        sourceSize.height: image.width > 0 && image.height > 0
            ? Math.max(1, Math.ceil(image.height * root.pixelRatio)) : 0
    }

    Item {
        id: mask
        anchors.fill: image
        visible: false
        layer.enabled: true
        // 16x 适合单张大图；这里是几十张卡片的网格，4x MSAA 配合
        // maskSpread 已经足够，避免每张卡都占一份大 MSAA 纹理。
        layer.samples: 4
        layer.smooth: true

        Rectangle {
            anchors.fill: parent
            radius: Math.max(0, root.radius - root.borderWidth)
            color: "white"
            antialiasing: true
        }
    }

    MultiEffect {
        anchors.fill: image
        source: image
        visible: image.status === Image.Ready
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

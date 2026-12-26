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

    implicitWidth: image.implicitWidth
    implicitHeight: image.implicitHeight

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
        mipmap: true
        // 按实际物理像素解码，避免 4K 下调好的固定尺寸在 1080p 上被过度缩小。
        sourceSize.width: image.width > 0
            ? Math.ceil(image.width * Screen.devicePixelRatio) : 0
        sourceSize.height: 0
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

import QtQuick
import io.mocchi 1.0
import QtQuick.Layouts

// 自适应列数的骨架网格，列宽和 FluidFlow 一致，加载完成后卡片落到同一位置。
Item {
    id: root

    property var theme
    /// 0 表示按可用宽高自动铺满；传正数可强制骨架数量。
    property int count: 0
    property real minItemWidth: 176
    property real gap: theme ? theme.gapMd : 12
    /// 搜索结果顶部还有一行「共 N 条 + 排序」，骨架也占住这一行避免跳动。
    property bool withHeader: false

    implicitHeight: column.implicitHeight
    clip: true

    Column {
        id: column
        width: parent.width
        spacing: root.theme.gapSm

        RowLayout {
            width: parent.width
            height: 32
            visible: root.withHeader
            spacing: root.theme.gapXs

            Rectangle {
                Layout.preferredWidth: 86
                Layout.preferredHeight: 12
                Layout.alignment: Qt.AlignVCenter
                radius: 6
                color: Qt.rgba(root.theme.textPrimary.r, root.theme.textPrimary.g,
                               root.theme.textPrimary.b, 0.12)
            }

            Item { Layout.fillWidth: true }

            Repeater {
                model: 4

                delegate: Rectangle {
                    Layout.preferredWidth: 64
                    Layout.preferredHeight: 32
                    radius: root.theme.radiusButton
                    color: root.theme.surfaceRaised
                    border.width: 1
                    border.color: root.theme.hairline
                }
            }
        }

        FluidFlow {
            id: flow
            width: parent.width
            minItemWidth: root.minItemWidth
            spacing: root.gap

            Repeater {
                model: root.count > 0 ? root.count : root.fillCount

                delegate: SubjectSkeletonCard {
                    width: flow.itemWidth
                    theme: root.theme
                }
            }
        }
    }

    // 用一个不参与布局的骨架实例量出当前卡片高度，行高再补上 Flow 的间距。
    SubjectSkeletonCard {
        id: metrics
        width: flow.itemWidth
        theme: root.theme
        visible: false
    }

    readonly property real availableHeight: Math.max(0, height - (withHeader
        ? 32 + column.spacing
        : 0))
    readonly property int rows: Math.max(1, Math.ceil(
        availableHeight / Math.max(1, metrics.implicitHeight + gap)))
    readonly property int fillCount: flow.columns * rows

    SequentialAnimation on opacity {
        running: root.visible
        loops: Animation.Infinite

        NumberAnimation {
            from: 1
            to: 0.55
            duration: 900
            easing.type: Easing.InOutSine
        }

        NumberAnimation {
            from: 0.55
            to: 1
            duration: 900
            easing.type: Easing.InOutSine
        }
    }
}

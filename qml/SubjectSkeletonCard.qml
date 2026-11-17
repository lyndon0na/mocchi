import QtQuick

// 探索 / 搜索结果里的卡片骨架：形状对齐 SubjectCard 的封面 + 两行文字，
// 颜色全部从主题推导，不写死。动画由外层的 SubjectSkeletonGrid 统一驱动。
Item {
    id: card

    property var theme

    implicitHeight: column.implicitHeight

    Column {
        id: column
        width: parent.width
        spacing: card.theme.gapSm

        Rectangle {
            width: parent.width
            height: width * 1.42
            radius: card.theme.radiusSurface
            color: card.theme.surfaceRaised
            border.width: 1
            border.color: card.theme.hairline
        }

        Item {
            width: parent.width
            height: 14

            Rectangle {
                width: parent.width * 0.86
                height: 11
                radius: 5
                color: Qt.rgba(card.theme.textPrimary.r, card.theme.textPrimary.g,
                               card.theme.textPrimary.b, 0.16)
            }
        }

        Item {
            width: parent.width
            height: 12

            Rectangle {
                width: parent.width * 0.45
                height: 9
                radius: 4
                color: Qt.rgba(card.theme.textPrimary.r, card.theme.textPrimary.g,
                               card.theme.textPrimary.b, 0.1)
            }
        }
    }
}

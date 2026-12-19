import QtQuick

// 探索 / 搜索结果里的卡片骨架：形状对齐 SubjectCard 的封面 + 标题 + 信息行，
// 颜色全部从主题推导，不写死。动画由外层的 SubjectSkeletonGrid 统一驱动。
Item {
    id: card

    property var theme
    readonly property int titleLineHeight: Math.ceil(card.theme.fontBody * 1.35)

    implicitHeight: column.implicitHeight

    Column {
        id: column
        width: parent.width
        spacing: card.theme.gapSm

        Rectangle {
            width: parent.width
            height: width * 1.42
            radius: card.theme.mediaRadius
            color: card.theme.surfaceRaised
            border.width: 1
            border.color: card.theme.hairline
            antialiasing: true
        }

        Item {
            width: parent.width
            height: card.titleLineHeight * 2

            Rectangle {
                y: (card.titleLineHeight - height) / 2
                width: parent.width * 0.86
                height: 11
                radius: 5
                color: Qt.rgba(card.theme.textPrimary.r, card.theme.textPrimary.g,
                               card.theme.textPrimary.b, 0.16)
            }

            Rectangle {
                y: card.titleLineHeight + (card.titleLineHeight - height) / 2
                width: parent.width * 0.58
                height: 11
                radius: 5
                color: Qt.rgba(card.theme.textPrimary.r, card.theme.textPrimary.g,
                               card.theme.textPrimary.b, 0.16)
            }
        }

        Rectangle {
            width: parent.width * 0.42
            height: 9
            radius: 4
            color: Qt.rgba(card.theme.textPrimary.r, card.theme.textPrimary.g,
                           card.theme.textPrimary.b, 0.12)
        }

    }
}

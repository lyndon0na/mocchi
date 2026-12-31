import QtQuick

// 新番更新表加载骨架：对齐圆角面板、左侧时间轴、七日表头、
// 分时网格和卡片占位。颜色全部从主题推导，整块内容轻幅度呼吸。
Item {
    id: root

    property var theme

    readonly property int timeAxisWidth: 56
    readonly property int boardPad: 8
    readonly property int headerHeight: 58
    readonly property int chipHeight: 36
    readonly property int chipGap: 4
    readonly property int rowTopPad: 7
    readonly property int rowBottomPad: 7
    readonly property int todayIndex: {
        var jsDay = new Date().getDay()
        return (jsDay + 6) % 7
    }
    readonly property real boardInnerWidth: Math.max(0, width - 2)
    readonly property real timelineDayWidth: {
        var available = root.boardInnerWidth - root.boardPad * 2
            - root.timeAxisWidth
        return available > 0 ? available / 7 : 0
    }
    readonly property color boardColor: root.theme
        ? Qt.tint(root.theme.surface,
                  Qt.rgba(0, 0, 0, root.theme.darkMode ? 0.08 : 0.035))
        : "transparent"
    readonly property var rowPlan: [
        { counts: [0, 0, 1, 0, 1, 0, 0] },
        { counts: [1, 0, 0, 2, 0, 0, 1] },
        { counts: [0, 1, 0, 0, 0, 1, 0] },
        { counts: [0, 0, 1, 0, 0, 0, 1] },
        { counts: [1, 0, 0, 0, 2, 0, 0] },
        { counts: [0, 1, 0, 0, 0, 1, 0] }
    ]

    clip: true

    function block(alpha) {
        if (!root.theme)
            return Qt.rgba(0, 0, 0, 0)
        return Qt.rgba(root.theme.textPrimary.r, root.theme.textPrimary.g,
                       root.theme.textPrimary.b, alpha)
    }

    Rectangle {
        anchors.fill: parent
        radius: root.theme ? root.theme.radiusCard : 0
        color: root.boardColor
        border.width: 1
        border.color: root.theme ? root.theme.hairline : "transparent"
        clip: true

        Item {
            id: animatedContent
            anchors.fill: parent
            anchors.margins: 1
            clip: true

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

            Item {
                id: header
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                height: root.headerHeight

                Column {
                    x: root.boardPad
                    y: 9
                    width: root.timeAxisWidth
                    spacing: 6

                    Rectangle {
                        anchors.right: parent.right
                        width: 24
                        height: 8
                        radius: 4
                        color: root.block(0.14)
                    }

                    Rectangle {
                        anchors.right: parent.right
                        width: 36
                        height: 6
                        radius: 3
                        color: root.block(0.09)
                    }
                }

                Repeater {
                    model: 7

                    delegate: Item {
                        id: headerDay
                        required property int index

                        x: root.boardPad + root.timeAxisWidth
                            + headerDay.index * root.timelineDayWidth
                        y: 0
                        width: root.timelineDayWidth
                        height: header.height

                        Rectangle {
                            anchors.fill: parent
                            color: headerDay.index === root.todayIndex
                                && root.theme ? root.theme.selected : "transparent"
                        }

                        Rectangle {
                            x: 0
                            y: 0
                            width: 1
                            height: parent.height
                            color: root.theme ? root.theme.hairline : "transparent"
                            opacity: 0.65
                        }

                        Column {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.leftMargin: 8
                            anchors.rightMargin: 6
                            anchors.topMargin: 10
                            spacing: 6

                            Rectangle {
                                width: Math.min(38, parent.width * 0.58)
                                height: 10
                                radius: 5
                                color: root.block(0.15)
                            }

                            Rectangle {
                                width: Math.min(26, parent.width * 0.4)
                                height: 7
                                radius: 3.5
                                color: root.block(0.09)
                            }
                        }
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 1
                    color: root.theme ? root.theme.hairline : "transparent"
                    opacity: 0.75
                }
            }

            Item {
                id: body
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: header.bottom
                anchors.bottom: parent.bottom
                clip: true

                Column {
                    id: rowsColumn
                    width: parent.width

                    Repeater {
                        model: Math.max(16, Math.ceil(body.height / 40))

                        delegate: Item {
                            id: skeletonRow
                            required property int index

                            readonly property var plan:
                                root.rowPlan[skeletonRow.index % root.rowPlan.length]
                            readonly property var counts:
                                skeletonRow.plan && skeletonRow.plan.counts
                                    ? skeletonRow.plan.counts : []
                            readonly property int maxCards: {
                                var highest = 0
                                for (var cardIndex = 0;
                                     cardIndex < skeletonRow.counts.length;
                                     ++cardIndex) {
                                    highest = Math.max(highest,
                                        skeletonRow.counts[cardIndex])
                                }
                                return highest
                            }
                            readonly property int rowHeight:
                                root.rowTopPad
                                    + skeletonRow.maxCards * root.chipHeight
                                    + (skeletonRow.maxCards - 1) * root.chipGap
                                    + root.rowBottomPad

                            width: rowsColumn.width
                            height: skeletonRow.rowHeight

                            Rectangle {
                                visible: skeletonRow.index > 0
                                x: root.boardPad
                                y: 0
                                width: Math.max(0,
                                    root.boardInnerWidth - root.boardPad * 2)
                                height: 1
                                color: root.theme
                                    ? root.theme.hairline : "transparent"
                                opacity: 0.55
                            }

                            Rectangle {
                                x: root.boardPad
                                y: Math.round((parent.height - height) / 2)
                                width: 28
                                height: 8
                                radius: 4
                                color: root.block(0.12)
                            }

                            Repeater {
                                model: 7

                                delegate: Item {
                                    id: skeletonDay
                                    required property int index

                                    x: root.boardPad + root.timeAxisWidth
                                        + skeletonDay.index * root.timelineDayWidth
                                    y: 0
                                    width: root.timelineDayWidth
                                    height: skeletonRow.height

                                    Rectangle {
                                        anchors.fill: parent
                                        color: skeletonDay.index === root.todayIndex
                                            && root.theme
                                            ? root.theme.selected : "transparent"
                                    }

                                    Rectangle {
                                        x: 0
                                        y: 0
                                        width: 1
                                        height: parent.height
                                        color: root.theme
                                            ? root.theme.hairline : "transparent"
                                        opacity: 0.55
                                    }

                                    Column {
                                        x: 5
                                        y: root.rowTopPad
                                        width: Math.max(0, parent.width - 10)
                                        spacing: root.chipGap

                                        Repeater {
                                            model: skeletonDay.index
                                                < skeletonRow.counts.length
                                                ? skeletonRow.counts[skeletonDay.index]
                                                : 0

                                            delegate: Rectangle {
                                                width: parent.width
                                                height: root.chipHeight
                                                radius: 6
                                                color: root.block(0.045)
                                                border.width: 1
                                                border.color: root.block(0.09)
                                                clip: true

                                                Rectangle {
                                                    x: 4
                                                    anchors.verticalCenter:
                                                        parent.verticalCenter
                                                    width: 20
                                                    height: 28
                                                    radius: 3
                                                    color: root.block(0.1)
                                                }

                                                Column {
                                                    x: 30
                                                    anchors.verticalCenter:
                                                        parent.verticalCenter
                                                    width: Math.max(0,
                                                        parent.width - 36)
                                                    spacing: 5

                                                    Rectangle {
                                                        width: parent.width * 0.82
                                                        height: 8
                                                        radius: 4
                                                        color: root.block(0.16)
                                                    }

                                                    Rectangle {
                                                        width: parent.width * 0.48
                                                        height: 6
                                                        radius: 3
                                                        color: root.block(0.09)
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

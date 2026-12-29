import QtQuick
import io.mocchi 1.0
import QtQuick.Layouts

// 详情页加载骨架：与「双栏无卡片」布局一致，宽窗口左侧封面/操作/分区，
// 右侧简介、剧集网格、角色与关联架；窄窗口回退为纵向单栏。
Item {
    id: root

    clip: true

    property var theme
    property bool wideLayout: width >= 840
    property real sideWidth: Math.max(300, Math.min(332, Math.round(width * 0.32)))
    property real mainPadding: wideLayout ? 22 : 16
    property real gridWidth: Math.max(0,
        (wideLayout ? width - sideWidth - 1 : width) - mainPadding * 2
        - (theme ? theme.scrollBarThickness : 10))
    property int gridColumns: Math.max(4, Math.min(10, Math.floor(gridWidth / 160)))
    property real tileWidth: gridColumns > 0
        ? (gridWidth - gridColumns * (theme ? theme.gapSm : 8)) / gridColumns : 0
    property bool compactTiles: true

    function bar(alpha) {
        return Qt.rgba(theme.textPrimary.r, theme.textPrimary.g,
                       theme.textPrimary.b, alpha)
    }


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

    // 左侧栏骨架块
    component SideSkeleton: Column {
        id: sideBlock

        property var theme: root.theme
        property real coverWidth: Math.min(214, Math.max(170, width * 0.78))

        spacing: 12

        Item {
            width: parent.width
            height: sideBlock.coverWidth * 291 / 206

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                width: sideBlock.coverWidth
                height: width * 291 / 206
                radius: 9
                color: bar(0.07)
                border.width: 1
                border.color: bar(0.12)
            }
        }

        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: parent.width * 0.62
            height: 18
            radius: 6
            color: bar(0.16)
        }

        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: parent.width * 0.42
            height: 11
            radius: 5
            color: bar(0.10)
        }

        Rectangle {
            width: parent.width
            height: 38
            radius: 7
            color: Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                           root.theme.accent.b, 0.40)
        }

        Row {
            width: parent.width
            spacing: 7

            Rectangle {
                width: (parent.width - parent.spacing) / 2
                height: 32
                radius: 7
                color: bar(0.08)
            }

            Rectangle {
                width: (parent.width - parent.spacing) / 2
                height: 32
                radius: 7
                color: bar(0.08)
            }
        }

        Rectangle {
            width: parent.width
            height: 4
            radius: 2
            color: bar(0.09)
        }

        Rectangle {
            width: parent.width
            height: 1
            color: root.theme.divider
        }

        Item {
            width: parent.width
            height: 16

            Rectangle {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                width: 44
                height: 11
                radius: 4
                color: bar(0.12)
            }
        }

        Row {
            width: parent.width
            spacing: 8

            Rectangle {
                width: parent.width * 0.28
                height: 26
                radius: 6
                color: bar(0.16)
            }

            Item { width: parent.width * 0.34; height: 1 }

            Rectangle {
                width: 58
                height: 20
                radius: 10
                color: root.theme.accentSoft
            }
        }

        Row {
            width: parent.width
            height: 30
            spacing: 3

            Repeater {
                model: 10

                delegate: Item {
                    required property int index

                    width: (parent.width - parent.spacing * 9) / 10
                    height: parent.height

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: Math.max(6,
                            Math.round([8, 12, 16, 22, 30, 42, 56, 72, 48, 34][index]
                                / 72 * parent.height))
                        radius: 2
                        color: index >= 6 ? root.theme.barBase : bar(0.12)
                    }
                }
            }
        }

        Rectangle {
            width: parent.width
            height: 1
            color: root.theme.divider
        }

        Item {
            width: parent.width
            height: 16

            Rectangle {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                width: 44
                height: 11
                radius: 4
                color: bar(0.12)
            }
        }

        Rectangle {
            width: parent.width
            height: 7
            radius: 4
            color: bar(0.09)
        }

        Flow {
            width: parent.width
            spacing: 8

            Repeater {
                model: [38, 46, 42, 52, 40]

                delegate: Rectangle {
                    required property var modelData

                    width: modelData
                    height: 11
                    radius: 4
                    color: bar(0.10)
                }
            }
        }

        Rectangle {
            width: parent.width
            height: 1
            color: root.theme.divider
        }

        Item {
            width: parent.width
            height: 16

            Rectangle {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                width: 44
                height: 11
                radius: 4
                color: bar(0.12)
            }
        }

        Grid {
            width: parent.width
            columns: 2
            columnSpacing: 10
            rowSpacing: 8

            Repeater {
                model: 8

                delegate: Item {
                    required property int index

                    width: (parent.width - parent.columnSpacing) / 2
                    height: 12

                    Rectangle {
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        width: 38
                        height: 9
                        radius: 4
                        color: bar(0.08)
                    }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.leftMargin: 44
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        height: 9
                        radius: 4
                        color: bar(0.12)
                    }
                }
            }
        }
    }

    // 右侧主栏骨架块
    component MainSkeleton: Column {
        property var theme: root.theme

        spacing: 22

        // 简介
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 20

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: root.theme.accent
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 42
                    height: 14
                    radius: 5
                    color: bar(0.18)
                }
            }

            Row {
                spacing: 6

                Repeater {
                    model: [82, 56, 48, 74]

                    delegate: Rectangle {
                        required property var modelData

                        width: modelData
                        height: 20
                        radius: 10
                        color: bar(0.07)
                    }
                }
            }

            Repeater {
                model: [1.0, 0.94, 0.76]

                delegate: Rectangle {
                    required property var modelData

                    width: parent.width * modelData
                    height: 11
                    radius: 5
                    color: bar(0.11)
                }
            }

            Row {
                spacing: 6

                Repeater {
                    model: [46, 52, 40, 58, 44, 50, 38]

                    delegate: Rectangle {
                        required property var modelData

                        width: modelData
                        height: 20
                        radius: 5
                        color: bar(0.07)
                    }
                }
            }
        }

        // 剧集
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 26

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: root.theme.accent
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 42
                    height: 14
                    radius: 5
                    color: bar(0.18)
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: root.theme.divider
            }

            Row {
                spacing: 4

                Repeater {
                    model: [58, 48, 48, 48, 54]

                    delegate: Rectangle {
                        required property int index
                        required property var modelData

                        width: modelData
                        height: 28
                        radius: 6
                        color: index === 0 ? root.theme.selected : bar(0.05)
                    }
                }
            }

            Flow {
                width: root.gridWidth
                spacing: root.theme.gapSm

                Repeater {
                    model: Math.max(1, root.gridColumns * 2)

                    delegate: EpisodeSkeletonTile {
                        theme: root.theme
                        tileWidth: root.tileWidth
                        compact: root.compactTiles
                    }
                }
            }
        }

        // 角色
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 20

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: root.theme.accent
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 42
                    height: 14
                    radius: 5
                    color: bar(0.18)
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: root.theme.divider
            }

            Row {
                spacing: 20

                Repeater {
                    model: 6

                    delegate: Column {
                        width: 72
                        spacing: 5

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 58
                            height: 58
                            radius: 29
                            color: bar(0.09)
                        }

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 48
                            height: 10
                            radius: 4
                            color: bar(0.12)
                        }

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 38
                            height: 8
                            radius: 4
                            color: bar(0.07)
                        }
                    }
                }
            }
        }

        // 关联与推荐
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 20

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: root.theme.accent
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 74
                    height: 14
                    radius: 5
                    color: bar(0.18)
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: root.theme.divider
            }

            Row {
                spacing: 12

                Repeater {
                    model: 5

                    delegate: Column {
                        width: 104
                        spacing: 5

                        Rectangle {
                            width: 104
                            height: 147
                            radius: 7
                            color: bar(0.08)
                            border.width: 1
                            border.color: bar(0.10)
                        }

                        Rectangle {
                            width: 82
                            height: 11
                            radius: 4
                            color: bar(0.12)
                        }

                        Rectangle {
                            width: 60
                            height: 9
                            radius: 4
                            color: bar(0.07)
                        }
                    }
                }
            }
        }
    }

    // —— 宽窗口骨架 ——
    Row {
        anchors.fill: parent
        anchors.topMargin: 50
        visible: root.wideLayout
        spacing: 0

        Item {
            width: root.sideWidth
            height: parent.height

            SideSkeleton {
                x: 16
                y: 10
                width: root.sideWidth - 32
            }
        }

        Rectangle {
            width: 1
            height: parent.height
            color: root.theme.divider
        }

        Item {
            width: parent.width - root.sideWidth - 1
            height: parent.height

            MainSkeleton {
                x: root.mainPadding
                y: 4
                width: parent.width - root.mainPadding * 2
            }
        }
    }

    // —— 窄窗口骨架 ——
    Item {
        anchors.fill: parent
        anchors.topMargin: 50
        visible: !root.wideLayout

        Column {
            x: 24
            y: 10
            width: root.width - 48
            spacing: 20

            SideSkeleton {
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(parent.width, 300)
            }

            Rectangle {
                width: parent.width
                height: 1
                color: root.theme.divider
            }

            MainSkeleton {
                width: parent.width
            }
        }
    }
}

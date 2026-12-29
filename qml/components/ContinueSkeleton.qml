import QtQuick
import io.mocchi 1.0
import QtQuick.Layouts

// 继续页加载骨架：对齐开放预览、横向海报架、待看分区和折叠入口的布局，
// 颜色从主题推导，整页轻幅度呼吸闪烁，内容回来时不会突然跳位。
Item {
    id: root

    property var theme

    readonly property real sideMargin: theme ? theme.gapLg : 16
    readonly property real contentWidth: Math.max(0, width - sideMargin * 2)
    readonly property bool wideLayout: contentWidth >= 880
    readonly property real coverWidth: wideLayout ? 202 : 170
    readonly property real coverHeight: wideLayout ? 286 : 240
    readonly property real infoGap: wideLayout ? 26 : 18
    readonly property int shelfTileWidth: 148
    readonly property int shelfGap: 16
    readonly property int shelfCoverHeight: Math.round(shelfTileWidth / 0.707)
    readonly property int shelfCount: Math.max(3, Math.ceil(
        (contentWidth + shelfGap) / (shelfTileWidth + shelfGap)))

    clip: true

    function block(alpha) {
        if (!theme)
            return Qt.rgba(0, 0, 0, 0)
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

    component PosterTileSkeleton: Item {
        width: root.shelfTileWidth
        height: root.shelfCoverHeight + 47

        Rectangle {
            width: parent.width
            height: root.shelfCoverHeight
            radius: root.theme.radiusSurface
            color: root.block(0.07)
            border.width: 1
            border.color: root.block(0.09)
        }

        Rectangle {
            y: root.shelfCoverHeight + 10
            width: parent.width * 0.76
            height: 11
            radius: 5
            color: root.block(0.14)
        }

        Rectangle {
            y: root.shelfCoverHeight + 29
            width: parent.width * 0.48
            height: 9
            radius: 4
            color: root.block(0.09)
        }
    }

    Column {
        id: content
        x: root.sideMargin
        y: 0
        width: root.contentWidth
        spacing: root.theme ? root.theme.gapXl : 24

        RowLayout {
            id: hero
            width: parent.width
            spacing: root.infoGap

            Rectangle {
                Layout.preferredWidth: root.coverWidth
                Layout.preferredHeight: root.coverHeight
                Layout.alignment: Qt.AlignTop
                radius: root.theme.mediaRadius
                color: root.block(0.07)
                border.width: 1
                border.color: root.block(0.09)
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                spacing: 0

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 62

                    Rectangle {
                        y: 2
                        width: parent.width * 0.76
                        height: 22
                        radius: 7
                        color: root.block(0.16)
                    }

                    Rectangle {
                        y: 34
                        width: parent.width * 0.48
                        height: 22
                        radius: 7
                        color: root.block(0.16)
                    }
                }

                Rectangle {
                    Layout.topMargin: 10
                    Layout.preferredWidth: Math.min(260, hero.width * 0.36)
                    Layout.preferredHeight: 12
                    radius: 6
                    color: root.block(0.10)
                }

                Row {
                    Layout.topMargin: 13
                    spacing: 6

                    Rectangle {
                        width: 54
                        height: 22
                        radius: 11
                        color: root.block(0.08)
                    }

                    Rectangle {
                        width: 68
                        height: 22
                        radius: 11
                        color: root.block(0.08)
                    }

                    Rectangle {
                        width: 46
                        height: 22
                        radius: 11
                        color: root.block(0.08)
                    }
                }

                Column {
                    Layout.fillWidth: true
                    Layout.topMargin: 15
                    spacing: 8

                    Rectangle {
                        width: parent.width
                        height: 11
                        radius: 5
                        color: root.block(0.08)
                    }

                    Rectangle {
                        width: parent.width * 0.92
                        height: 11
                        radius: 5
                        color: root.block(0.08)
                    }

                    Rectangle {
                        width: parent.width * 0.64
                        height: 11
                        radius: 5
                        color: root.block(0.08)
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.topMargin: 18
                    Layout.preferredHeight: 4
                    radius: 2
                    color: root.block(0.09)
                }

                Row {
                    Layout.topMargin: 17
                    spacing: 10

                    Rectangle {
                        width: 126
                        height: 40
                        radius: root.theme.radiusButton
                        color: Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                       root.theme.accent.b, 0.26)
                    }

                    Rectangle {
                        width: 76
                        height: 40
                        radius: root.theme.radiusButton
                        color: root.block(0.06)
                        border.width: 1
                        border.color: root.theme.hairline
                    }
                }
            }
        }

        Item {
            width: parent.width
            height: root.shelfCoverHeight + 47
            clip: true

            Row {
                spacing: root.shelfGap

                Repeater {
                    model: root.shelfCount

                    delegate: PosterTileSkeleton {}
                }
            }
        }

        Column {
            width: parent.width
            spacing: 9

            Item {
                width: parent.width
                height: 18

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 64
                    height: 16
                    radius: 6
                    color: root.block(0.14)
                }

                Rectangle {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    width: 68
                    height: 11
                    radius: 5
                    color: root.block(0.08)
                }
            }

            Item {
                width: parent.width
                height: root.shelfCoverHeight + 47
                clip: true

                Row {
                    spacing: root.shelfGap

                    Repeater {
                        model: root.shelfCount

                        delegate: PosterTileSkeleton {}
                    }
                }
            }
        }

        Rectangle {
            width: parent.width
            height: 42
            radius: root.theme.radiusSurface
            color: root.block(0.035)

            Rectangle {
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                width: 72
                height: 13
                radius: 6
                color: root.block(0.13)
            }

            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                width: 14
                height: 14
                radius: 7
                color: root.block(0.08)
            }
        }
    }
}

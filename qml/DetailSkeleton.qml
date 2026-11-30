pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

Item {
    id: root

    clip: true

    property var theme
    property real contentWidth: width
    property int heroHeight: 360
    property real posterHeight: 220
    property real posterWidth: Math.round(posterHeight / 1.414)
    property int titleSize: 30
    property real gridWidth: Math.max(0, contentWidth - theme.gapLg * 2
                                      - theme.scrollBarThickness)
    property int gridColumns: Math.max(4, Math.min(10, Math.floor(gridWidth / 160)))
    property real tileWidth: gridColumns > 0
        ? (gridWidth - gridColumns * theme.gapSm) / gridColumns : 0
    property bool compactTiles: true

    function videoBar(alpha) {
        return Qt.rgba(theme.videoText.r, theme.videoText.g,
                       theme.videoText.b, alpha)
    }

    Rectangle {
        id: hero
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: root.heroHeight
        bottomLeftRadius: root.theme.radiusSurface
        bottomRightRadius: root.theme.radiusSurface
        clip: true
        color: root.theme.videoBackdrop

        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                   root.theme.accent.b, 0.2)
                }
                GradientStop {
                    position: 1.0
                    color: Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                   root.theme.accent.b, 0.04)
                }
            }
        }

        RowLayout {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: root.theme.gapLg
            width: root.contentWidth - (root.theme.gapLg + 4) * 2
            spacing: root.theme.gapLg

            Rectangle {
                Layout.preferredWidth: root.posterWidth
                Layout.preferredHeight: root.posterHeight
                Layout.alignment: Qt.AlignBottom
                radius: 6
                color: root.videoBar(0.08)
                border.width: 1
                border.color: root.videoBar(0.18)
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignBottom
                spacing: 8

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.max(20, Math.round(root.titleSize * 0.8))

                    Rectangle {
                        width: parent.width * 0.52
                        height: parent.height
                        radius: 6
                        color: root.videoBar(0.28)
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 12

                    Rectangle {
                        width: parent.width * 0.34
                        height: parent.height
                        radius: 6
                        color: root.videoBar(0.16)
                    }
                }

                RowLayout {
                    spacing: root.theme.gapSm

                    Repeater {
                        model: [70, 86, 62, 76]

                        delegate: Rectangle {
                            required property int modelData

                            Layout.preferredWidth: modelData
                            Layout.preferredHeight: 22
                            radius: 11
                            color: root.videoBar(0.14)
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 10

                    Rectangle {
                        width: parent.width * 0.8
                        height: parent.height
                        radius: 5
                        color: root.videoBar(0.12)
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 10

                    Rectangle {
                        width: parent.width * 0.56
                        height: parent.height
                        radius: 5
                        color: root.videoBar(0.12)
                    }
                }

                RowLayout {
                    spacing: root.theme.gapSm

                    Rectangle {
                        Layout.preferredWidth: 118
                        Layout.preferredHeight: 34
                        radius: root.theme.radiusControl
                        color: Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                       root.theme.accent.b, 0.55)
                    }

                    Rectangle {
                        Layout.preferredWidth: 92
                        Layout.preferredHeight: 34
                        radius: root.theme.radiusControl
                        color: root.videoBar(0.14)
                    }
                }
            }
        }
    }

    ColumnLayout {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: hero.bottom
        anchors.topMargin: root.theme.gapMd
        width: root.gridWidth
        spacing: root.theme.gapSm

        RowLayout {
            Layout.fillWidth: true
            spacing: root.theme.gapXs

            Repeater {
                model: [58, 48, 48, 48, 54]

                delegate: Rectangle {
                    required property int index
                    required property int modelData

                    Layout.preferredWidth: modelData
                    Layout.preferredHeight: 28
                    radius: root.theme.radiusControl
                    color: index === 0 ? root.theme.selected : root.theme.surfaceRaised
                }
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                Layout.preferredWidth: 64
                Layout.preferredHeight: 28
                radius: root.theme.radiusControl
                color: root.theme.surfaceRaised
            }
        }

        Flow {
            Layout.fillWidth: true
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

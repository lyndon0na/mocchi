import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 详情页左侧常驻栏：大封面、操作、集数进度与无卡片开放分区。
// 通过 controller 访问 SubjectPage 的数据与动作，避免复制业务状态。
Item {
    id: sidePanel

    property var controller
    property var theme
    property real horizontalPadding: 16
    property real topPadding: 10
    property real bottomPadding: 22

    signal playRequested()
    signal collectionRequested(var anchor)
    signal recordRequested(var anchor)

    readonly property var subject: controller ? controller.subject : null
    readonly property bool loggedIn: controller && controller.bangumi
        ? controller.bangumi.loggedIn === true : false
    readonly property int totalEpisodes: controller ? controller.totalEpisodes : 0
    readonly property int watchedTotal: controller && controller.bangumi
        ? controller.bangumi.episodeWatchedTotal : 0
    readonly property string titleText: subject
        ? (subject.name_cn || subject.title || subject.name || "") : ""
    readonly property string originalName: subject && subject.name
        && subject.name !== titleText ? subject.name : ""
    readonly property string coverUrl: subject && subject.cover ? subject.cover : ""
    readonly property real coverWidth: Math.max(170, Math.min(214,
        Math.round((width - horizontalPadding * 2) * 0.78)))
    readonly property real coverHeight: Math.round(coverWidth * 291 / 206)
    readonly property real scoreValue: subject && subject.score > 0
        ? subject.score : 0
    readonly property int rankValue: subject && subject.rank > 0
        ? subject.rank : 0
    readonly property var ratingCounts: subject && Array.isArray(subject.rating_counts)
        ? subject.rating_counts : []
    readonly property int ratingSum: {
        var total = 0
        for (var i = 0; i < ratingCounts.length; i++)
            total += Math.max(0, Number(ratingCounts[i]) || 0)
        return total
    }
    readonly property int ratingMax: {
        var maxValue = 1
        for (var i = 0; i < ratingCounts.length; i++)
            maxValue = Math.max(maxValue, Number(ratingCounts[i]) || 0)
        return maxValue
    }
    readonly property int ratingPeople: subject && subject.rating_total > 0
        ? subject.rating_total : ratingSum
    readonly property int watchedPercent: totalEpisodes > 0
        ? Math.max(0, Math.min(100, Math.round(watchedTotal * 100 / totalEpisodes))) : 0

    readonly property var collectionItems: {
        var collection = subject && subject.collection ? subject.collection : ({})
        var colors = theme ? theme.collectionColors
            : ["#888", "#888", "#888", "#888", "#888"]
        return [
            { label: "想看", count: Math.max(0, Number(collection.wish) || 0), color: colors[0] },
            { label: "在看", count: Math.max(0, Number(collection.doing) || 0), color: colors[1] },
            { label: "看过", count: Math.max(0, Number(collection.collect) || 0), color: colors[2] },
            { label: "搁置", count: Math.max(0, Number(collection.on_hold) || 0), color: colors[3] },
            { label: "抛弃", count: Math.max(0, Number(collection.dropped) || 0), color: colors[4] }
        ]
    }
    readonly property int collectionTotal: {
        var total = 0
        for (var i = 0; i < collectionItems.length; i++)
            total += collectionItems[i].count
        return total
    }
    readonly property var collectionParts: collectionItems.filter(function (item) {
        return item.count > 0
    })
    readonly property var infoItems: controller && Array.isArray(controller.infoItems)
        ? controller.infoItems : []
    readonly property int localWatchCount: {
        if (!controller || !controller.episodeStates)
            return 0
        return Object.keys(controller.episodeStates).length
    }
    readonly property bool progressVisible: controller && controller.bangumi
        && controller.bangumi.episodeStatesReady === true && totalEpisodes > 0

    implicitWidth: parent ? parent.width : 332
    implicitHeight: contentColumn.implicitHeight + topPadding + bottomPadding
    width: parent ? parent.width : 332
    height: implicitHeight

    function formatNumber(value) {
        var text = String(Math.round(Number(value) || 0))
        return text.replace(/\B(?=(\d{3})+(?!\d))/g, ",")
    }

    Column {
        id: contentColumn
        x: sidePanel.horizontalPadding
        y: sidePanel.topPadding
        width: Math.max(0, sidePanel.width - sidePanel.horizontalPadding * 2)
        spacing: 12

        // —— 单层大封面，直接落在页面取色底面上 ——
        Item {
            width: parent.width
            height: sidePanel.coverHeight

            Item {
                width: sidePanel.coverWidth
                height: sidePanel.coverHeight
                anchors.horizontalCenter: parent.horizontalCenter

                Rectangle {
                    anchors.fill: parent
                    anchors.topMargin: 10
                    anchors.leftMargin: 4
                    anchors.rightMargin: 4
                    radius: 10
                    color: sidePanel.theme.coverShadow
                }

                Rectangle {
                    id: coverFrame
                    anchors.fill: parent
                    radius: 9
                    color: sidePanel.theme.coverPlaceholder
                    clip: true

                    RoundedImage {
                        id: coverImage
                        anchors.fill: parent
                        source: sidePanel.coverUrl
                        radius: 9
                        borderWidth: 1
                        borderColor: sidePanel.theme.coverBorder
                        backgroundColor: sidePanel.theme.coverPlaceholder
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                        cache: true
                        blur: theme.nsfwBlur
                            && (subject ? subject.nsfw === true : false)
                        sourceSize: Qt.size(520, 740)
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: coverImage.status !== Image.Ready
                        text: sidePanel.titleText.length > 0
                            ? sidePanel.titleText.charAt(0) : "?"
                        color: sidePanel.theme.textMuted
                        font.pixelSize: Math.round(sidePanel.coverWidth * 0.3)
                        font.bold: true
                    }
                }
            }
        }

        // —— 片名与原名 ——
        Column {
            width: parent.width
            spacing: 3

            Text {
                width: parent.width
                text: sidePanel.titleText
                color: sidePanel.theme.textPrimary
                font.pixelSize: 21
                font.bold: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
            }

            Text {
                width: parent.width
                visible: text.length > 0
                text: sidePanel.originalName
                color: sidePanel.theme.textSecondary
                font.pixelSize: 11
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
            }
        }

        // —— 播放 / 收藏 / 评价 / 进度 ——
        Column {
            width: parent.width
            spacing: 7

            Button {
                id: primaryButton
                width: parent.width
                height: 38
                padding: 0
                focusPolicy: Qt.NoFocus
                enabled: sidePanel.controller
                    ? sidePanel.controller.episodes.length > 0 : false
                text: sidePanel.controller
                    ? sidePanel.controller.primaryLabel() : ""
                Accessible.name: text
                onClicked: sidePanel.playRequested()

                background: Rectangle {
                    radius: 7
                    color: primaryButton.down
                        ? Qt.darker(sidePanel.theme.accent, 1.08)
                        : (primaryButton.hovered
                           ? Qt.lighter(sidePanel.theme.accent, 1.05)
                           : sidePanel.theme.accent)
                }

                contentItem: Text {
                    text: primaryButton.text
                    color: sidePanel.theme.accentForeground
                    font.pixelSize: 13
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    opacity: primaryButton.enabled ? 1 : 0.6
                }
            }

            Row {
                width: parent.width
                height: visible ? 32 : 0
                spacing: 7
                visible: sidePanel.loggedIn

                Button {
                    id: collectionButton
                    width: (parent.width - parent.spacing) / 2
                    height: 32
                    padding: 0
                    focusPolicy: Qt.NoFocus
                    enabled: sidePanel.controller
                        && !sidePanel.controller.bangumi.collectionPending
                    text: sidePanel.controller
                        ? sidePanel.controller.collectionLabel() + "  ▾" : ""
                    Accessible.name: "收藏分类"
                    onClicked: sidePanel.collectionRequested(collectionButton)

                    background: Rectangle {
                        radius: 7
                        color: collectionButton.down
                            ? sidePanel.theme.selected
                            : (collectionButton.hovered
                               ? sidePanel.theme.hover
                               : sidePanel.theme.controlSurface)
                        border.width: 1
                        border.color: collectionButton.enabled
                            ? sidePanel.theme.outlineBorder
                            : sidePanel.theme.hairline
                    }

                    contentItem: Text {
                        text: collectionButton.text
                        color: sidePanel.theme.textPrimary
                        font.pixelSize: 11
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        opacity: collectionButton.enabled ? 1 : 0.55
                    }
                }

                Button {
                    id: recordButton
                    width: (parent.width - parent.spacing) / 2
                    height: 32
                    padding: 0
                    focusPolicy: Qt.NoFocus
                    text: "评价"
                    Accessible.name: "评分与短评"
                    onClicked: sidePanel.recordRequested(recordButton)

                    background: Rectangle {
                        radius: 7
                        color: recordButton.down
                            ? sidePanel.theme.selected
                            : (recordButton.hovered
                               ? sidePanel.theme.hover
                               : sidePanel.theme.controlSurface)
                        border.width: 1
                        border.color: sidePanel.theme.outlineBorder
                    }

                    contentItem: Text {
                        text: recordButton.text
                        color: sidePanel.theme.textPrimary
                        font.pixelSize: 11
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                    }
                }
            }

            Text {
                width: parent.width
                visible: sidePanel.loggedIn && sidePanel.controller
                    && !sidePanel.controller.bangumi.episodeStatesCollected
                    && sidePanel.localWatchCount > 0
                text: "本机已看 " + sidePanel.localWatchCount + " 集 · 收藏后同步"
                color: sidePanel.theme.textMuted
                font.pixelSize: 10
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
            }

            Column {
                width: parent.width
                visible: sidePanel.progressVisible
                spacing: 5

                Item {
                    width: parent.width
                    height: 15

                    Text {
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        text: "已看 " + sidePanel.watchedTotal + " / "
                            + sidePanel.totalEpisodes + " 集"
                        color: sidePanel.theme.textSecondary
                        font.pixelSize: 10
                    }

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: sidePanel.watchedPercent + "%"
                        color: sidePanel.theme.textMuted
                        font.pixelSize: 10
                    }
                }

                Rectangle {
                    width: parent.width
                    height: 4
                    radius: 2
                    color: sidePanel.theme.barTrack

                    Rectangle {
                        width: parent.width * sidePanel.watchedPercent / 100
                        height: parent.height
                        radius: 2
                        color: sidePanel.theme.accent
                    }
                }
            }
        }

        // —— 评分（无卡片开放分区） ——
        Column {
            width: parent.width
            spacing: 8

            Rectangle {
                width: parent.width
                height: 1
                color: sidePanel.theme.divider
            }

            Item {
                width: parent.width
                height: 16

                Text {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: "评分"
                    color: sidePanel.theme.textSecondary
                    font.pixelSize: 11
                    font.bold: true
                    font.letterSpacing: 0.7
                }

                Text {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Bangumi"
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 10
                }
            }

            Item {
                width: parent.width
                height: 30

                Item {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: scoreValueText.implicitWidth + scoreUnit.implicitWidth + 3
                    height: 30

                    Text {
                        id: scoreValueText
                        anchors.left: parent.left
                        anchors.bottom: parent.bottom
                        text: sidePanel.scoreValue > 0
                            ? sidePanel.scoreValue.toFixed(1) : "—"
                        color: sidePanel.theme.textPrimary
                        font.pixelSize: 22
                        font.bold: true
                    }

                    Text {
                        id: scoreUnit
                        anchors.left: scoreValueText.right
                        anchors.leftMargin: 3
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 4
                        text: "/ 10"
                        color: sidePanel.theme.textMuted
                        font.pixelSize: 10
                    }
                }

                Rectangle {
                    visible: sidePanel.rankValue > 0
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    width: rankLabel.implicitWidth + 14
                    height: 20
                    radius: 10
                    color: sidePanel.theme.rankBg

                    Text {
                        id: rankLabel
                        anchors.centerIn: parent
                        text: "排名 " + sidePanel.rankValue
                        color: sidePanel.theme.rankText
                        font.pixelSize: 10
                        font.bold: true
                    }
                }
            }

            Item {
                width: parent.width
                height: 30
                visible: sidePanel.ratingSum > 0

                Row {
                    id: ratingBars
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: parent.height
                    spacing: 3

                    Repeater {
                        model: 10

                        delegate: Item {
                            required property int index

                            width: (ratingBars.width - ratingBars.spacing * 9) / 10
                            height: ratingBars.height

                            Rectangle {
                                anchors.bottom: parent.bottom
                                width: parent.width
                                height: Math.max(4, Math.round(parent.height
                                    * Math.max(0, Number(sidePanel.ratingCounts[index]) || 0)
                                    / sidePanel.ratingMax))
                                radius: 2
                                color: index >= 6
                                    ? sidePanel.theme.barHot : sidePanel.theme.barBase
                            }
                        }
                    }
                }
            }

            Item {
                width: parent.width
                height: 13
                visible: sidePanel.ratingPeople > 0

                Text {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: sidePanel.ratingSum > 0
                    text: "1 分"
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 9
                }

                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.verticalCenter: parent.verticalCenter
                    text: "共 " + sidePanel.formatNumber(sidePanel.ratingPeople) + " 人"
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 9
                }

                Text {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    visible: sidePanel.ratingSum > 0
                    text: "10 分"
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 9
                }
            }
        }

        // —— 收藏（无卡片开放分区） ——
        Column {
            width: parent.width
            spacing: 8

            Rectangle {
                width: parent.width
                height: 1
                color: sidePanel.theme.divider
            }

            Item {
                width: parent.width
                height: 16

                Text {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: "收藏"
                    color: sidePanel.theme.textSecondary
                    font.pixelSize: 11
                    font.bold: true
                    font.letterSpacing: 0.7
                }

                Text {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    text: sidePanel.collectionTotal > 0
                        ? sidePanel.formatNumber(sidePanel.collectionTotal) + " 人" : ""
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 10
                }
            }

            Rectangle {
                visible: sidePanel.collectionTotal > 0
                width: parent.width
                height: 7
                radius: 4
                color: sidePanel.theme.collectionTrack
                clip: true

                Row {
                    id: stackBar
                    width: parent.width
                    height: parent.height
                    spacing: 1

                    Repeater {
                        model: sidePanel.collectionParts

                        delegate: Rectangle {
                            required property var modelData

                            width: sidePanel.collectionTotal > 0
                                ? Math.max(0, (stackBar.width
                                    - stackBar.spacing * Math.max(0,
                                        sidePanel.collectionParts.length - 1))
                                    * modelData.count / sidePanel.collectionTotal)
                                : 0
                            height: stackBar.height
                            color: modelData.color
                        }
                    }
                }
            }

            Flow {
                width: parent.width
                spacing: 8
                visible: sidePanel.collectionTotal > 0

                Repeater {
                    model: sidePanel.collectionItems

                    delegate: Row {
                        required property var modelData
                        spacing: 4

                        Rectangle {
                            width: 6
                            height: 6
                            radius: 2
                            color: modelData.color
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Text {
                            text: modelData.label
                            color: sidePanel.theme.textSecondary
                            font.pixelSize: 10
                        }

                        Text {
                            text: sidePanel.formatNumber(modelData.count)
                            color: sidePanel.theme.textPrimary
                            font.pixelSize: 10
                            font.bold: true
                        }
                    }
                }
            }

            Text {
                visible: sidePanel.collectionTotal === 0
                text: "暂无收藏数据"
                color: sidePanel.theme.textMuted
                font.pixelSize: 10
            }
        }

        // —— 资料（无卡片开放分区，两列网格） ——
        Column {
            width: parent.width
            spacing: 8
            visible: sidePanel.infoItems.length > 0

            Rectangle {
                width: parent.width
                height: 1
                color: sidePanel.theme.divider
            }

            Item {
                width: parent.width
                height: 16

                Text {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: "资料"
                    color: sidePanel.theme.textSecondary
                    font.pixelSize: 11
                    font.bold: true
                    font.letterSpacing: 0.7
                }

                Text {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    text: "共 " + sidePanel.infoItems.length + " 项"
                    color: sidePanel.theme.textMuted
                    font.pixelSize: 10
                }
            }

            Grid {
                id: infoGrid
                width: parent.width
                columns: 2
                columnSpacing: 10
                rowSpacing: 5

                Repeater {
                    model: sidePanel.infoItems

                    delegate: Item {
                        required property var modelData

                        width: (infoGrid.width - infoGrid.columnSpacing) / 2
                        height: Math.max(infoKey.height, infoValue.height)

                        Text {
                            id: infoKey
                            width: Math.min(52, parent.width * 0.42)
                            anchors.left: parent.left
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData.key
                            color: sidePanel.theme.textMuted
                            font.pixelSize: 10
                            elide: Text.ElideRight
                        }

                        Text {
                            id: infoValue
                            anchors.left: infoKey.right
                            anchors.leftMargin: 5
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData.value
                            color: sidePanel.theme.textPrimary
                            opacity: 0.82
                            font.pixelSize: 10
                            elide: Text.ElideRight
                        }

                        HoverHandler {
                            id: infoHover
                        }

                        ToolTip.visible: infoHover.hovered && infoValue.truncated
                        ToolTip.text: modelData.value
                    }
                }
            }
        }
    }
}

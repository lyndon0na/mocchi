pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 播放器右侧常驻面板：当前剧集信息、本篇选集、当前片源。
// 只负责展示和发信号，选源 / 开播仍由详情页和播放器后端处理。
Rectangle {
    id: panel

    property var theme
    property var backend
    property var episodePage
    property var sources: []
    property bool searchBusy: false
    property bool searchFailed: false
    property string searchMessage: ""

    signal closeRequested()
    signal episodeRequested(var item)
    signal sourceRequested(int index)
    signal nextSourceRequested()

    color: theme ? theme.surface : "transparent"

    readonly property var watchedStates: episodePage
        ? (episodePage.episodeStates || ({})) : ({})
    readonly property var subject: episodePage ? episodePage.subject : null

    readonly property var mainEpisodes: {
        if (!episodePage || !Array.isArray(episodePage.episodes))
            return []
        var list = []
        for (var i = 0; i < episodePage.episodes.length; ++i) {
            var item = episodePage.episodes[i]
            if (item.ep_type === 0 && (item.ep > 0 || item.sort > 0))
                list.push(item)
        }
        list.sort(function (left, right) {
            var leftSort = left.sort > 0 ? left.sort : left.ep
            var rightSort = right.sort > 0 ? right.sort : right.ep
            return leftSort - rightSort
        })
        return list
    }

    readonly property int currentIndex: {
        if (!backend || backend.contextEpisodeType !== 0 || backend.contextEpisode <= 0)
            return -1
        var list = mainEpisodes
        for (var i = 0; i < list.length; ++i) {
            if (Math.abs(episodeNumber(list[i]) - backend.contextEpisode) < 0.01)
                return i
        }
        return -1
    }

    readonly property var currentEpisode: currentIndex >= 0
        ? mainEpisodes[currentIndex] : null

    readonly property int watchedCount: {
        var count = 0
        var list = mainEpisodes
        for (var i = 0; i < list.length; ++i) {
            if (watchedStates[list[i].id] === 2)
                count++
        }
        return count
    }

    readonly property string subjectTitle: {
        if (subject && subject.title)
            return subject.title
        if (backend && backend.title) {
            var split = backend.title.indexOf(" · ")
            return split > 0 ? backend.title.slice(0, split) : backend.title
        }
        return "剧集"
    }

    readonly property string subjectMeta: {
        if (!subject)
            return ""
        var parts = []
        if (subject.total_episodes > 0)
            parts.push(subject.total_episodes + " 集")
        if (subject.date)
            parts.push(subject.date)
        if (subject.platform)
            parts.push(subject.platform)
        return parts.join(" · ")
    }

    readonly property string currentLabel: {
        if (currentEpisode && episodePage)
            return episodePage.episodeLabel(currentEpisode)
        if (backend && backend.contextEpisodeLabel.length > 0)
            return backend.contextEpisodeLabel
        if (backend && backend.contextEpisode > 0)
            return "第 " + Math.round(backend.contextEpisode) + " 集"
        return ""
    }

    readonly property string currentTitle: currentEpisode
        ? episodeTitle(currentEpisode) : ""

    readonly property string currentMeta: {
        if (!currentEpisode) {
            var extra = []
            if (backend && backend.contextEpisodeType !== 0)
                extra.push("非本篇")
            if (searchBusy && searchMessage.length > 0)
                extra.push(searchMessage)
            return extra.join(" · ")
        }
        var parts = []
        if (currentEpisode.airdate)
            parts.push(currentEpisode.airdate)
        if (currentEpisode.duration)
            parts.push(currentEpisode.duration)
        if (isUnaired(currentEpisode))
            parts.push("未开播")
        else if (watchedStates[currentEpisode.id] === 2)
            parts.push("已看")
        return parts.join(" · ")
    }

    function episodeNumber(item) {
        return item.ep > 0 ? Math.round(item.ep) : Math.round(item.sort || 0)
    }

    function episodeTitle(item) {
        return item.title || item.name_cn || item.name || "未命名剧集"
    }

    function isUnaired(item) {
        return !!item.airdate
            && item.airdate > Qt.formatDate(new Date(), "yyyy-MM-dd")
    }

    function ensureCurrentVisible() {
        if (currentIndex < 0 || episodeList.height <= 0)
            return
        Qt.callLater(function () {
            episodeList.positionViewAtIndex(currentIndex, ListView.Center)
        })
    }

    onCurrentIndexChanged: ensureCurrentVisible()
    Component.onCompleted: ensureCurrentVisible()

    Rectangle {
        width: 1
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        color: panel.theme ? panel.theme.hairline : "transparent"
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: panel.theme ? panel.theme.gapMd : 12
        anchors.bottomMargin: panel.theme ? panel.theme.gapMd : 12
        spacing: panel.theme ? panel.theme.gapMd : 12

        Item {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            Layout.preferredHeight: 64
            implicitHeight: 64

            Label {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                text: "剧集"
                color: panel.theme ? panel.theme.textPrimary : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                font.bold: true
            }

            PlayerIconButton {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                theme: panel.theme
                iconName: "chevron-right"
                iconSize: 16
                iconColor: panel.theme ? panel.theme.textPrimary : "transparent"
                hoverColor: panel.theme ? panel.theme.hover : "transparent"
                pressedColor: panel.theme ? panel.theme.selected : "transparent"
                Accessible.name: qsTr("收起剧集面板")
                onClicked: panel.closeRequested()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            spacing: panel.theme ? panel.theme.gapSm : 8

            Rectangle {
                Layout.preferredWidth: 48
                Layout.preferredHeight: 68
                radius: panel.theme ? panel.theme.radiusControl : 5
                color: panel.theme ? panel.theme.base : "transparent"
                clip: true

                Image {
                    id: cover
                    anchors.fill: parent
                    source: panel.subject && panel.subject.cover ? panel.subject.cover : ""
                    asynchronous: true
                    cache: true
                    fillMode: Image.PreserveAspectCrop
                    visible: status === Image.Ready
                }

                Label {
                    anchors.centerIn: parent
                    visible: !cover.visible
                    text: panel.subjectTitle.charAt(0) || "?"
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontHeading : 20
                    font.bold: true
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 3

                Label {
                    Layout.fillWidth: true
                    text: panel.subjectTitle
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontSection : 14
                    font.bold: true
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    text: panel.subjectMeta
                    visible: text.length > 0
                    color: panel.theme ? panel.theme.textMuted : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                    elide: Text.ElideRight
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            implicitHeight: currentColumn.implicitHeight
                + (panel.theme ? panel.theme.gapSm * 2 : 16)
            radius: panel.theme ? panel.theme.radiusControl : 5
            color: panel.theme ? panel.theme.selected : "transparent"

            ColumnLayout {
                id: currentColumn
                anchors.fill: parent
                anchors.leftMargin: panel.theme ? panel.theme.gapMd : 12
                anchors.rightMargin: panel.theme ? panel.theme.gapMd : 12
                anchors.topMargin: panel.theme ? panel.theme.gapSm : 8
                anchors.bottomMargin: panel.theme ? panel.theme.gapSm : 8
                spacing: 3

                Label {
                    Layout.fillWidth: true
                    text: panel.currentLabel.length > 0
                        ? panel.currentLabel : "当前剧集"
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                    font.bold: true
                }

                Label {
                    Layout.fillWidth: true
                    text: panel.currentTitle.length > 0
                        ? panel.currentTitle : (panel.searchBusy ? "正在搜索本集片源…" : "暂无剧集标题")
                    color: panel.theme ? panel.theme.textPrimary : "transparent"
                    font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    text: panel.currentMeta
                    visible: text.length > 0
                    color: panel.searchFailed && panel.theme
                        ? panel.theme.danger
                        : (panel.theme ? panel.theme.textMuted : "transparent")
                    font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            spacing: panel.theme ? panel.theme.gapSm : 8

            Label {
                text: "选集"
                color: panel.theme ? panel.theme.textPrimary : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                font.bold: true
            }

            Item { Layout.fillWidth: true }

            Label {
                text: panel.mainEpisodes.length > 0
                    ? "已看 " + panel.watchedCount + " / " + panel.mainEpisodes.length : ""
                color: panel.theme ? panel.theme.textMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            BusyIndicator {
                Layout.preferredWidth: 18
                Layout.preferredHeight: 18
                running: panel.searchBusy
                visible: running
            }
        }

        ListView {
            id: episodeList
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 2
            model: panel.mainEpisodes
            boundsBehavior: Flickable.StopAtBounds

            onHeightChanged: panel.ensureCurrentVisible()

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Rectangle {
                id: episodeRow

                required property var modelData

                readonly property bool current: panel.currentEpisode !== null
                    && modelData.id === panel.currentEpisode.id
                readonly property bool watched: panel.watchedStates[modelData.id] === 2
                readonly property bool unaired: panel.isUnaired(modelData)

                width: ListView.view.width
                height: 50
                radius: panel.theme ? panel.theme.radiusControl : 5
                color: current
                    ? (panel.theme ? panel.theme.selected : "transparent")
                    : (episodeHover.hovered && !unaired && panel.theme
                        ? panel.theme.hover : "transparent")
                opacity: unaired ? 0.45 : 1

                HoverHandler {
                    id: episodeHover
                    cursorShape: episodeRow.unaired
                        || episodeRow.current
                        ? Qt.ArrowCursor : Qt.PointingHandCursor
                }

                TapHandler {
                    enabled: !episodeRow.unaired && !episodeRow.current
                    onTapped: panel.episodeRequested(episodeRow.modelData)
                }

                Rectangle {
                    width: 2
                    height: 24
                    radius: 1
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    color: panel.theme ? panel.theme.accent : "transparent"
                    visible: episodeRow.current
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: panel.theme ? panel.theme.gapSm : 8
                    anchors.rightMargin: panel.theme
                        ? panel.theme.gapSm + panel.theme.gapMd : 20
                    spacing: panel.theme ? panel.theme.gapSm : 8

                    Label {
                        Layout.preferredWidth: 28
                        horizontalAlignment: Text.AlignRight
                        text: episodeRow.modelData.number
                        color: episodeRow.current && panel.theme
                            ? panel.theme.textPrimary
                            : (panel.theme ? panel.theme.textMuted : "transparent")
                        font.pixelSize: panel.theme ? panel.theme.fontBody : 13
                        font.bold: episodeRow.current
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 1

                        Label {
                            Layout.fillWidth: true
                            text: panel.episodeTitle(episodeRow.modelData)
                            color: panel.theme ? panel.theme.textPrimary : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                            font.bold: episodeRow.current
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: episodeRow.unaired
                            text: "未开播"
                            color: panel.theme ? panel.theme.textMuted : "transparent"
                            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
                        }
                    }

                    Label {
                        text: episodeRow.watched ? "✓" : ""
                        color: panel.theme ? panel.theme.textMuted : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        visible: episodeRow.watched
                    }
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            implicitHeight: 1
            color: panel.theme ? panel.theme.hairline : "transparent"
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            spacing: panel.theme ? panel.theme.gapSm : 8

            Label {
                text: "片源"
                color: panel.theme ? panel.theme.textPrimary : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                font.bold: true
            }

            Label {
                text: panel.sources.length > 0
                    ? panel.sources.length + " 个候选" : ""
                color: panel.theme ? panel.theme.textMuted : "transparent"
                font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            }

            Item { Layout.fillWidth: true }

            PlayerIconButton {
                theme: panel.theme
                iconName: "refresh"
                iconSize: 16
                iconColor: panel.theme ? panel.theme.textPrimary : "transparent"
                hoverColor: panel.theme ? panel.theme.hover : "transparent"
                pressedColor: panel.theme ? panel.theme.selected : "transparent"
                enabled: panel.backend && panel.backend.canTryNextSource
                Accessible.name: qsTr("换下一个源")
                onClicked: panel.nextSourceRequested()
            }
        }

        Label {
            Layout.fillWidth: true
            Layout.rightMargin: panel.theme ? panel.theme.gapMd : 12
            visible: panel.sources.length === 0 || panel.searchBusy
            text: panel.searchBusy
                ? "正在搜索本集片源…"
                : (panel.backend && panel.backend.resolving
                    ? "正在解析片源…" : "暂无候选片源")
            color: panel.theme ? panel.theme.textMuted : "transparent"
            font.pixelSize: panel.theme ? panel.theme.fontCaption : 11
            elide: Text.ElideRight
        }

        ListView {
            id: sourceList
            Layout.fillWidth: true
            Layout.preferredHeight: panel.sources.length === 0 || panel.searchBusy
                ? 0 : Math.min(132, panel.sources.length * 40)
            visible: panel.sources.length > 0 && !panel.searchBusy
            clip: true
            spacing: 2
            model: panel.sources
            boundsBehavior: Flickable.StopAtBounds

            ScrollBar.vertical: KScrollBar { theme: panel.theme }

            delegate: Rectangle {
                id: sourceRow

                required property var modelData

                readonly property bool active: !!modelData.active

                width: ListView.view.width
                height: 38
                radius: panel.theme ? panel.theme.radiusControl : 5
                color: active
                    ? (panel.theme ? panel.theme.selected : "transparent")
                    : (sourceHover.hovered && panel.theme
                        ? panel.theme.hover : "transparent")

                HoverHandler {
                    id: sourceHover
                    cursorShape: sourceRow.active
                        ? Qt.ArrowCursor : Qt.PointingHandCursor
                }

                TapHandler {
                    enabled: !sourceRow.active
                    onTapped: panel.sourceRequested(sourceRow.modelData.index)
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: panel.theme ? panel.theme.gapSm : 8
                    anchors.rightMargin: panel.theme
                        ? panel.theme.gapSm + panel.theme.gapMd : 20
                    spacing: panel.theme ? panel.theme.gapSm : 8

                    Label {
                        Layout.fillWidth: true
                        text: sourceRow.modelData.label
                        color: panel.theme ? panel.theme.textPrimary : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        elide: Text.ElideRight
                    }

                    Label {
                        text: sourceRow.active ? "✓" : ""
                        color: panel.theme ? panel.theme.accent : "transparent"
                        font.pixelSize: panel.theme ? panel.theme.fontMeta : 12
                        visible: sourceRow.active
                    }
                }
            }
        }
    }
}

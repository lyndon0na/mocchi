import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 下载页：后台 BT 任务 + 已落盘资源的统一入口。
// 退出播放器时未完成的 BT 下载会自动转交给 Rust 下载管理器，切页后继续。
// 本地缓存按番剧在左侧导航，右侧只显示选中番剧的文件详情。
Item {
    id: page

    property var downloads
    property var backend
    property var theme
    property bool active: false
    property var items: []
    property var groups: []
    property string lastJson: ""
    property string lastLibraryJson: ""
    property string selectedKey: ""

    signal playRequested(string id)
    signal playerRequested()

    readonly property var activeItems: page.items.filter(function (item) {
        return item.status === "preparing" || item.status === "downloading"
    })
    readonly property var finishedItems: page.items.filter(function (item) {
        return item.status !== "preparing" && item.status !== "downloading"
                && item.status !== "verifying" && item.status !== "seeding"
    })
    readonly property int seedingCount: page.downloads ? page.downloads.seedingCount : 0
    readonly property int pausedSeedCount: page.downloads ? page.downloads.pausedSeedCount : 0
    readonly property bool hasTasks: page.activeItems.length > 0
                                      || page.finishedItems.length > 0
    readonly property bool tasksSelected: page.selectedKey === "__tasks__"
    readonly property var selectedGroup: page.groupForKey(page.selectedKey)
    readonly property bool hasContent: page.hasTasks || page.groups.length > 0
    readonly property int navWidth: Math.max(200, Math.min(300,
                                                          Math.round(page.width * 0.24)))

    function summaryText() {
        var parts = ["下载中 " + page.activeItems.length,
                     "做种中 " + page.seedingCount,
                     "缓存 " + page.groups.length + " 部"]
        if (page.pausedSeedCount > 0)
            parts.push("暂停 " + page.pausedSeedCount)
        return parts.join(" · ")
    }

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function groupForKey(key) {
        for (var i = 0; i < page.groups.length; ++i) {
            if (page.groups[i].key === key)
                return page.groups[i]
        }
        return null
    }

    function ensureSelection() {
        if (page.tasksSelected && page.hasTasks)
            return
        if (page.selectedGroup)
            return
        if (page.activeItems.length > 0 && page.hasTasks)
            page.selectedKey = "__tasks__"
        else if (page.groups.length > 0)
            page.selectedKey = page.groups[0].key
        else if (page.hasTasks)
            page.selectedKey = "__tasks__"
        else
            page.selectedKey = ""
    }

    function taskNavMeta() {
        var parts = []
        if (page.activeItems.length > 0)
            parts.push("进行中 " + page.activeItems.length)
        if (page.finishedItems.length > 0)
            parts.push("记录 " + page.finishedItems.length)
        return parts.join(" · ")
    }

    function sync() {
        var text = page.downloads ? page.downloads.json : "[]"
        if (text !== page.lastJson) {
            page.lastJson = text
            page.items = page.parseItems(text)
        }
        var library = page.downloads ? page.downloads.libraryJson : "[]"
        if (library !== page.lastLibraryJson) {
            page.lastLibraryJson = library
            page.groups = page.parseItems(library)
        }
        page.ensureSelection()
    }

    Connections {
        target: page.downloads
        function onChanged() {
            if (page.active)
                page.sync()
        }
    }

    Component.onCompleted: page.sync()

    onActiveChanged: {
        if (!active || !page.downloads)
            return
        Qt.callLater(function () {
            if (!page.active || !page.downloads)
                return
            page.downloads.refresh()
            page.sync()
            page.ensureSelection()
        })
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.rightMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            spacing: theme.gapSm

            Label {
                text: "下载"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Rectangle {
                Layout.alignment: Qt.AlignVCenter
                Layout.preferredWidth: 1
                Layout.preferredHeight: 18
                color: theme.hairline
            }

            ElidedLabel {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: page.summaryText()
                color: theme.textSecondary
                font.pixelSize: theme.fontMeta
                elide: Text.ElideRight
                maximumLineCount: 1
            }

            KFlatButton {
                Layout.preferredWidth: 76
                theme: page.theme
                text: "全部暂停"
                enabled: page.downloads !== null && page.downloads.activeCount > 0
                onClicked: page.downloads.pauseAll()
            }

            KFlatButton {
                Layout.preferredWidth: 76
                theme: page.theme
                text: "全部继续"
                enabled: page.downloads !== null && page.downloads.resumableCount > 0
                onClicked: page.downloads.resumeAll()
            }
        }

        RowLayout {
            id: bodyRow
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            ColumnLayout {
                id: navColumn
                Layout.minimumWidth: page.hasContent ? page.navWidth : 0
                Layout.maximumWidth: page.hasContent ? page.navWidth : 0
                Layout.preferredWidth: page.hasContent ? page.navWidth : 0
                Layout.fillHeight: true
                spacing: theme.gapSm
                visible: page.hasContent

                Rectangle {
                    id: tasksNav
                    Layout.fillWidth: true
                    implicitHeight: 54
                    visible: page.hasTasks
                    radius: theme.radiusControl
                    color: page.tasksSelected
                           ? theme.selected
                           : (tasksHover.hovered ? theme.hover : "transparent")
                    border.width: page.tasksSelected ? 1 : 0
                    border.color: page.tasksSelected ? theme.accent : "transparent"

                    HoverHandler {
                        id: tasksHover
                        cursorShape: Qt.PointingHandCursor
                    }

                    MouseArea {
                        id: tasksPointer
                        anchors.fill: parent
                        onClicked: page.selectedKey = "__tasks__"
                    }

                    RowLayout {
                        anchors.fill: parent
                        anchors.margins: 6
                        spacing: theme.gapSm

                        Rectangle {
                            Layout.preferredWidth: 38
                            Layout.preferredHeight: 38
                            radius: theme.radiusControl
                            color: theme.chipSurface

                            NavIcon {
                                anchors.centerIn: parent
                                name: "download"
                                color: page.tasksSelected ? theme.accentText
                                                          : theme.textSecondary
                                implicitWidth: 18
                                implicitHeight: 18
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 1

                            ElidedLabel {
                                Layout.fillWidth: true
                                text: "任务"
                                color: theme.textPrimary
                                font.pixelSize: theme.fontBody
                                font.bold: true
                                elide: Text.ElideRight
                                maximumLineCount: 1
                            }

                            ElidedLabel {
                                Layout.fillWidth: true
                                text: page.taskNavMeta()
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                elide: Text.ElideRight
                                maximumLineCount: 1
                            }
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    visible: page.hasTasks && page.groups.length > 0
                    color: theme.hairline
                }

                ListView {
                    id: cacheList
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    visible: page.groups.length > 0
                    clip: true
                    model: page.groups
                    spacing: 2
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: KScrollBar {
                        id: cacheScroll
                        theme: page.theme
                    }

                    delegate: CacheGroupNav {
                        required property var modelData

                        width: ListView.view.width
                               - (cacheScroll.visible ? cacheScroll.width : 0)
                        item: modelData
                        theme: page.theme
                        selected: page.selectedKey === modelData.key
                        onClicked: page.selectedKey = modelData.key
                    }
                }

                Label {
                    Layout.fillWidth: true
                    visible: page.groups.length === 0
                    text: "暂无缓存"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }

                Item {
                    Layout.fillHeight: true
                    visible: page.groups.length === 0
                }
            }

            Rectangle {
                Layout.fillHeight: true
                Layout.preferredWidth: 1
                visible: page.hasContent
                color: theme.hairline
            }

            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.leftMargin: page.hasContent ? theme.gapSm : 0

                Flickable {
                    id: taskFlick
                    anchors.fill: parent
                    visible: page.tasksSelected
                    clip: true
                    contentWidth: width
                    contentHeight: taskColumn.implicitHeight + theme.gapLg
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: KScrollBar {
                        id: taskScroll
                        theme: page.theme
                    }

                    Column {
                        id: taskColumn
                        width: parent.width - (taskScroll.visible ? taskScroll.width : 0)
                        spacing: theme.gapSm

                        Label {
                            visible: page.activeItems.length > 0
                            text: "正在下载"
                            color: theme.textSecondary
                            font.pixelSize: theme.fontSection
                            font.bold: true
                            topPadding: 2
                            bottomPadding: 2
                        }

                        Repeater {
                            model: page.activeItems.length

                            delegate: DownloadRow {
                                required property int index
                                item: page.activeItems[index] || null
                                theme: page.theme
                                downloads: page.downloads
                                groups: page.groups
                                onPlayRequested: function (id) { page.playRequested(id) }
                            }
                        }

                        Label {
                            visible: page.finishedItems.length > 0
                            text: "记录"
                            color: theme.textSecondary
                            font.pixelSize: theme.fontSection
                            font.bold: true
                            topPadding: page.activeItems.length > 0 ? 10 : 2
                            bottomPadding: 2
                        }

                        Repeater {
                            model: page.finishedItems.length

                            delegate: DownloadRow {
                                required property int index
                                item: page.finishedItems[index] || null
                                theme: page.theme
                                downloads: page.downloads
                                groups: page.groups
                                onPlayRequested: function (id) { page.playRequested(id) }
                            }
                        }
                    }
                }

                CacheGroup {
                    anchors.fill: parent
                    visible: page.selectedGroup !== null && !page.tasksSelected
                    item: page.selectedGroup
                    theme: page.theme
                    downloads: page.downloads
                    onPlayRequested: function (source, episode, title, subjectId,
                                               subjectTitle, episodeLabel, cover) {
                        page.backend.playCached(source, episode, title, subjectId,
                                                subjectTitle, episodeLabel, cover)
                        page.playerRequested()
                    }
                    onDownloadRequested: function (source, episode, title, subjectId,
                                                   subjectTitle, episodeLabel, cover,
                                                   fileName) {
                        page.downloads.downloadCached(source, episode, title, subjectId,
                                                      subjectTitle, episodeLabel, cover,
                                                      fileName)
                    }
                    onSeedRequested: function (source, episode, title, subjectId,
                                                subjectTitle, episodeLabel, cover,
                                                fileName) {
                        page.downloads.seedCached(source, episode, title, subjectId,
                                                  subjectTitle, episodeLabel, cover,
                                                  fileName)
                    }
                }

                Column {
                    anchors.centerIn: parent
                    width: Math.min(parent.width, 420)
                    spacing: 8
                    visible: !page.hasContent

                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: "还没有下载或缓存"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Label {
                        width: parent.width
                        text: "在播放器「更多」中选择「后台下载本集」"
                        color: theme.textMuted
                        font.pixelSize: theme.fontBody
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
    }

}

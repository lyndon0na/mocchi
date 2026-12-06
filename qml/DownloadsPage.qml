import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 下载页：后台 BT 任务 + 已落盘资源的统一入口。
// 退出播放器时未完成的 BT 下载会自动转交给 Rust 下载管理器，切页后继续。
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

    signal playRequested(string id)
    signal playerRequested()

    readonly property var activeItems: page.items.filter(function (item) {
        return item.status === "preparing" || item.status === "downloading"
    })
    readonly property var finishedItems: page.items.filter(function (item) {
        return item.status !== "preparing" && item.status !== "downloading"
                && item.status !== "verifying" && item.status !== "seeding"
    })
    readonly property int seedingCount: page.items.filter(function (item) {
        return item.status === "seeding"
    }).length
    readonly property int pausedSeedCount: page.items.filter(function (item) {
        return item.paused_seed === true
    }).length
    readonly property real seedUploadedBytes: page.items.reduce(function (total, item) {
        return total + (item.uploaded_bytes || 0)
    }, 0)
    readonly property real seedUploadedSpeed: page.items.reduce(function (total, item) {
        return total + (item.upload_bytes_per_second || 0)
    }, 0)

    function formatBytes(value) {
        if (!isFinite(value) || value <= 0)
            return "0 B"
        var units = ["B", "KiB", "MiB", "GiB", "TiB"]
        var amount = value
        var unit = 0
        while (amount >= 1024 && unit < units.length - 1) {
            amount /= 1024
            unit += 1
        }
        var digits = unit === 0 ? 0 : (amount >= 10 ? 0 : 1)
        return amount.toFixed(digits) + " " + units[unit]
    }

    function formatSpeed(value) {
        return page.formatBytes(value) + "/s"
    }

    function seedSummaryText() {
        var parts = []
        if (page.seedingCount > 0) {
            parts.push("做种中 " + page.seedingCount + " 个")
            if (page.pausedSeedCount > 0)
                parts.push("已暂停 " + page.pausedSeedCount + " 个")
        } else if (page.pausedSeedCount > 0) {
            parts.push("已暂停做种 " + page.pausedSeedCount + " 个")
        } else {
            parts.push("未做种")
        }
        if (page.seedUploadedSpeed > 0)
            parts.push("↑ " + page.formatSpeed(page.seedUploadedSpeed))
        parts.push("累计上传 " + page.formatBytes(page.seedUploadedBytes))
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
    }

    Connections {
        target: page.downloads
        function onChanged() {
            page.sync()
        }
    }

    Component.onCompleted: page.sync()

    onActiveChanged: {
        if (active && page.downloads) {
            page.downloads.refresh()
            page.sync()
        }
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

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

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

                    Label {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        text: page.seedSummaryText()
                        color: theme.textSecondary
                        font.pixelSize: theme.fontMeta
                        elide: Text.ElideRight
                        maximumLineCount: 1
                    }
                }

                Label {
                    Layout.fillWidth: true
                    text: "BT 后台任务与本地缓存 · 后台 "
                          + (page.downloads ? page.downloads.activeCount : 0)
                          + " · 缓存 " + page.groups.length + " 部"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                    elide: Text.ElideRight
                }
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

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            Flickable {
                id: flick
                anchors.fill: parent
                clip: true
                contentWidth: width
                contentHeight: listColumn.implicitHeight
                boundsBehavior: Flickable.StopAtBounds

                Column {
                    id: listColumn
                    width: flick.width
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
                        text: "下载记录"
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

                    Label {
                        visible: page.groups.length > 0
                        text: "本地缓存 · 按番剧"
                        color: theme.textSecondary
                        font.pixelSize: theme.fontSection
                        font.bold: true
                        topPadding: 10
                        bottomPadding: 2
                    }

                    Repeater {
                        model: page.groups

                        delegate: CacheGroup {
                            required property var modelData
                            item: modelData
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
                    }

                    Column {
                        width: parent.width
                        topPadding: 64
                        spacing: 8
                        visible: page.items.length === 0 && page.groups.length === 0

                        Label {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: "还没有下载任务或本地缓存"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontSectionLarge
                            font.bold: true
                        }

                        Label {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: Math.min(parent.width, 420)
                            text: "播放 BT 资源时直接离开播放器，未完成的下载会自动转入后台继续；下载完成后会留在「本地缓存」里做种，只上传本地已有分片。也可以在「更多」里手动选择「后台下载本集」。"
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

}

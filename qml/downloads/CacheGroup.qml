import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 本地缓存右侧详情：表头、文件行和汇总底栏固定，只让文件区滚动。
Rectangle {
    id: group

    property var item: null
    property var theme
    property var downloads
    property var pendingDelete: null
    property var menuEntry: null
    property var menuAnchor: null

    readonly property var fileItems: item && item.items ? item.items : []
    readonly property int rowHeight: 62
    readonly property int episodeColumnWidth: 64
    readonly property int sizeColumnWidth: width >= 560 ? 76 : 0
    readonly property int statusColumnWidth: width >= 760 ? 116 : 0
    readonly property int actionColumnWidth: 108
    readonly property int sideMargin: theme.gapMd
    readonly property int columnGap: theme.gapSm
    readonly property real laneWidth: fileList.width
                                         - (fileScroll.visible ? fileScroll.width : 0)
    readonly property int fileColumnX: sideMargin + episodeColumnWidth + columnGap
    readonly property int fileColumnWidth: Math.max(120,
        laneWidth - sideMargin * 2 - episodeColumnWidth - sizeColumnWidth
        - statusColumnWidth - actionColumnWidth
        - columnGap * (2 + (sizeColumnWidth > 0 ? 1 : 0)
                       + (statusColumnWidth > 0 ? 1 : 0)))
    readonly property int sizeColumnX: fileColumnX + fileColumnWidth + columnGap
    readonly property int statusColumnX: sizeColumnX + sizeColumnWidth
                                         + (sizeColumnWidth > 0 ? columnGap : 0)
    readonly property int actionColumnX: laneWidth - sideMargin - actionColumnWidth

    signal playRequested(string source, real episode, string title, int subjectId,
                         string subjectTitle, string episodeLabel, string cover)
    signal downloadRequested(string source, real episode, string title, int subjectId,
                             string subjectTitle, string episodeLabel, string cover,
                             string fileName)
    signal seedRequested(string source, real episode, string title, int subjectId,
                         string subjectTitle, string episodeLabel, string cover,
                         string fileName)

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
        return formatBytes(value) + "/s"
    }

    function peerText(peers, leechers) {
        var connected = peers || 0
        var downloading = leechers || 0
        if (downloading > 0)
            return downloading + " 个下载者"
        if (connected > 0)
            return connected + " 个 peer"
        return "等待 peer"
    }

    function seedDiagnostics(entry) {
        var parts = []
        if (entry.listen_port > 0)
            parts.push("端口 " + entry.listen_port)
        if (entry.tracker_count > 0)
            parts.push(entry.tracker_count + " 个 tracker")
        else
            parts.push("无 tracker")
        if (!entry.dht_enabled)
            parts.push("DHT 关闭")
        else if (entry.dht_nodes > 0)
            parts.push("DHT " + entry.dht_nodes + " 节点")
        else
            parts.push("DHT 连接中")
        return parts.join(" · ")
    }

    function fileMeta(entry) {
        var text = entry.file_name || ""
        var parts = []
        if (/blu-?ray|bdrip|bdremux/i.test(text))
            parts.push("BluRay")
        else if (/web-?dl/i.test(text))
            parts.push("WEB-DL")
        else if (/web-?rip/i.test(text))
            parts.push("WebRip")

        if (/2160p|4k/i.test(text))
            parts.push("2160p")
        else if (/1080p/i.test(text))
            parts.push("1080p")
        else if (/720p/i.test(text))
            parts.push("720p")

        var codec = ""
        if (/hevc|h\.?265|x265/i.test(text))
            codec = "HEVC"
        else if (/avc|h\.?264|x264/i.test(text))
            codec = "H.264"
        else if (/av1/i.test(text))
            codec = "AV1"
        if (codec.length > 0) {
            if (/10bit|10-bit/i.test(text))
                codec += " 10bit"
            else if (/8bit|8-bit/i.test(text))
                codec += " 8bit"
            parts.push(codec)
        }

        if (/eac3|e-ac-3/i.test(text))
            parts.push("EAC3")
        else if (/dts/i.test(text))
            parts.push("DTS")
        else if (/flac/i.test(text))
            parts.push("FLAC")
        else if (/aac/i.test(text))
            parts.push("AAC")
        else if (/opus/i.test(text))
            parts.push("Opus")
        else if (/ac3/i.test(text))
            parts.push("AC3")

        if (/chs\s*&\s*cht|chs\+cht|简繁/i.test(text))
            parts.push("简繁")
        else if (/chs|简体/i.test(text))
            parts.push("简中")
        else if (/cht|繁體|繁体/i.test(text))
            parts.push("繁中")

        return parts.join(" · ")
    }

    function fileDetail(entry) {
        var meta = fileMeta(entry)
        if (group.statusColumnWidth > 0)
            return meta
        return meta.length > 0 ? meta + " · " + statusText(entry) : statusText(entry)
    }

    function statusText(entry) {
        if (entry.verifying)
            return "校验中"
        if (entry.seeding) {
            var speed = entry.upload_bytes_per_second || 0
            return speed > 0 ? "做种中 · ↑ " + formatSpeed(speed) : "做种中"
        }
        if (!entry.complete)
            return "未完成 " + Math.round((entry.progress || 0) * 100) + "%"
        if (entry.paused)
            return "已暂停做种"
        return "已缓存"
    }

    function statusColor(entry) {
        if (entry.seeding)
            return group.theme.success
        if (entry.verifying)
            return group.theme.accentText
        if (!entry.complete)
            return group.theme.textSecondary
        return group.theme.textMuted
    }

    function seedingCount() {
        var count = 0
        for (var i = 0; i < group.fileItems.length; ++i) {
            if (group.fileItems[i].seeding)
                count += 1
        }
        return count
    }

    function uploadSpeed() {
        var speed = 0
        for (var i = 0; i < group.fileItems.length; ++i) {
            if (group.fileItems[i].seeding)
                speed += group.fileItems[i].upload_bytes_per_second || 0
        }
        return speed
    }

    function footerTransferText() {
        var parts = []
        var seeding = group.seedingCount()
        if (seeding > 0)
            parts.push("做种中 " + seeding)
        var speed = group.uploadSpeed()
        if (speed > 0)
            parts.push("↑ " + group.formatSpeed(speed))
        return parts.join(" · ")
    }

    function playEntry(entry) {
        group.playRequested(entry.source, entry.episode, entry.title,
                            entry.subject_id, entry.subject_title,
                            entry.episode_label, entry.cover)
    }

    function resumeEntry(entry) {
        group.downloadRequested(entry.source, entry.episode, entry.title,
                                entry.subject_id, entry.subject_title,
                                entry.episode_label, entry.cover, entry.file_name)
    }

    function seedEntry(entry) {
        group.seedRequested(entry.source, entry.episode, entry.title,
                            entry.subject_id, entry.subject_title,
                            entry.episode_label, entry.cover, entry.file_name)
    }

    function stopEntry(entry) {
        if (group.downloads && entry.task_id.length > 0)
            group.downloads.cancel(entry.task_id)
    }

    function openMenu(entry, anchor) {
        group.menuEntry = entry
        group.menuAnchor = anchor
        fileMenu.open()
    }

    function requestDelete(entry) {
        group.pendingDelete = entry
        deleteDialog.open()
    }

    width: parent ? parent.width : 0
    height: parent ? parent.height : 0
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.width: 1
    border.color: theme.hairline

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: 34

            Item {
                width: group.laneWidth
                height: parent.height

                Label {
                    x: group.sideMargin
                    width: group.episodeColumnWidth
                    height: parent.height
                    text: "集数"
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontCaption
                    font.bold: true
                    verticalAlignment: Text.AlignVCenter
                }

                Label {
                    x: group.fileColumnX
                    width: group.fileColumnWidth
                    height: parent.height
                    text: "文件"
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontCaption
                    font.bold: true
                    verticalAlignment: Text.AlignVCenter
                }

                Label {
                    x: group.sizeColumnX
                    width: group.sizeColumnWidth
                    height: parent.height
                    visible: group.sizeColumnWidth > 0
                    text: "大小"
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontCaption
                    font.bold: true
                    horizontalAlignment: Text.AlignRight
                    verticalAlignment: Text.AlignVCenter
                }

                Label {
                    x: group.statusColumnX
                    width: group.statusColumnWidth
                    height: parent.height
                    visible: group.statusColumnWidth > 0
                    text: "状态"
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontCaption
                    font.bold: true
                    verticalAlignment: Text.AlignVCenter
                }

                Label {
                    x: group.actionColumnX
                    width: group.actionColumnWidth
                    height: parent.height
                    text: "操作"
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontCaption
                    font.bold: true
                    horizontalAlignment: Text.AlignRight
                    verticalAlignment: Text.AlignVCenter
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: group.theme.hairline
        }

        ListView {
            id: fileList
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: group.fileItems
            spacing: 0
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar {
                id: fileScroll
                theme: group.theme
            }

            delegate: Rectangle {
                id: fileRow
                required property var modelData
                required property int index

                width: group.laneWidth
                height: group.rowHeight
                color: rowHover.hovered ? group.theme.hover : "transparent"

                HoverHandler {
                    id: rowHover
                }

                Label {
                    x: group.sideMargin
                    width: group.episodeColumnWidth
                    height: parent.height
                    text: modelData.episode_label
                    color: group.theme.textSecondary
                    font.pixelSize: group.theme.fontMeta
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    verticalAlignment: Text.AlignVCenter
                }

                Item {
                    x: group.fileColumnX
                    width: group.fileColumnWidth
                    height: parent.height

                    ColumnLayout {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 2

                        Label {
                            Layout.fillWidth: true
                            text: modelData.file_name
                            color: group.theme.textPrimary
                            font.pixelSize: group.theme.fontBody
                            font.bold: true
                            elide: Text.ElideRight
                            maximumLineCount: 1

                            HoverHandler {
                                id: titleHover
                            }

                            ToolTip.text: modelData.file_name
                            ToolTip.delay: 650
                            ToolTip.visible: titleHover.hovered
                        }

                        Label {
                            Layout.fillWidth: true
                            text: group.fileDetail(modelData)
                            color: group.theme.textMuted
                            font.pixelSize: group.theme.fontCaption
                            elide: Text.ElideRight
                            maximumLineCount: 1
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 2
                            visible: !modelData.complete
                            radius: 1
                            color: group.theme.hairline

                            Rectangle {
                                width: parent.width * Math.max(0, Math.min(1,
                                                                           modelData.progress || 0))
                                height: parent.height
                                radius: parent.radius
                                color: group.theme.accent
                            }
                        }
                    }
                }

                Label {
                    x: group.sizeColumnX
                    width: group.sizeColumnWidth
                    height: parent.height
                    visible: group.sizeColumnWidth > 0
                    text: group.formatBytes(modelData.complete
                                            ? modelData.total_bytes
                                            : modelData.bytes)
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontMeta
                    horizontalAlignment: Text.AlignRight
                    verticalAlignment: Text.AlignVCenter
                }

                Label {
                    x: group.statusColumnX
                    width: group.statusColumnWidth
                    height: parent.height
                    visible: group.statusColumnWidth > 0
                    text: group.statusText(modelData)
                    color: group.statusColor(modelData)
                    font.pixelSize: group.theme.fontMeta
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    verticalAlignment: Text.AlignVCenter

                    HoverHandler {
                        id: statusHover
                    }

                    ToolTip.text: modelData.seeding
                                  ? group.seedDiagnostics(modelData)
                                    + " · " + group.peerText(modelData.peers,
                                                             modelData.leechers)
                                  : ""
                    ToolTip.delay: 650
                    ToolTip.visible: statusHover.hovered && modelData.seeding
                }

                RowLayout {
                    x: group.actionColumnX
                    width: group.actionColumnWidth
                    height: parent.height
                    spacing: group.theme.gapXs

                    Item { Layout.fillWidth: true }

                    KFlatButton {
                        Layout.preferredWidth: 52
                        theme: group.theme
                        text: modelData.complete ? "播放" : "继续"
                        onClicked: modelData.complete
                                   ? group.playEntry(modelData)
                                   : group.resumeEntry(modelData)
                    }

                    Rectangle {
                        id: moreButton
                        Layout.preferredWidth: 28
                        Layout.preferredHeight: 28
                        radius: group.theme.radiusControl
                        color: morePointer.containsMouse
                               ? group.theme.hover : "transparent"

                        NavIcon {
                            anchors.centerIn: parent
                            name: "dots"
                            color: group.theme.textSecondary
                            implicitWidth: 16
                            implicitHeight: 16
                        }

                        MouseArea {
                            id: morePointer
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: group.openMenu(modelData, moreButton)
                        }
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 1
                    color: group.theme.hairline
                    visible: index < group.fileItems.length - 1
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: group.theme.hairline
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 40
            Layout.leftMargin: group.theme.gapMd
            Layout.rightMargin: group.theme.gapMd
            spacing: group.theme.gapSm

            Label {
                text: group.fileItems.length + " 个文件 · "
                      + group.formatBytes(group.item ? group.item.total_bytes : 0)
                color: group.theme.textMuted
                font.pixelSize: group.theme.fontMeta
                elide: Text.ElideRight
            }

            Item { Layout.fillWidth: true }

            Label {
                text: group.footerTransferText()
                visible: text.length > 0
                color: group.theme.textSecondary
                font.pixelSize: group.theme.fontMeta
                elide: Text.ElideRight
            }
        }
    }

    Menu {
        id: fileMenu
        parent: group
        width: 156
        padding: group.theme.gapXs
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        onAboutToShow: {
            if (!group.menuAnchor)
                return
            var point = group.menuAnchor.mapToItem(
                        group, group.menuAnchor.width, group.menuAnchor.height + 2)
            x = Math.max(group.theme.gapSm,
                         Math.min(group.width - width - group.theme.gapSm,
                                  point.x - width))
            y = Math.max(group.theme.gapSm,
                         Math.min(group.height - height - group.theme.gapSm, point.y))
        }

        onClosed: {
            group.menuEntry = null
            group.menuAnchor = null
        }

        background: Rectangle {
            color: group.theme.surfaceRaised
            radius: group.theme.radiusSurface
            border.width: 1
            border.color: group.theme.hairline
        }

        component FileMenuItem: MenuItem {
            id: fileAction

            padding: group.theme.gapSm

            contentItem: Label {
                text: fileAction.text
                color: fileAction.enabled ? group.theme.textPrimary
                                          : group.theme.textMuted
                font.pixelSize: group.theme.fontMeta
                verticalAlignment: Text.AlignVCenter
            }

            background: Rectangle {
                radius: group.theme.radiusControl
                color: fileAction.down
                       ? group.theme.selected
                       : (fileAction.highlighted ? group.theme.hover : "transparent")
            }
        }

        FileMenuItem {
            visible: group.menuEntry !== null && !group.menuEntry.complete
            text: "播放已缓存部分"
            onTriggered: group.playEntry(group.menuEntry)
        }

        FileMenuItem {
            visible: group.menuEntry !== null && group.menuEntry.complete
                     && !group.menuEntry.seeding && !group.menuEntry.verifying
                     && group.menuEntry.source.length > 0
            text: "继续做种"
            onTriggered: group.seedEntry(group.menuEntry)
        }

        FileMenuItem {
            visible: group.menuEntry !== null
                     && (group.menuEntry.seeding || group.menuEntry.verifying)
            text: "停止做种"
            onTriggered: group.stopEntry(group.menuEntry)
        }

        MenuSeparator {
            visible: group.menuEntry !== null
                     && (!group.menuEntry.complete || group.menuEntry.seeding
                         || group.menuEntry.verifying
                         || (group.menuEntry.complete && group.menuEntry.source.length > 0))
            contentItem: Rectangle {
                implicitHeight: 1
                color: group.theme.hairline
            }
        }

        FileMenuItem {
            visible: group.menuEntry !== null
            text: "删除缓存"
            onTriggered: {
                var target = group.menuEntry
                if (target)
                    group.requestDelete(target)
            }
        }
    }

    Dialog {
        id: deleteDialog

        title: "删除缓存"
        modal: true
        width: 440
        padding: group.theme.gapLg
        standardButtons: Dialog.NoButton

        background: Rectangle {
            color: group.theme.surfaceRaised
            radius: group.theme.radiusSurface
            border.color: group.theme.hairline
        }

        contentItem: ColumnLayout {
            spacing: group.theme.gapMd

            Label {
                Layout.fillWidth: true
                text: group.pendingDelete ? group.pendingDelete.file_name : ""
                color: group.theme.textPrimary
                font.pixelSize: group.theme.fontBody
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
            }

            Label {
                Layout.fillWidth: true
                text: "删除后需重新下载"
                color: group.theme.textMuted
                font.pixelSize: group.theme.fontMeta
                wrapMode: Text.Wrap
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: group.theme.gapSm

                Item { Layout.fillWidth: true }

                KFlatButton {
                    theme: group.theme
                    variant: "outline"
                    text: "取消"
                    focusPolicy: Qt.NoFocus
                    onClicked: deleteDialog.close()
                }

                KFlatButton {
                    theme: group.theme
                    variant: "primary"
                    text: "删除"
                    focusPolicy: Qt.NoFocus
                    onClicked: {
                        if (group.pendingDelete && group.downloads)
                            group.downloads.removeCached(group.pendingDelete.file_path)
                        deleteDialog.close()
                    }
                }
            }
        }

        onClosed: group.pendingDelete = null
    }
}

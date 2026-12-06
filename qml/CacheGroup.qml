import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 本地缓存里的一个番剧分组：封面 + 番剧名 + 已缓存集数。
Rectangle {
    id: group

    property var item: null
    property var theme
    property var downloads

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

    function seedDiagnostics(item) {
        var parts = []
        if (item.listen_port > 0)
            parts.push("端口 " + item.listen_port)
        if (item.tracker_count > 0)
            parts.push(item.tracker_count + " 个 tracker")
        else
            parts.push("无 tracker")
        if (!item.dht_enabled)
            parts.push("DHT 关闭")
        else if (item.dht_nodes > 0)
            parts.push("DHT " + item.dht_nodes + " 节点")
        else
            parts.push("DHT 连接中")
        return parts.join(" · ")
    }

    width: parent ? parent.width : 0
    implicitHeight: content.implicitHeight + theme.gapMd * 2
    radius: theme.radiusSurface
    color: theme.surfaceRaised
    border.width: 1
    border.color: theme.hairline

    ColumnLayout {
        id: content
        anchors.fill: parent
        anchors.margins: group.theme.gapMd
        spacing: group.theme.gapSm

        RowLayout {
            Layout.fillWidth: true
            spacing: group.theme.gapSm

            RoundedImage {
                Layout.preferredWidth: 34
                Layout.preferredHeight: 44
                source: group.item ? group.item.cover : ""
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                radius: group.theme.radiusSmall
                backgroundColor: group.theme.surface
                borderColor: group.theme.hairline
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1

                Label {
                    Layout.fillWidth: true
                    text: group.item ? group.item.title : ""
                    color: group.theme.textPrimary
                    font.pixelSize: group.theme.fontBody
                    font.bold: true
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }

                Label {
                    Layout.fillWidth: true
                    text: group.item
                          ? group.item.items.length + " 集 · "
                            + group.formatBytes(group.item.total_bytes)
                          : ""
                    color: group.theme.textMuted
                    font.pixelSize: group.theme.fontMeta
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: group.theme.hairline
            visible: group.item && group.item.items.length > 0
        }

        Repeater {
            model: group.item ? group.item.items : []

            delegate: Rectangle {
                required property var modelData

                Layout.fillWidth: true
                implicitHeight: row.implicitHeight + group.theme.gapXs * 2
                radius: group.theme.radiusControl
                color: "transparent"

                RowLayout {
                    id: row
                    anchors.fill: parent
                    anchors.leftMargin: group.theme.gapXs
                    anchors.rightMargin: group.theme.gapXs
                    spacing: group.theme.gapSm

                    Label {
                        Layout.preferredWidth: 62
                        text: modelData.episode_label
                        color: group.theme.textSecondary
                        font.pixelSize: group.theme.fontMeta
                        elide: Text.ElideRight
                        maximumLineCount: 1
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 1

                        Label {
                            Layout.fillWidth: true
                            text: modelData.file_name
                            color: group.theme.textPrimary
                            font.pixelSize: group.theme.fontBody
                            elide: Text.ElideRight
                            maximumLineCount: 1
                        }

                        Label {
                            Layout.fillWidth: true
                            text: modelData.verifying
                                  ? "校验中 · 正在核对本地缓存…"
                                  : (modelData.seeding
                                  ? "做种中 · " + group.peerText(modelData.peers, modelData.leechers)
                                    + " · ↑ " + group.formatSpeed(modelData.upload_bytes_per_second)
                                    + " · 已上传 " + group.formatBytes(modelData.uploaded_bytes)
                                  : (modelData.paused
                                     ? "已暂停做种 · 可继续做种"
                                     : (modelData.complete
                                     ? "已完整缓存"
                                     : "部分缓存 " + Math.round(modelData.progress * 100) + "%")))
                            color: group.theme.textMuted
                            font.pixelSize: group.theme.fontCaption
                            elide: Text.ElideRight
                            wrapMode: modelData.seeding ? Text.Wrap : Text.NoWrap
                            maximumLineCount: modelData.seeding ? 2 : 1
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: modelData.seeding
                            text: group.seedDiagnostics(modelData)
                            color: group.theme.textMuted
                            font.pixelSize: group.theme.fontCaption
                            elide: Text.ElideRight
                            maximumLineCount: 1
                        }
                    }

                    Label {
                        text: group.formatBytes(modelData.complete
                                                ? modelData.total_bytes
                                                : modelData.bytes)
                        color: group.theme.textMuted
                        font.pixelSize: group.theme.fontMeta
                    }

                    KFlatButton {
                        Layout.preferredWidth: 54
                        theme: group.theme
                        text: "播放"
                        onClicked: group.playRequested(modelData.source,
                                                       modelData.episode,
                                                       modelData.title,
                                                       modelData.subject_id,
                                                       modelData.subject_title,
                                                       modelData.episode_label,
                                                       modelData.cover)
                    }

                    KFlatButton {
                        Layout.preferredWidth: 54
                        theme: group.theme
                        visible: !modelData.complete
                        text: "继续"
                        onClicked: group.downloadRequested(modelData.source,
                                                           modelData.episode,
                                                           modelData.title,
                                                           modelData.subject_id,
                                                           modelData.subject_title,
                                                           modelData.episode_label,
                                                           modelData.cover,
                                                           modelData.file_name)
                    }

                    KFlatButton {
                        Layout.preferredWidth: 72
                        theme: group.theme
                        visible: modelData.complete === true && !modelData.seeding
                                 && !modelData.verifying && modelData.source.length > 0
                        text: "继续做种"
                        onClicked: group.seedRequested(modelData.source,
                                                       modelData.episode,
                                                       modelData.title,
                                                       modelData.subject_id,
                                                       modelData.subject_title,
                                                       modelData.episode_label,
                                                       modelData.cover,
                                                       modelData.file_name)
                    }

                    KFlatButton {
                        Layout.preferredWidth: 72
                        theme: group.theme
                        visible: modelData.seeding === true || modelData.verifying === true
                        text: "停止做种"
                        onClicked: group.downloads.cancel(modelData.task_id)
                    }

                    KFlatButton {
                        Layout.preferredWidth: 54
                        theme: group.theme
                        text: "删除"
                        onClicked: group.downloads.removeCached(modelData.file_path)
                    }
                }
            }
        }
    }
}

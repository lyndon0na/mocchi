import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

Item {
    id: root

    property var source
    property var subscriptions: []
    property var theme
    property var subscriptionIds: []
    property var subscriptionDataById: ({})
    property var sourceIds: []
    property var sourceDataById: ({})

    readonly property int subscriptionCount: subscriptions
        ? subscriptions.length : 0
    readonly property int sourceCount: sourceIds ? sourceIds.length : 0
    readonly property bool busy: !!(root.source && root.source.subscriptionBusy)
    readonly property int gridGap: 12
    readonly property int gridColumns: {
        if (sourceCount <= 1)
            return 1
        var minimumCardWidth = 220
        var fit = Math.floor((Math.max(0, root.width) + gridGap)
                             / (minimumCardWidth + gridGap))
        return Math.max(1, Math.min(3, sourceCount, fit))
    }
    readonly property real cardWidth: {
        var count = Math.max(1, gridColumns)
        return Math.max(0, Math.floor(
            (root.width - (count - 1) * gridGap) / count))
    }

    implicitHeight: layout.implicitHeight

    function sameIds(left, right) {
        if (!left || !right || left.length !== right.length)
            return false
        for (var i = 0; i < left.length; ++i) {
            if (String(left[i]) !== String(right[i]))
                return false
        }
        return true
    }

    function syncSubscriptions() {
        var items = root.subscriptions || []
        var nextSubscriptionIds = []
        var nextSubscriptionData = {}
        var nextSourceIds = []
        var nextSourceData = {}
        for (var i = 0; i < items.length; ++i) {
            var item = items[i] || {}
            var subscriptionKey = String(item.id || item.url || "")
            if (subscriptionKey.length === 0)
                subscriptionKey = "index:" + String(i)
            nextSubscriptionIds.push(subscriptionKey)
            nextSubscriptionData[subscriptionKey] = item
            var sources = item.sources || []
            var subscriptionName = String(
                item.name || item.url || "Animeko 订阅")
            for (var j = 0; j < sources.length; ++j) {
                var sourceItem = sources[j] || {}
                var sourceKey = String(
                    sourceItem.source_ref || sourceItem.id || "")
                if (sourceKey.length === 0)
                    sourceKey = subscriptionKey + ":" + String(j)
                if (nextSourceData[sourceKey] !== undefined)
                    continue
                var merged = {}
                for (var key in sourceItem)
                    merged[key] = sourceItem[key]
                merged.subscriptionName = subscriptionName
                nextSourceIds.push(sourceKey)
                nextSourceData[sourceKey] = merged
            }
        }
        root.subscriptionDataById = nextSubscriptionData
        root.sourceDataById = nextSourceData
        if (!sameIds(root.subscriptionIds, nextSubscriptionIds))
            root.subscriptionIds = nextSubscriptionIds
        if (!sameIds(root.sourceIds, nextSourceIds))
            root.sourceIds = nextSourceIds
    }

    function subscriptionMeta(subscription) {
        var sources = subscription && subscription.sources
            ? subscription.sources : []
        var enabled = 0
        for (var i = 0; i < sources.length; ++i) {
            if (sources[i] && sources[i].enabled && sources[i].supported)
                ++enabled
        }
        return String(sources.length) + " 个源 · "
            + String(enabled) + " 启用"
    }

    function factoryLabel(factoryId) {
        var value = String(factoryId || "").trim()
        if (value === "web-selector")
            return "网页源"
        if (value === "json-api")
            return "JSON API"
        if (value === "rss")
            return "RSS"
        return value.length > 0 ? value : "Animeko"
    }

    function sourceIssue(sourceItem) {
        if (!sourceItem)
            return ""
        if (!sourceItem.supported)
            return "不可用：" + String(sourceItem.reason || "未知原因")
        return ""
    }

    function addSubscription() {
        if (!root.source || root.busy)
            return
        var url = subscriptionUrl.text.trim()
        if (url.length === 0)
            return
        root.source.addSubscription(url)
        subscriptionUrl.text = ""
    }

    function refreshSubscription(id) {
        if (root.source)
            root.source.refreshSubscription(String(id || ""))
    }

    function removeSubscription(id) {
        if (root.source)
            root.source.removeSubscription(String(id || ""))
    }

    function setSourceEnabled(sourceRef, enabled) {
        if (root.source)
            root.source.setSubscriptionSourceEnabled(
                String(sourceRef || ""), enabled)
    }

    onSubscriptionsChanged: syncSubscriptions()
    Component.onCompleted: syncSubscriptions()

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            KTextField {
                id: subscriptionUrl
                Layout.fillWidth: true
                theme: root.theme
                placeholderText: "输入 Animeko 订阅 JSON 地址（https://…）"
                onAccepted: root.addSubscription()
            }

            KFlatButton {
                text: root.busy ? "获取中…" : "添加"
                variant: "primary"
                theme: root.theme
                enabled: !!root.source && !root.busy
                    && subscriptionUrl.text.trim().length > 0
                onClicked: root.addSubscription()
            }

            KFlatButton {
                text: "刷新全部"
                variant: "outline"
                theme: root.theme
                enabled: !!root.source && !root.busy
                    && root.subscriptionCount > 0
                onClicked: root.source.refreshAllSubscriptions()
            }
        }

        Label {
            Layout.fillWidth: true
            text: "兼容 Animeko schemaVersion 1–2 订阅：RSS、JSON API 与 Web Selector 源会作为额外的搜源与流媒体播放线路加入；不支持的工厂会标为不可用。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }

        Label {
            Layout.fillWidth: true
            visible: !!root.source
                && String(root.source.subscriptionError || "").length > 0
            text: root.source ? String(root.source.subscriptionError || "") : ""
            color: root.theme ? root.theme.danger : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: root.subscriptionCount === 0 && !root.busy
            text: "还没有订阅。添加后会保存在本机，重启后仍可使用已缓存的源列表。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: root.subscriptionCount > 0
            text: "订阅"
            color: root.theme ? root.theme.textPrimary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontBody : 13
            font.bold: true
        }

        ColumnLayout {
            visible: root.subscriptionCount > 0
            Layout.fillWidth: true
            spacing: 8

            Repeater {
                model: root.subscriptionIds

                delegate: Rectangle {
                    id: subscriptionCard

                    required property var modelData
                    readonly property var subscriptionData:
                        root.subscriptionDataById[String(modelData || "")] || ({})

                    Layout.fillWidth: true
                    implicitHeight: subscriptionContent.implicitHeight + 16
                    radius: root.theme ? root.theme.radiusButton : 8
                    color: root.theme ? root.theme.chipSurface : palette.base
                    border.width: 1
                    border.color: root.theme
                        ? root.theme.hairline : palette.mid

                    ColumnLayout {
                        id: subscriptionContent
                        x: 10
                        y: 8
                        width: parent.width - 20
                        spacing: 4

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Rectangle {
                                Layout.alignment: Qt.AlignVCenter
                                implicitWidth: subscriptionBadge.implicitWidth + 10
                                implicitHeight: 18
                                radius: 4
                                color: root.theme
                                    ? root.theme.selected : palette.highlight

                                Label {
                                    id: subscriptionBadge
                                    anchors.centerIn: parent
                                    text: "订阅"
                                    color: root.theme
                                        ? root.theme.accentText
                                        : palette.highlightedText
                                    font.pixelSize: root.theme
                                        ? root.theme.fontCaption : 11
                                    font.bold: true
                                }
                            }

                            Label {
                                id: subscriptionUrlLabel
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: String(
                                    subscriptionCard.subscriptionData.name
                                    || subscriptionCard.subscriptionData.url
                                    || "Animeko 订阅")
                                color: root.theme
                                    ? root.theme.textPrimary : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontBody : 13
                                font.bold: true
                                elide: Text.ElideRight
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: root.subscriptionMeta(
                                subscriptionCard.subscriptionData)
                            color: root.theme
                                ? root.theme.textSecondary : palette.windowText
                            font.pixelSize: root.theme
                                ? root.theme.fontCaption : 11
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: String(
                                subscriptionCard.subscriptionData.description
                                || "").length > 0
                            text: String(
                                subscriptionCard.subscriptionData.description
                                || "")
                            color: root.theme
                                ? root.theme.textSecondary : palette.windowText
                            font.pixelSize: root.theme
                                ? root.theme.fontCaption : 11
                            wrapMode: Text.Wrap
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 4

                            Label {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: String(
                                    subscriptionCard.subscriptionData.url || "")
                                color: root.theme
                                    ? root.theme.textMuted : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                elide: Text.ElideMiddle

                                HoverHandler {
                                    id: subscriptionUrlHover
                                }

                                ToolTip.visible: subscriptionUrlHover.hovered
                                    && subscriptionUrlLabel.text.length > 0
                                ToolTip.text: subscriptionUrlLabel.text
                            }

                            KFlatButton {
                                compact: true
                                text: "刷新"
                                theme: root.theme
                                font.pixelSize: root.theme
                                    ? root.theme.fontMeta : 12
                                enabled: !!root.source && !root.busy
                                onClicked: root.refreshSubscription(
                                    subscriptionCard.subscriptionData.id)
                            }

                            KFlatButton {
                                compact: true
                                text: "删除"
                                theme: root.theme
                                font.pixelSize: root.theme
                                    ? root.theme.fontMeta : 12
                                enabled: !!root.source && !root.busy
                                onClicked: root.removeSubscription(
                                    subscriptionCard.subscriptionData.id)
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: String(
                                subscriptionCard.subscriptionData.error || "")
                                .length > 0
                            text: String(
                                subscriptionCard.subscriptionData.error || "")
                            color: root.theme
                                ? root.theme.danger : palette.windowText
                            font.pixelSize: root.theme
                                ? root.theme.fontCaption : 11
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            visible: root.sourceCount > 0
            text: "数据源"
            color: root.theme ? root.theme.textPrimary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontBody : 13
            font.bold: true
        }

        Item {
            Layout.fillWidth: true
            visible: root.sourceCount > 0
            implicitHeight: sourceGrid.childrenRect.height

            Grid {
                id: sourceGrid
                width: parent.width
                columns: root.gridColumns
                spacing: root.gridGap

                Repeater {
                    model: root.sourceIds

                    delegate: Rectangle {
                        id: sourceCard

                        required property var modelData
                        readonly property var sourceData:
                            root.sourceDataById[String(modelData || "")] || ({})
                        readonly property string descriptionText:
                            String(sourceData.description || "").trim()
                        readonly property string issueText:
                            root.sourceIssue(sourceData)

                        width: root.cardWidth
                        implicitHeight: sourceContent.implicitHeight + 16
                        radius: root.theme ? root.theme.radiusButton : 8
                        color: root.theme ? root.theme.chipSurface : palette.base
                        border.width: 1
                        border.color: root.theme
                            ? root.theme.hairline : palette.mid

                        ColumnLayout {
                            id: sourceContent
                            x: 10
                            y: 8
                            width: parent.width - 20
                            spacing: 4

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 6

                                Rectangle {
                                    Layout.alignment: Qt.AlignVCenter
                                    implicitWidth: factoryBadge.implicitWidth + 10
                                    implicitHeight: 18
                                    radius: 4
                                    color: root.theme
                                        ? root.theme.selected : palette.highlight

                                    Label {
                                        id: factoryBadge
                                        anchors.centerIn: parent
                                        text: root.factoryLabel(
                                            sourceCard.sourceData.factory_id)
                                        color: root.theme
                                            ? root.theme.accentText
                                            : palette.highlightedText
                                        font.pixelSize: root.theme
                                            ? root.theme.fontCaption : 11
                                        font.bold: true
                                    }
                                }

                                Label {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    text: String(
                                        sourceCard.sourceData.name
                                        || sourceCard.sourceData.id
                                        || "未命名源")
                                    color: root.theme
                                        ? root.theme.textPrimary
                                        : palette.windowText
                                    font.pixelSize: root.theme
                                        ? root.theme.fontBody : 13
                                    font.bold: true
                                    elide: Text.ElideRight
                                }

                                KSwitch {
                                    id: sourceSwitch

                                    Layout.preferredWidth: 40
                                    Layout.preferredHeight: 22
                                    Layout.alignment: Qt.AlignVCenter
                                    theme: root.theme
                                    text: ""
                                    enabled: !!sourceCard.sourceData.supported
                                        && !!root.source && !root.busy
                                    Accessible.name: "启用 "
                                        + String(sourceCard.sourceData.name
                                                 || "订阅源")
                                    onToggled: root.setSourceEnabled(
                                        sourceCard.sourceData.source_ref,
                                        checked)
                                }
                            }

                            Binding {
                                target: sourceSwitch
                                property: "checked"
                                value: !!sourceCard.sourceData.enabled
                                restoreMode: Binding.RestoreNone
                            }

                            Label {
                                Layout.fillWidth: true
                                text: String(sourceCard.sourceData.factory_id
                                             || "Animeko")
                                    + " · v" + String(
                                        sourceCard.sourceData.version || 0)
                                    + " · " + String(
                                        sourceCard.sourceData.subscriptionName
                                        || "订阅")
                                color: root.theme
                                    ? root.theme.textSecondary
                                    : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                elide: Text.ElideRight
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: sourceCard.descriptionText.length > 0
                                text: sourceCard.descriptionText
                                color: root.theme
                                    ? root.theme.textSecondary
                                    : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                wrapMode: Text.Wrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                                lineHeight: 1.15
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: sourceCard.issueText.length > 0
                                text: sourceCard.issueText
                                color: root.theme
                                    ? root.theme.danger : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            visible: root.busy
            text: "正在获取订阅…"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
        }
    }
}

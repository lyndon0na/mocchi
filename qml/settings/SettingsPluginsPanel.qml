import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

Item {
    id: root

    property var plugins: []
    property var subscriptions: []
    property var pluginIds: []
    property var pluginDataById: ({})
    property var subscriptionIds: []
    property var subscriptionDataById: ({})
    property var theme
    property bool busy: false
    property string errorText: ""

    readonly property int pluginCount: plugins ? plugins.length : 0
    readonly property int subscriptionCount: subscriptions
        ? subscriptions.length : 0
    readonly property int gridGap: 12
    readonly property int gridColumns: {
        if (pluginCount <= 1)
            return 1
        var minimumCardWidth = 220
        var fit = Math.floor((Math.max(0, root.width) + gridGap)
                             / (minimumCardWidth + gridGap))
        return Math.max(1, Math.min(3, pluginCount, fit))
    }
    readonly property real cardWidth: {
        var count = Math.max(1, gridColumns)
        return Math.max(0, Math.floor(
            (root.width - (count - 1) * gridGap) / count))
    }
    readonly property int refreshableCount: {
        var count = subscriptionCount
        for (var i = 0; i < pluginCount; ++i) {
            if (root.plugins[i]
                    && String(root.plugins[i].subscriptionId || "").length === 0
                    && String(root.plugins[i].sourceUrl || "").length > 0)
                ++count
        }
        return count
    }

    signal addRequested(string input)
    signal refreshAllRequested()
    signal pluginToggleRequested(var plugin, bool enabled)
    signal pluginRefreshRequested(var plugin)
    signal pluginRemoveRequested(var plugin)
    signal subscriptionToggleRequested(var subscription, bool enabled)
    signal subscriptionRefreshRequested(var subscription)
    signal subscriptionRemoveRequested(var subscription)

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

    function syncPlugins() {
        var items = root.plugins || []
        var nextIds = []
        var nextData = {}
        for (var i = 0; i < items.length; ++i) {
            var item = items[i] || {}
            var id = String(item.id || "")
            var key = id.length > 0 ? id : "index:" + String(i)
            nextIds.push(key)
            nextData[key] = item
        }
        root.pluginDataById = nextData
        if (!sameIds(root.pluginIds, nextIds))
            root.pluginIds = nextIds
    }

    function syncSubscriptions() {
        var items = root.subscriptions || []
        var nextIds = []
        var nextData = {}
        for (var i = 0; i < items.length; ++i) {
            var item = items[i] || {}
            var id = String(item.id || item.url || "")
            var key = id.length > 0 ? id : "index:" + String(i)
            nextIds.push(key)
            nextData[key] = item
        }
        root.subscriptionDataById = nextData
        if (!sameIds(root.subscriptionIds, nextIds))
            root.subscriptionIds = nextIds
    }

    onPluginsChanged: syncPlugins()
    onSubscriptionsChanged: syncSubscriptions()

    Component.onCompleted: {
        syncPlugins()
        syncSubscriptions()
    }

    function addPlugin() {
        var text = pluginInput.text.trim()
        if (text.length === 0 || root.busy)
            return
        root.addRequested(text)
        pluginInput.text = ""
    }

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            KTextField {
                id: pluginInput
                Layout.fillWidth: true
                theme: root.theme
                placeholderText: "输入 Kazumi 规则、kazumi:// 链接、规则地址或仓库地址"
                onAccepted: root.addPlugin()
            }

            KFlatButton {
                text: root.busy ? "处理中…" : "添加"
                variant: "primary"
                theme: root.theme
                enabled: !root.busy && pluginInput.text.trim().length > 0
                onClicked: root.addPlugin()
            }

            KFlatButton {
                text: "刷新全部"
                variant: "outline"
                theme: root.theme
                enabled: !root.busy && root.refreshableCount > 0
                onClicked: root.refreshAllRequested()
            }
        }

        Label {
            Layout.fillWidth: true
            text: "支持 Kazumi 规则 JSON（API ≤ 10）、kazumi:// 链接、单条规则地址和规则仓库地址。仓库会保存为订阅，可整体开关、刷新或删除。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }

        Label {
            Layout.fillWidth: true
            visible: root.errorText.length > 0
            text: root.errorText
            color: root.theme ? root.theme.danger : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: root.subscriptionCount === 0
                && root.pluginCount === 0 && !root.busy
            text: "还没有订阅或规则。导入后会保存在本机，可在这里启用、刷新或删除。"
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
                    readonly property string urlText: String(
                        subscriptionData.url || "")
                    readonly property string metaText: String(
                        Number(subscriptionData.ruleCount || 0))
                        + " 条规则 · "
                        + String(Number(subscriptionData.enabledRuleCount || 0))
                        + " 启用"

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
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: String(subscriptionData.name || "Kazumi 订阅")
                                color: root.theme
                                    ? root.theme.textPrimary : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontBody : 13
                                font.bold: true
                                elide: Text.ElideRight
                            }

                            KSwitch {
                                id: subscriptionSwitch

                                Layout.preferredWidth: 40
                                Layout.preferredHeight: 22
                                Layout.alignment: Qt.AlignVCenter
                                theme: root.theme
                                text: ""
                                enabled: !root.busy
                                Accessible.name: "启用订阅 "
                                    + String(subscriptionData.name || "")
                                onToggled: root.subscriptionToggleRequested(
                                    subscriptionCard.subscriptionData, checked)
                            }
                        }

                        Binding {
                            target: subscriptionSwitch
                            property: "checked"
                            value: !!subscriptionCard.subscriptionData.enabled
                            restoreMode: Binding.RestoreNone
                        }

                        Label {
                            Layout.fillWidth: true
                            text: subscriptionCard.metaText
                            color: root.theme
                                ? root.theme.textSecondary : palette.windowText
                            font.pixelSize: root.theme
                                ? root.theme.fontCaption : 11
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 4

                            Label {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: subscriptionCard.urlText
                                color: root.theme
                                    ? root.theme.textMuted : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                elide: Text.ElideMiddle

                                HoverHandler {
                                    id: subscriptionUrlHover
                                }

                                ToolTip.visible: subscriptionUrlHover.hovered
                                    && subscriptionCard.urlText.length > 0
                                ToolTip.text: subscriptionCard.urlText
                            }

                            KFlatButton {
                                compact: true
                                text: "刷新"
                                theme: root.theme
                                font.pixelSize: root.theme
                                    ? root.theme.fontMeta : 12
                                enabled: !root.busy
                                onClicked: root.subscriptionRefreshRequested(
                                    subscriptionCard.subscriptionData)
                            }

                            KFlatButton {
                                compact: true
                                text: "删除"
                                theme: root.theme
                                font.pixelSize: root.theme
                                    ? root.theme.fontMeta : 12
                                enabled: !root.busy
                                onClicked: root.subscriptionRemoveRequested(
                                    subscriptionCard.subscriptionData)
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: String(
                                subscriptionCard.subscriptionData.error || "").length > 0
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
            visible: root.pluginCount > 0
            text: "规则"
            color: root.theme ? root.theme.textPrimary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontBody : 13
            font.bold: true
        }

        Item {
            Layout.fillWidth: true
            visible: root.pluginCount > 0
            implicitHeight: pluginGrid.childrenRect.height

            Grid {
                id: pluginGrid
                width: parent.width
                columns: root.gridColumns
                spacing: root.gridGap

                Repeater {
                    model: root.pluginIds

                    delegate: Rectangle {
                        id: pluginCard

                        required property var modelData
                        readonly property var pluginData:
                            root.pluginDataById[String(modelData || "")] || ({})
                        readonly property string urlText: String(
                            pluginData.sourceUrl || "")
                        readonly property string metaText: String(
                            pluginData.meta || "")
                        readonly property bool managed: String(
                            pluginData.subscriptionId || "").length > 0
                        readonly property bool subscriptionEnabled:
                            pluginData.subscriptionEnabled !== false
                        readonly property string originText: managed
                            ? "订阅 · " + String(
                                pluginData.subscriptionName || "Kazumi")
                            : (urlText.length > 0 ? urlText : "本地导入")
                        readonly property string issueText: !pluginData.supported
                            ? "不可用：" + String(pluginData.reason || "未知原因")
                            : String(pluginData.error || "")

                        width: root.cardWidth
                        implicitHeight: content.implicitHeight + 16
                        radius: root.theme ? root.theme.radiusButton : 8
                        color: root.theme ? root.theme.chipSurface : palette.base
                        border.width: 1
                        border.color: root.theme ? root.theme.hairline : palette.mid
                        opacity: subscriptionEnabled ? 1 : 0.62

                        ColumnLayout {
                            id: content
                            x: 10
                            y: 8
                            width: parent.width - 20
                            spacing: 4

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 6

                                Rectangle {
                                    Layout.alignment: Qt.AlignVCenter
                                    implicitWidth: kindLabel.implicitWidth + 10
                                    implicitHeight: 18
                                    radius: 4
                                    color: root.theme
                                        ? root.theme.selected : palette.highlight

                                    Label {
                                        id: kindLabel
                                        anchors.centerIn: parent
                                        text: String(pluginCard.pluginData.kindLabel || "")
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
                                    text: String(pluginCard.pluginData.name || "未命名规则")
                                    color: root.theme
                                        ? root.theme.textPrimary : palette.windowText
                                    font.pixelSize: root.theme
                                        ? root.theme.fontBody : 13
                                    font.bold: true
                                    elide: Text.ElideRight
                                }

                                KSwitch {
                                    id: pluginSwitch

                                    Layout.preferredWidth: 40
                                    Layout.preferredHeight: 22
                                    Layout.alignment: Qt.AlignVCenter
                                    theme: root.theme
                                    text: ""
                                    enabled: !!pluginCard.pluginData.supported
                                        && pluginCard.subscriptionEnabled
                                        && !root.busy
                                    Accessible.name: "启用 "
                                        + String(pluginCard.pluginData.name || "插件")
                                    onToggled: root.pluginToggleRequested(
                                        pluginCard.pluginData, checked)
                                }
                            }

                            Binding {
                                target: pluginSwitch
                                property: "checked"
                                value: !!pluginCard.pluginData.ownEnabled
                                restoreMode: Binding.RestoreNone
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: metaText.length > 0
                                text: metaText
                                color: root.theme
                                    ? root.theme.textSecondary : palette.windowText
                                font.pixelSize: root.theme
                                    ? root.theme.fontCaption : 11
                                elide: Text.ElideRight
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 4

                                Label {
                                    id: urlLabel
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    text: pluginCard.originText
                                    color: root.theme
                                        ? root.theme.textMuted : palette.windowText
                                    font.pixelSize: root.theme
                                        ? root.theme.fontCaption : 11
                                    elide: Text.ElideMiddle

                                    HoverHandler {
                                        id: urlHover
                                    }

                                    ToolTip.visible: urlHover.hovered
                                        && urlText.length > 0
                                    ToolTip.text: urlText
                                }

                                KFlatButton {
                                    visible: urlText.length > 0
                                        && !pluginCard.managed
                                    compact: true
                                    text: "刷新"
                                    theme: root.theme
                                    font.pixelSize: root.theme
                                        ? root.theme.fontMeta : 12
                                    enabled: !root.busy
                                    onClicked: root.pluginRefreshRequested(
                                        pluginCard.pluginData)
                                }

                                KFlatButton {
                                    visible: !pluginCard.managed
                                    compact: true
                                    text: "删除"
                                    theme: root.theme
                                    font.pixelSize: root.theme
                                        ? root.theme.fontMeta : 12
                                    enabled: !root.busy
                                    onClicked: root.pluginRemoveRequested(
                                        pluginCard.pluginData)
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: issueText.length > 0
                                text: issueText
                                color: root.theme ? root.theme.danger : palette.windowText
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
            text: "正在获取订阅与规则…"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
        }
    }
}

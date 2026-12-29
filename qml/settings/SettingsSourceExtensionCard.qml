import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

Rectangle {
    id: root

    property var catalog
    property var theme
    property string extensionId: ""

    readonly property bool kazumi: root.extensionId === "kazumi"
    readonly property var kazumiPlugins: root.catalog
        ? root.catalog.sourcePlugins : []
    readonly property var kazumiSubscriptions: root.catalog
        ? root.catalog.sourceSubscriptions : []
    readonly property var animekoSubscriptions: root.catalog
        ? root.catalog.animekoSubscriptions : []
    readonly property int kazumiRuleCount: {
        var items = root.kazumiPlugins || []
        return items.length
    }
    readonly property int kazumiSubCount: {
        var items = root.kazumiSubscriptions || []
        return items.length
    }
    readonly property int kazumiEnabledRuleCount: {
        var items = root.kazumiPlugins || []
        var count = 0
        for (var i = 0; i < items.length; ++i) {
            var item = items[i] || {}
            if (item.enabled && item.supported)
                ++count
        }
        return count
    }
    readonly property int animekoSubCount: {
        var items = root.animekoSubscriptions || []
        return items.length
    }
    readonly property int animekoSourceCount: {
        var items = root.animekoSubscriptions || []
        var count = 0
        for (var i = 0; i < items.length; ++i) {
            var sources = (items[i] || {}).sources || []
            count += sources.length
        }
        return count
    }
    readonly property int animekoEnabledSourceCount: {
        var items = root.animekoSubscriptions || []
        var count = 0
        for (var i = 0; i < items.length; ++i) {
            var sources = (items[i] || {}).sources || []
            for (var j = 0; j < sources.length; ++j) {
                var source = sources[j] || {}
                if (source.enabled && source.supported)
                    ++count
            }
        }
        return count
    }
    readonly property bool configured: root.kazumi
        ? (root.kazumiSubCount + root.kazumiRuleCount > 0)
        : root.animekoSubCount > 0
    readonly property bool extensionEnabled: {
        if (!root.catalog || !root.catalog.source)
            return true
        return root.kazumi
            ? !!root.catalog.source.kazumiEnabled
            : !!root.catalog.source.animekoEnabled
    }
    readonly property bool switchEnabled: root.configured
        && !!root.catalog && !!root.catalog.source
    readonly property bool dimmed: root.configured && !root.extensionEnabled
    readonly property string titleText: root.kazumi
        ? "Kazumi 规则" : "Animeko 订阅"
    readonly property string badgeText: root.kazumi ? "规则" : "订阅"
    readonly property string summaryText: {
        if (!root.configured) {
            return root.kazumi
                ? "未配置 · 点击添加订阅与规则"
                : "未配置 · 点击添加订阅"
        }
        if (!root.extensionEnabled) {
            return root.kazumi
                ? "已停用 · " + root.kazumiSubCount + " 个订阅 · "
                    + root.kazumiRuleCount + " 条规则"
                : "已停用 · " + root.animekoSubCount + " 个订阅 · "
                    + root.animekoSourceCount + " 个源"
        }
        if (root.kazumi) {
            return root.kazumiSubCount + " 个订阅 · "
                + root.kazumiRuleCount + " 条规则 · "
                + root.kazumiEnabledRuleCount + " 启用"
        }
        return root.animekoSubCount + " 个订阅 · "
            + root.animekoSourceCount + " 个源 · "
            + root.animekoEnabledSourceCount + " 启用"
    }
    readonly property string errorSummary: {
        if (!root.catalog || !root.catalog.source)
            return ""
        if (root.kazumi) {
            var actionError = String(
                root.catalog.source.kazumiPluginError || "").trim()
            if (actionError.length > 0)
                return actionError
            var subscriptions = root.kazumiSubscriptions || []
            var subscriptionErrors = 0
            for (var i = 0; i < subscriptions.length; ++i) {
                if (String((subscriptions[i] || {}).error || "").trim().length > 0)
                    ++subscriptionErrors
            }
            if (subscriptionErrors > 0)
                return subscriptionErrors + " 个订阅刷新失败，点击查看"
            var plugins = root.kazumiPlugins || []
            var pluginErrors = 0
            for (var j = 0; j < plugins.length; ++j) {
                if (String((plugins[j] || {}).error || "").trim().length > 0)
                    ++pluginErrors
            }
            if (pluginErrors > 0)
                return pluginErrors + " 条规则刷新失败，点击查看"
            return ""
        }
        var subscriptionActionError = String(
            root.catalog.source.subscriptionError || "").trim()
        if (subscriptionActionError.length > 0)
            return subscriptionActionError
        var animekoItems = root.animekoSubscriptions || []
        var animekoErrors = 0
        for (var k = 0; k < animekoItems.length; ++k) {
            if (String((animekoItems[k] || {}).error || "").trim().length > 0)
                ++animekoErrors
        }
        if (animekoErrors > 0)
            return animekoErrors + " 个订阅刷新失败，点击查看"
        return ""
    }

    implicitHeight: content.implicitHeight + 20
    radius: root.theme ? root.theme.radiusButton : 8
    color: root.theme ? root.theme.chipSurface : palette.base
    border.width: 1
    border.color: cardHover.hovered && root.theme
        ? Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                  root.theme.accent.b, 0.55)
        : (root.theme ? root.theme.hairline : palette.mid)

    Accessible.role: Accessible.Button
    Accessible.name: root.titleText + " " + root.summaryText
    Accessible.onPressAction: {
        if (root.catalog)
            root.catalog.openSourceDetail(root.extensionId)
    }

    HoverHandler {
        id: cardHover
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            if (root.catalog)
                root.catalog.openSourceDetail(root.extensionId)
        }
    }

    RowLayout {
        id: content
        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 10
        anchors.topMargin: 10
        anchors.bottomMargin: 10
        spacing: 8

        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            spacing: 4

            RowLayout {
                Layout.fillWidth: true
                spacing: 6
                opacity: root.dimmed ? 0.62 : 1.0

                Rectangle {
                    Layout.alignment: Qt.AlignVCenter
                    implicitWidth: badgeLabel.implicitWidth + 10
                    implicitHeight: 18
                    radius: 4
                    color: root.theme ? root.theme.selected : palette.highlight

                    Label {
                        id: badgeLabel
                        anchors.centerIn: parent
                        text: root.badgeText
                        color: root.theme
                            ? root.theme.accentText : palette.highlightedText
                        font.pixelSize: root.theme ? root.theme.fontCaption : 11
                        font.bold: true
                    }
                }

                Label {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    text: root.titleText
                    color: root.theme ? root.theme.textPrimary : palette.windowText
                    font.pixelSize: root.theme ? root.theme.fontBody : 13
                    font.bold: true
                    elide: Text.ElideRight
                }
            }

            Label {
                Layout.fillWidth: true
                text: root.summaryText
                color: root.configured
                    ? (root.theme ? root.theme.textSecondary : palette.windowText)
                    : (root.theme ? root.theme.textMuted : palette.windowText)
                font.pixelSize: root.theme ? root.theme.fontCaption : 11
                elide: Text.ElideRight
                opacity: root.dimmed ? 0.62 : 1.0
            }

            Label {
                Layout.fillWidth: true
                visible: root.errorSummary.length > 0
                text: root.errorSummary
                color: root.theme ? root.theme.danger : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontCaption : 11
                elide: Text.ElideRight
            }
        }

        KSwitch {
            id: extensionSwitch
            Layout.preferredWidth: 40
            Layout.preferredHeight: 22
            Layout.alignment: Qt.AlignVCenter
            theme: root.theme
            text: ""
            enabled: root.switchEnabled
            opacity: root.switchEnabled ? 1.0 : 0.55
            Accessible.name: "启用 " + root.titleText
            onToggled: {
                if (root.switchEnabled && root.catalog)
                    root.catalog.setSourceExtensionEnabled(
                        root.extensionId, extensionSwitch.checked)
            }
        }

        Binding {
            target: extensionSwitch
            property: "checked"
            value: root.configured && root.extensionEnabled
            restoreMode: Binding.RestoreNone
        }

        NavIcon {
            Layout.preferredWidth: 16
            Layout.preferredHeight: 16
            Layout.alignment: Qt.AlignVCenter
            name: "chevron-right"
            color: root.theme ? root.theme.textMuted : palette.windowText
        }
    }
}

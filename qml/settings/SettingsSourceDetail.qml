import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

ColumnLayout {
    id: detailRoot

    property var catalog
    property var theme
    property string extensionId: ""

    readonly property bool kazumi: detailRoot.extensionId === "kazumi"

    spacing: 0

    Item {
        Layout.preferredWidth: backRow.implicitWidth + 10
        Layout.preferredHeight: 28
        Layout.alignment: Qt.AlignLeft

        Rectangle {
            anchors.fill: parent
            radius: detailRoot.theme ? detailRoot.theme.radiusButton : 8
            color: backMouse.containsMouse && detailRoot.theme
                ? detailRoot.theme.hover : "transparent"
        }

        RowLayout {
            id: backRow
            anchors.fill: parent
            anchors.leftMargin: 2
            anchors.rightMargin: 6
            spacing: 4

            NavIcon {
                Layout.preferredWidth: 18
                Layout.preferredHeight: 18
                Layout.alignment: Qt.AlignVCenter
                name: "chevron-left"
                color: detailRoot.theme
                    ? detailRoot.theme.textSecondary : palette.windowText
            }

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "返回搜源"
                color: detailRoot.theme
                    ? detailRoot.theme.textSecondary : palette.windowText
                font.pixelSize: detailRoot.theme
                    ? detailRoot.theme.fontBody : 13
            }
        }

        MouseArea {
            id: backMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                if (detailRoot.catalog)
                    detailRoot.catalog.closeSourceDetail()
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 8
        Layout.bottomMargin: 12
        spacing: 8

        Rectangle {
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: 3
            Layout.preferredHeight: 16
            radius: 1.5
            color: detailRoot.theme ? detailRoot.theme.accent : "transparent"
        }

        Label {
            Layout.alignment: Qt.AlignVCenter
            text: detailRoot.kazumi ? "Kazumi 规则" : "Animeko 订阅"
            color: detailRoot.theme
                ? detailRoot.theme.textPrimary : palette.windowText
            font.pixelSize: detailRoot.theme
                ? detailRoot.theme.fontSectionLarge : 16
            font.bold: true
        }

        Label {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            text: detailRoot.kazumi
                ? "规则 JSON · XPath / API"
                : "订阅 JSON · schemaVersion ≤ 2"
            color: detailRoot.theme
                ? detailRoot.theme.textMuted : palette.windowText
            font.pixelSize: detailRoot.theme ? detailRoot.theme.fontMeta : 12
            horizontalAlignment: Text.AlignRight
            elide: Text.ElideRight
        }
    }

    Loader {
        id: panelLoader

        Layout.fillWidth: true
        sourceComponent: detailRoot.kazumi
            ? kazumiPanelComponent : animekoPanelComponent

        onItemChanged: {
            if (item) {
                item.width = Qt.binding(function () {
                    return panelLoader.width
                })
            }
        }
    }

    Component {
        id: kazumiPanelComponent

        SettingsPluginsPanel {
            theme: detailRoot.theme
            plugins: detailRoot.catalog
                ? detailRoot.catalog.sourcePlugins : []
            subscriptions: detailRoot.catalog
                ? detailRoot.catalog.sourceSubscriptions : []
            busy: !!(detailRoot.catalog
                && detailRoot.catalog.sourcePluginBusy)
            errorText: detailRoot.catalog
                ? detailRoot.catalog.sourcePluginError : ""
            onAddRequested: function (input) {
                if (detailRoot.catalog)
                    detailRoot.catalog.addSourcePlugin(input)
            }
            onRefreshAllRequested: function () {
                if (detailRoot.catalog)
                    detailRoot.catalog.refreshAllSourcePlugins()
            }
            onPluginToggleRequested: function (plugin, enabled) {
                if (detailRoot.catalog)
                    detailRoot.catalog.setSourcePluginEnabled(plugin, enabled)
            }
            onPluginRefreshRequested: function (plugin) {
                if (detailRoot.catalog)
                    detailRoot.catalog.refreshSourcePlugin(plugin)
            }
            onPluginRemoveRequested: function (plugin) {
                if (detailRoot.catalog)
                    detailRoot.catalog.removeSourcePlugin(plugin)
            }
            onSubscriptionToggleRequested: function (subscription, enabled) {
                if (detailRoot.catalog)
                    detailRoot.catalog.setSourceSubscriptionEnabled(
                        subscription, enabled)
            }
            onSubscriptionRefreshRequested: function (subscription) {
                if (detailRoot.catalog)
                    detailRoot.catalog.refreshSourceSubscription(subscription)
            }
            onSubscriptionRemoveRequested: function (subscription) {
                if (detailRoot.catalog)
                    detailRoot.catalog.removeSourceSubscription(subscription)
            }
        }
    }

    Component {
        id: animekoPanelComponent

        SettingsSubscriptionPanel {
            theme: detailRoot.theme
            source: detailRoot.catalog ? detailRoot.catalog.source : null
            subscriptions: detailRoot.catalog
                ? detailRoot.catalog.animekoSubscriptions : []
        }
    }
}

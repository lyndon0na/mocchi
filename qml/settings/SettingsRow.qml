import QtQuick
import io.ani 1.0
import QtQuick.Layouts

Loader {
    id: root

    property var rowData
    property var catalog
    property var theme

    readonly property string kind: rowData ? String(rowData.kind || "") : ""

    sourceComponent: {
        switch (kind) {
        case "switch": return rowData && rowData.card
            ? sourceCardComponent : switchComponent
        case "select": return selectComponent
        case "segmented": return segmentedComponent
        case "note": return noteComponent
        case "bangumi": return bangumiComponent
        case "pikpak": return pikpakComponent
        case "blacklist": return blacklistComponent
        case "plugins": return pluginsComponent
        case "subscriptions": return subscriptionsComponent
        default: return null
        }
    }

    onItemChanged: {
        if (!item)
            return
        item.rowData = Qt.binding(function () { return root.rowData })
        item.catalog = Qt.binding(function () { return root.catalog })
        item.theme = Qt.binding(function () { return root.theme })
    }

    Component {
        id: switchComponent

        Item {
            id: wrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsSwitch {
                id: control
                width: parent.width
                theme: wrapper.theme
                title: wrapper.rowData && wrapper.rowData.title
                    ? String(wrapper.rowData.title) : ""
                description: wrapper.rowData && wrapper.rowData.description
                    ? String(wrapper.rowData.description) : ""
                switchEnabled: wrapper.rowData && wrapper.rowData.enabled
                    ? wrapper.rowData.enabled() : true
                checked: wrapper.rowData && wrapper.rowData.checked
                    ? wrapper.rowData.checked() : false
                onToggled: function (value) {
                    if (wrapper.rowData && wrapper.rowData.set)
                        wrapper.rowData.set(value)
                }
            }
        }
    }

    Component {
        id: sourceCardComponent

        Item {
            id: sourceCardWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsSourceCard {
                id: control
                width: parent.width
                theme: sourceCardWrapper.theme
                title: sourceCardWrapper.rowData && sourceCardWrapper.rowData.title
                    ? String(sourceCardWrapper.rowData.title) : ""
                tag: sourceCardWrapper.rowData && sourceCardWrapper.rowData.tag
                    ? String(sourceCardWrapper.rowData.tag) : ""
                meta: sourceCardWrapper.rowData && sourceCardWrapper.rowData.meta
                    ? String(sourceCardWrapper.rowData.meta) : ""
                link: sourceCardWrapper.rowData && sourceCardWrapper.rowData.link
                    ? String(sourceCardWrapper.rowData.link) : ""
                switchEnabled: sourceCardWrapper.rowData
                    && sourceCardWrapper.rowData.enabled
                    ? sourceCardWrapper.rowData.enabled() : true
                checked: sourceCardWrapper.rowData && sourceCardWrapper.rowData.checked
                    ? sourceCardWrapper.rowData.checked() : false
                onToggled: function (value) {
                    if (sourceCardWrapper.rowData && sourceCardWrapper.rowData.set)
                        sourceCardWrapper.rowData.set(value)
                }
            }
        }
    }

    Component {
        id: selectComponent

        Item {
            id: selectWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsSelect {
                id: control
                width: parent.width
                theme: selectWrapper.theme
                title: selectWrapper.rowData && selectWrapper.rowData.title
                    ? String(selectWrapper.rowData.title) : ""
                description: selectWrapper.rowData && selectWrapper.rowData.description
                    ? String(selectWrapper.rowData.description) : ""
                options: selectWrapper.rowData
                    ? selectWrapper.rowData.options : []
                value: selectWrapper.rowData && selectWrapper.rowData.value
                    ? selectWrapper.rowData.value() : undefined
                onSelected: function (value) {
                    if (selectWrapper.rowData && selectWrapper.rowData.set)
                        selectWrapper.rowData.set(value)
                }
            }
        }
    }

    Component {
        id: segmentedComponent

        Item {
            id: segmentedWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsSegmented {
                id: control
                width: parent.width
                theme: segmentedWrapper.theme
                title: segmentedWrapper.rowData && segmentedWrapper.rowData.title
                    ? String(segmentedWrapper.rowData.title) : ""
                description: segmentedWrapper.rowData && segmentedWrapper.rowData.description
                    ? String(segmentedWrapper.rowData.description) : ""
                options: segmentedWrapper.rowData
                    ? segmentedWrapper.rowData.options : []
                value: segmentedWrapper.rowData && segmentedWrapper.rowData.value
                    ? segmentedWrapper.rowData.value() : 0
                hint: segmentedWrapper.rowData && segmentedWrapper.rowData.hint
                    ? segmentedWrapper.rowData.hint
                    : function () { return "" }
                onSelected: function (value) {
                    if (segmentedWrapper.rowData && segmentedWrapper.rowData.set)
                        segmentedWrapper.rowData.set(value)
                }
            }
        }
    }

    Component {
        id: noteComponent

        Item {
            id: noteWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsNote {
                id: control
                width: parent.width
                theme: noteWrapper.theme
                title: noteWrapper.rowData && noteWrapper.rowData.title
                    ? String(noteWrapper.rowData.title) : ""
                description: {
                    if (!noteWrapper.rowData)
                        return ""
                    return typeof noteWrapper.rowData.description === "function"
                        ? String(noteWrapper.rowData.description())
                        : String(noteWrapper.rowData.description || "")
                }
            }
        }
    }

    Component {
        id: bangumiComponent

        Item {
            id: bangumiWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            BangumiAccountPanel {
                id: control
                width: parent.width
                theme: bangumiWrapper.theme
                bangumi: bangumiWrapper.catalog ? bangumiWrapper.catalog.bangumi : null
                onLoginRequested: if (bangumiWrapper.catalog)
                    bangumiWrapper.catalog.loginRequested()
                onLogoutRequested: if (bangumiWrapper.catalog)
                    bangumiWrapper.catalog.logoutRequested()
            }
        }
    }

    Component {
        id: pikpakComponent

        Item {
            id: pikpakWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            PikPakPanel {
                id: control
                width: parent.width
                theme: pikpakWrapper.theme
                pikpak: pikpakWrapper.catalog ? pikpakWrapper.catalog.pikpak : null
                active: pikpakWrapper.catalog ? pikpakWrapper.catalog.active : true
            }
        }
    }

    Component {
        id: blacklistComponent

        Item {
            id: blacklistWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            PeerBlacklistPanel {
                id: control
                width: parent.width
                theme: blacklistWrapper.theme
                backend: blacklistWrapper.catalog ? blacklistWrapper.catalog.backend : null
            }
        }
    }

    Component {
        id: pluginsComponent

        Item {
            id: pluginsWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsPluginsPanel {
                id: control
                width: parent.width
                theme: pluginsWrapper.theme
                plugins: pluginsWrapper.catalog
                    ? pluginsWrapper.catalog.sourcePlugins : []
                subscriptions: pluginsWrapper.catalog
                    ? pluginsWrapper.catalog.sourceSubscriptions : []
                busy: !!(pluginsWrapper.catalog
                    && pluginsWrapper.catalog.sourcePluginBusy)
                errorText: pluginsWrapper.catalog
                    ? pluginsWrapper.catalog.sourcePluginError : ""
                onAddRequested: function (input) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.addSourcePlugin(input)
                }
                onRefreshAllRequested: function () {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.refreshAllSourcePlugins()
                }
                onPluginToggleRequested: function (plugin, enabled) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.setSourcePluginEnabled(plugin, enabled)
                }
                onPluginRefreshRequested: function (plugin) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.refreshSourcePlugin(plugin)
                }
                onPluginRemoveRequested: function (plugin) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.removeSourcePlugin(plugin)
                }
                onSubscriptionToggleRequested: function (subscription, enabled) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.setSourceSubscriptionEnabled(
                            subscription, enabled)
                }
                onSubscriptionRefreshRequested: function (subscription) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.refreshSourceSubscription(
                            subscription)
                }
                onSubscriptionRemoveRequested: function (subscription) {
                    if (pluginsWrapper.catalog)
                        pluginsWrapper.catalog.removeSourceSubscription(
                            subscription)
                }
            }
        }
    }

    Component {
        id: subscriptionsComponent

        Item {
            id: subscriptionsWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsSubscriptionPanel {
                id: control
                width: parent.width
                theme: subscriptionsWrapper.theme
                source: subscriptionsWrapper.catalog
                    ? subscriptionsWrapper.catalog.source : null
                subscriptions: subscriptionsWrapper.catalog
                    ? subscriptionsWrapper.catalog.animekoSubscriptions : []
            }
        }
    }
}

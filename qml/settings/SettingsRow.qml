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
        case "switch": return switchComponent
        case "select": return selectComponent
        case "segmented": return segmentedComponent
        case "note": return noteComponent
        case "bangumi": return bangumiComponent
        case "pikpak": return pikpakComponent
        case "blacklist": return blacklistComponent
        case "kazumiPlugins": return kazumiPluginsComponent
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
        id: kazumiPluginsComponent

        Item {
            id: kazumiPluginsWrapper
            property var rowData
            property var catalog
            property var theme

            implicitHeight: control.implicitHeight

            SettingsKazumiPanel {
                id: control
                width: parent.width
                theme: kazumiPluginsWrapper.theme
                source: kazumiPluginsWrapper.catalog
                    ? kazumiPluginsWrapper.catalog.source : null
            }
        }
    }
}

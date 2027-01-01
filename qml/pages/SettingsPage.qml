import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var pikpak
    property var backend
    property var source
    property var theme
    property bool active: false
    property string activeCategory: "account"

    signal bangumiLoginRequested()
    signal bangumiLogoutRequested()

    function ensureSessions() {
        if (page.bangumi)
            page.bangumi.ensureSession()
        if (page.pikpak)
            page.pikpak.loadCredentials()
    }

    onActiveChanged: {
        if (!active)
            return
        Qt.callLater(function () {
            if (page.active)
                page.ensureSessions()
        })
    }

    Component.onCompleted: {
        if (page.active) {
            Qt.callLater(function () {
                if (page.active)
                    page.ensureSessions()
            })
        }
    }

    SettingsCatalog {
        id: settingsCatalog
        backend: page.backend
        bangumi: page.bangumi
        pikpak: page.pikpak
        source: page.source
        theme: page.theme
        active: page.active
    }

    Connections {
        target: settingsCatalog

        function onLoginRequested() {
            page.bangumiLoginRequested()
        }

        function onLogoutRequested() {
            page.bangumiLogoutRequested()
        }
    }

    SettingsVariantRail {
        anchors.fill: parent
        catalog: settingsCatalog
        theme: page.theme
        active: page.active
        activeCategory: page.activeCategory
        onCategoryRequested: function (id) {
            page.activeCategory = id
            settingsCatalog.closeSourceDetail()
        }
    }
}

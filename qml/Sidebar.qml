import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 紧凑图标 Rail 侧栏：固定 64px 宽，只显示图标和选中高亮。
// 上方分组：继续 / 追番 / 探索；下方固定：下载 / 设置，中间留白 + hairline。
// 下载数量直接叠在下载图标的右上角，悬停图标时用 ToolTip 提示名称。
Item {
    id: sidebar

    property var theme
    property int currentRoute: 0
    property int activeDownloads: 0

    readonly property real railWidth: 64
    readonly property color railColor: Qt.tint(
        theme.surface,
        Qt.rgba(theme.textPrimary.r, theme.textPrimary.g,
                theme.textPrimary.b, 0.04))

    readonly property var navItems: [
        { label: "继续", route: 0, icon: "layout-grid" },
        { label: "追番", route: 5, icon: "heart" },
        { label: "探索", route: 1, icon: "compass" },
        { label: "下载", route: 6, icon: "download" },
        { label: "设置", route: 4, icon: "settings" }
    ]
    readonly property var primaryNavItems: navItems.slice(0, 3)
    readonly property var footerNavItems: navItems.slice(3)

    signal navigate(int index)

    implicitWidth: railWidth

    function navItemForRoute(route) {
        var repeaters = [primaryRepeater, footerRepeater]
        for (var r = 0; r < repeaters.length; ++r) {
            var repeater = repeaters[r]
            if (!repeater)
                continue
            for (var i = 0; i < repeater.count; ++i) {
                var item = repeater.itemAt(i)
                if (item && item.navRoute === route)
                    return item
            }
        }
        return null
    }

    function updateSelection(animate) {
        if (!selectionHighlight || !navColumn)
            return

        var item = navItemForRoute(currentRoute)
        var target = item ? item.mapToItem(sidebar, 0, 0).y
                          : -selectionHighlight.height
        selectionHighlight.visible = item !== null
        if (animate && selectionHighlight.y >= 0 && target >= 0) {
            selectionHighlight.y = target
        } else {
            selectionMotion.enabled = false
            selectionHighlight.y = target
            selectionMotion.enabled = true
        }
    }

    onCurrentRouteChanged: updateSelection(true)
    onHeightChanged: updateSelection(false)
    Component.onCompleted: Qt.callLater(function () {
        updateSelection(false)
    })

    Rectangle {
        anchors.fill: parent
        color: sidebar.railColor
    }

    Rectangle {
        anchors.right: parent.right
        width: 1
        height: parent.height
        color: sidebar.theme.hairline
    }

    Rectangle {
        id: selectionHighlight
        x: 12
        y: -height
        width: navColumn.width
        height: 36
        radius: sidebar.theme.radiusButton
        color: sidebar.theme.selected
        border.width: 1
        border.color: Qt.rgba(sidebar.theme.accent.r,
                              sidebar.theme.accent.g,
                              sidebar.theme.accent.b, 0.55)
        visible: false

        Behavior on y {
            id: selectionMotion
            NumberAnimation {
                duration: sidebar.theme.motionSelection
                easing.type: Easing.OutCubic
            }
        }
    }

    ColumnLayout {
        id: navColumn
        x: 12
        y: 12
        width: sidebar.width - 24
        height: sidebar.height - 24
        spacing: sidebar.theme.gapXs

        Repeater {
            id: primaryRepeater
            model: sidebar.primaryNavItems
            delegate: navButtonComponent
        }

        Item { Layout.fillHeight: true }

        Rectangle {
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.topMargin: 4
            Layout.bottomMargin: 4
            Layout.preferredHeight: 1
            color: sidebar.theme.hairline
        }

        Repeater {
            id: footerRepeater
            model: sidebar.footerNavItems
            delegate: navButtonComponent
        }
    }

    Component {
        id: navButtonComponent

        Button {
            id: navButton
            property int navRoute: modelData.route
            readonly property bool active: sidebar.currentRoute === navRoute
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            padding: 0
            focusPolicy: Qt.NoFocus
            hoverEnabled: true
            text: modelData.label

            Accessible.role: Accessible.Button
            Accessible.name: navButton.text
            Accessible.checkable: true
            Accessible.checked: active

            onClicked: sidebar.navigate(navButton.navRoute)

            contentItem: Item {
                NavIcon {
                    id: navIcon
                    width: 18
                    height: 18
                    anchors.centerIn: parent
                    name: modelData.icon
                    color: navButton.active
                        ? sidebar.theme.accentText
                        : navButton.hovered
                            ? sidebar.theme.textPrimary
                            : sidebar.theme.textSecondary

                    Behavior on color {
                        ColorAnimation { duration: sidebar.theme.motionFast }
                    }
                }

                Rectangle {
                    id: downloadBadge
                    visible: navButton.navRoute === 6
                        && sidebar.activeDownloads > 0
                    anchors.horizontalCenter: navIcon.right
                    anchors.verticalCenter: navIcon.top
                    width: Math.max(15, downloadCount.implicitWidth + 6)
                    height: 15
                    radius: height / 2
                    color: sidebar.theme.accent
                    border.width: 1
                    border.color: sidebar.railColor

                    Text {
                        id: downloadCount
                        anchors.centerIn: parent
                        text: sidebar.activeDownloads > 99
                            ? "99+" : sidebar.activeDownloads
                        color: sidebar.theme.accentForeground
                        font.pixelSize: 9
                        font.bold: true
                    }
                }
            }

            ToolTip.visible: navButton.hovered
            ToolTip.text: navButton.text
            ToolTip.delay: 500

            background: Rectangle {
                radius: sidebar.theme.radiusButton
                color: navButton.hovered && !navButton.active
                    ? sidebar.theme.hover
                    : "transparent"

                Behavior on color {
                    ColorAnimation { duration: sidebar.theme.motionFast }
                }
            }
        }
    }
}

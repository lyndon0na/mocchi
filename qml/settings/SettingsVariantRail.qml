import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var catalog
    property var theme
    property bool active: false
    property string activeCategory: "account"
    property string settledCategory: activeCategory
    property int contentSlide: 0
    property bool ready: false

    signal categoryRequested(string id)

    readonly property var orderedCategories: {
        var result = []
        if (!catalog)
            return result
        for (var i = 0; i < catalog.categoryOrder.length; ++i)
            result.push(catalog.category(catalog.categoryOrder[i]))
        return result
    }
    readonly property var currentCategory: catalog
        ? catalog.category(activeCategory) : null
    readonly property string sourceDetailId: root.catalog
        ? String(root.catalog.sourceDetail || "") : ""
    readonly property bool sourceDetailActive: root.activeCategory === "sources"
        && root.sourceDetailId.length > 0
    readonly property real contentPadding: root.theme
        ? root.theme.gapLg : 16
    readonly property int contentSlideDistance: root.theme
        ? Math.round(root.theme.motionPageSlide * 0.6) : 24

    function navItemForCategory(id) {
        if (!navRepeater)
            return null
        for (var i = 0; i < navRepeater.count; ++i) {
            var item = navRepeater.itemAt(i)
            if (item && item.categoryId === id)
                return item
        }
        return null
    }

    function updateSelection(animate) {
        if (!selectionHighlight || !navPane)
            return

        var item = navItemForCategory(root.activeCategory)
        var target = item ? item.mapToItem(navPane, 0, 0).y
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

    onActiveCategoryChanged: {
        var previous = root.settledCategory
        root.settledCategory = root.activeCategory
        root.updateSelection(true)
        Qt.callLater(function () {
            paneFlick.contentY = 0
        })
        if (!root.ready || previous === root.activeCategory)
            return
        var fromIndex = root.catalog
            ? root.catalog.categoryIndex(previous) : 0
        var toIndex = root.catalog
            ? root.catalog.categoryIndex(root.activeCategory) : 0
        root.contentSlide = toIndex < fromIndex
            ? -root.contentSlideDistance : root.contentSlideDistance
        contentTransition.restart()
    }

    onSourceDetailIdChanged: {
        Qt.callLater(function () {
            if (paneFlick)
                paneFlick.contentY = 0
        })
    }

    Component.onCompleted: Qt.callLater(function () {
        root.ready = true
        root.updateSelection(false)
    })

    onActiveChanged: {
        if (root.active)
            Qt.callLater(function () {
                root.updateSelection(false)
            })
    }

    onWidthChanged: {
        if (root.ready)
            root.updateSelection(false)
    }

    onHeightChanged: {
        if (root.ready)
            root.updateSelection(false)
    }

    ParallelAnimation {
        id: contentTransition

        NumberAnimation {
            target: pane
            property: "opacity"
            from: 0.5
            to: 1
            duration: root.theme ? root.theme.motionNormal : 200
            easing.type: Easing.OutCubic
        }

        NumberAnimation {
            target: paneMotion
            property: "y"
            from: root.contentSlide
            to: 0
            duration: root.theme ? root.theme.motionNormal : 200
            easing.type: Easing.OutCubic
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: root.theme.gapLg
        anchors.topMargin: root.theme.gapLg
        anchors.bottomMargin: root.theme.gapLg
        spacing: root.theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: root.theme.gapLg
            spacing: 10

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                Label {
                    text: "设置"
                    color: root.theme.textPrimary
                    font.pixelSize: root.theme.fontDisplay
                    font.bold: true
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    text: "更改即时生效并自动保存"
                    color: root.theme.textMuted
                    font.pixelSize: root.theme.fontMeta
                    elide: Text.ElideRight
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 20

            Item {
                id: navPane
                Layout.preferredWidth: 206
                Layout.minimumWidth: 206
                Layout.maximumWidth: 206
                Layout.fillHeight: true

                Rectangle {
                    id: selectionHighlight
                    x: 0
                    y: -height
                    width: navPane.width
                    height: 44
                    radius: root.theme.radiusButton
                    color: root.theme.selected
                    border.width: 1
                    border.color: Qt.rgba(root.theme.accent.r,
                                          root.theme.accent.g,
                                          root.theme.accent.b, 0.55)
                    visible: false

                    Behavior on y {
                        id: selectionMotion
                        NumberAnimation {
                            duration: root.theme ? root.theme.motionSelection : 170
                            easing.type: Easing.OutCubic
                        }
                    }
                }

                ColumnLayout {
                    id: navColumn
                    anchors.fill: parent
                    spacing: 6

                    Repeater {
                        id: navRepeater
                        model: root.orderedCategories

                        delegate: Button {
                            id: navItem
                            required property var modelData
                            readonly property string categoryId: modelData.id
                            readonly property bool selected: root.activeCategory === modelData.id

                            Layout.fillWidth: true
                            Layout.preferredHeight: 44
                            leftPadding: 10
                            rightPadding: 12
                            hoverEnabled: true
                            focusPolicy: Qt.NoFocus
                            text: modelData.label

                            Accessible.role: Accessible.RadioButton
                            Accessible.name: modelData.label
                            Accessible.checkable: true
                            Accessible.checked: selected

                            onClicked: root.categoryRequested(modelData.id)

                            background: Rectangle {
                                radius: root.theme.radiusButton
                                color: navItem.hovered && !navItem.selected
                                    ? root.theme.hover : "transparent"

                                Behavior on color {
                                    ColorAnimation {
                                        duration: root.theme
                                            ? root.theme.motionFast : 120
                                    }
                                }
                            }

                            contentItem: RowLayout {
                                spacing: 10

                                NavIcon {
                                    Layout.preferredWidth: 18
                                    Layout.preferredHeight: 18
                                    Layout.alignment: Qt.AlignVCenter
                                    name: navItem.modelData.icon
                                    color: navItem.selected
                                        ? root.theme.accentText : root.theme.textSecondary

                                    Behavior on color {
                                        ColorAnimation {
                                            duration: root.theme
                                                ? root.theme.motionFast : 120
                                        }
                                    }
                                }

                                ElidedLabel {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    text: navItem.modelData.label
                                    color: navItem.selected
                                        ? root.theme.accentText : root.theme.textPrimary
                                    font.pixelSize: root.theme.fontBody
                                    font.bold: navItem.selected
                                    elide: Text.ElideRight

                                    Behavior on color {
                                        ColorAnimation {
                                            duration: root.theme
                                                ? root.theme.motionFast : 120
                                        }
                                    }
                                }
                            }
                        }
                    }

                    Item { Layout.fillHeight: true }
                }
            }

            Rectangle {
                Layout.preferredWidth: 1
                Layout.fillHeight: true
                color: root.theme.hairline
            }

            Flickable {
                id: paneFlick
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                contentWidth: width
                contentHeight: pane.height
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { theme: root.theme }

                ColumnLayout {
                    id: pane
                    x: root.contentPadding
                    width: Math.max(0,
                                    paneFlick.width - root.contentPadding * 2)
                    spacing: 0

                    transform: Translate {
                        id: paneMotion
                    }

                    Repeater {
                        model: root.sourceDetailActive
                            ? [] : (root.currentCategory
                                ? root.currentCategory.groups : [])

                        delegate: SettingsGroupContent {
                            required property var modelData
                            required property int index

                            Layout.fillWidth: true
                            Layout.topMargin: index === 0 ? 0
                                : (modelData.compact ? 20 : 34)
                            group: modelData
                            catalog: root.catalog
                            theme: root.theme
                        }
                    }

                    Loader {
                        id: sourceDetailLoader

                        Layout.fillWidth: true
                        visible: root.sourceDetailActive
                        active: root.sourceDetailActive
                        sourceComponent: sourceDetailComponent

                        onItemChanged: {
                            if (item) {
                                item.width = Qt.binding(function () {
                                    return sourceDetailLoader.width
                                })
                            }
                        }
                    }

                    Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 24
                    }
                }
            }
        }
    }

    Component {
        id: sourceDetailComponent

        SettingsSourceDetail {
            catalog: root.catalog
            theme: root.theme
            extensionId: root.sourceDetailId
        }
    }
}

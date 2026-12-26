import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var catalog
    property var theme
    property string activeCategory: "account"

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
    readonly property real scrollGutter: root.theme
        ? root.theme.scrollBarThickness : 10

    onActiveCategoryChanged: Qt.callLater(function () {
        paneFlick.contentY = 0
    })

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: root.theme.gapLg
        anchors.rightMargin: root.theme.gapLg
        anchors.topMargin: root.theme.gapLg
        anchors.bottomMargin: root.theme.gapLg
        spacing: root.theme.gapMd

        RowLayout {
            Layout.fillWidth: true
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

                Label {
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

            ColumnLayout {
                Layout.preferredWidth: 206
                Layout.minimumWidth: 206
                Layout.maximumWidth: 206
                Layout.fillHeight: true
                spacing: 6

                Repeater {
                    model: root.orderedCategories

                    delegate: Button {
                        id: navItem
                        required property var modelData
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
                            color: navItem.selected
                                ? root.theme.selected
                                : (navItem.hovered ? root.theme.hover : "transparent")
                            border.width: navItem.selected ? 1 : 0
                            border.color: navItem.selected
                                ? Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                          root.theme.accent.b, 0.55)
                                : "transparent"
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
                            }

                            Label {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: navItem.modelData.label
                                color: navItem.selected
                                    ? root.theme.accentText : root.theme.textPrimary
                                font.pixelSize: root.theme.fontBody
                                font.bold: navItem.selected
                                elide: Text.ElideRight
                            }
                        }
                    }
                }

                Item { Layout.fillHeight: true }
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
                    x: 0
                    width: Math.max(0, paneFlick.width - root.scrollGutter)
                    spacing: 0

                    Repeater {
                        model: root.currentCategory ? root.currentCategory.groups : []

                        delegate: SettingsGroupContent {
                            required property var modelData
                            required property int index

                            Layout.fillWidth: true
                            Layout.topMargin: index === 0 ? 0 : 34
                            group: modelData
                            catalog: root.catalog
                            theme: root.theme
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
}

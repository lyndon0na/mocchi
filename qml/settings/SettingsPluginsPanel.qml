import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

Item {
    id: root

    property var plugins: []
    property var theme
    property bool busy: false
    property string errorText: ""

    readonly property int pluginCount: plugins ? plugins.length : 0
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
        var count = 0
        for (var i = 0; i < pluginCount; ++i) {
            if (root.plugins[i] && String(root.plugins[i].sourceUrl || "").length > 0)
                ++count
        }
        return count
    }

    signal addRequested(string input)
    signal refreshAllRequested()
    signal pluginToggleRequested(var plugin, bool enabled)
    signal pluginRefreshRequested(var plugin)
    signal pluginRemoveRequested(var plugin)

    implicitHeight: layout.implicitHeight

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
                placeholderText: "输入 Kazumi 规则 JSON、kazumi:// 链接或规则地址"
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
            text: "支持 Kazumi 规则 JSON（API ≤ 10）、kazumi:// 链接和规则地址；播放前静态解析 m3u8 / mp4，找不到时回退无头 WebView 嗅探，不执行规则脚本。"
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
            visible: root.pluginCount === 0 && !root.busy
            text: "还没有插件。导入规则后会保存在本机，可在这里单独启用、刷新或删除。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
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
                    model: root.plugins

                    delegate: Rectangle {
                        id: pluginCard

                        required property var modelData
                        readonly property string urlText: String(modelData.sourceUrl || "")
                        readonly property string metaText: String(modelData.meta || "")
                        readonly property string issueText: !modelData.supported
                            ? "不可用：" + String(modelData.reason || "未知原因")
                            : String(modelData.error || "")

                        width: root.cardWidth
                        implicitHeight: content.implicitHeight + 16
                        radius: root.theme ? root.theme.radiusButton : 8
                        color: root.theme ? root.theme.chipSurface : palette.base
                        border.width: 1
                        border.color: root.theme ? root.theme.hairline : palette.mid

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
                                        text: String(pluginCard.modelData.kindLabel || "")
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
                                    text: String(pluginCard.modelData.name || "未命名规则")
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
                                    enabled: !!pluginCard.modelData.supported
                                        && !root.busy
                                    Accessible.name: "启用 "
                                        + String(pluginCard.modelData.name || "插件")
                                    onToggled: root.pluginToggleRequested(
                                        pluginCard.modelData, checked)
                                }
                            }

                            Binding {
                                target: pluginSwitch
                                property: "checked"
                                value: !!pluginCard.modelData.enabled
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
                                    text: urlText.length > 0 ? urlText : "本地导入"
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
                                    compact: true
                                    text: "刷新"
                                    theme: root.theme
                                    font.pixelSize: root.theme
                                        ? root.theme.fontMeta : 12
                                    enabled: !root.busy
                                    onClicked: root.pluginRefreshRequested(
                                        pluginCard.modelData)
                                }

                                KFlatButton {
                                    compact: true
                                    text: "删除"
                                    theme: root.theme
                                    font.pixelSize: root.theme
                                        ? root.theme.fontMeta : 12
                                    enabled: !root.busy
                                    onClicked: root.pluginRemoveRequested(
                                        pluginCard.modelData)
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
            text: "正在获取插件…"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
        }
    }
}

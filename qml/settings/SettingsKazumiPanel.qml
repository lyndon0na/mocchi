import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.ani 1.0

Item {
    id: root

    property var source
    property var theme

    readonly property var plugins: {
        if (!root.source)
            return []
        try {
            return JSON.parse(String(root.source.kazumiPluginsJson || "[]"))
        } catch (error) {
            return []
        }
    }

    readonly property bool busy: !!(root.source && root.source.kazumiPluginBusy)
    readonly property int refreshableCount: {
        var count = 0
        for (var i = 0; i < plugins.length; ++i) {
            if (String(plugins[i].source_url || "").length > 0)
                ++count
        }
        return count
    }

    implicitHeight: layout.implicitHeight

    function addPlugin() {
        if (!root.source)
            return
        var text = pluginInput.text.trim()
        if (text.length === 0)
            return
        root.source.addKazumiPlugin(text)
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
                enabled: !!root.source && !root.busy
                    && pluginInput.text.trim().length > 0
                onClicked: root.addPlugin()
            }

            KFlatButton {
                text: "刷新全部"
                variant: "outline"
                theme: root.theme
                enabled: !!root.source && !root.busy
                    && root.refreshableCount > 0
                onClicked: root.source.refreshAllKazumiPlugins()
            }
        }

        Label {
            Layout.fillWidth: true
            text: "兼容 Kazumi 规则 JSON（API level ≤ 10）：支持单条 / 数组 JSON、kazumi:// 分享链接和规则文件地址；XPath / API 搜索与选集会作为额外资源源加入。播放入口先静态解析 m3u8 / mp4，找不到时回退到临时无头 WebView 嗅探；不执行站点规则里的任意脚本，也不处理验证码。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }

        Label {
            Layout.fillWidth: true
            visible: !!root.source
                && String(root.source.kazumiPluginError || "").length > 0
            text: root.source ? String(root.source.kazumiPluginError || "") : ""
            color: root.theme ? root.theme.danger : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: root.plugins.length === 0 && !root.busy
            text: "还没有 Kazumi 插件。添加后会保存在本机；规则来自用户自行提供的 JSON 或地址。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
        }

        Repeater {
            model: root.plugins

            delegate: Rectangle {
                required property var modelData
                readonly property string issueText: !modelData.supported
                    ? "不可用：" + String(modelData.reason || "未知原因")
                    : String(modelData.error || "")

                Layout.fillWidth: true
                implicitHeight: pluginCard.implicitHeight
                radius: root.theme ? root.theme.radiusButton : 8
                color: root.theme ? root.theme.chipSurface : palette.base
                border.width: 1
                border.color: root.theme ? root.theme.hairline : palette.mid

                ColumnLayout {
                    id: pluginCard
                    width: parent.width
                    spacing: 7

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 10
                        Layout.rightMargin: 10
                        Layout.topMargin: 10
                        spacing: 8

                        Label {
                            Layout.fillWidth: true
                            text: String(modelData.name || "未命名规则")
                            color: root.theme ? root.theme.textPrimary : palette.windowText
                            font.pixelSize: root.theme ? root.theme.fontBody : 13
                            font.bold: true
                            elide: Text.ElideRight
                        }

                        Label {
                            text: "v" + String(modelData.version || "0")
                                + " · API " + String(modelData.api || "?")
                            color: root.theme ? root.theme.textMuted : palette.windowText
                            font.pixelSize: root.theme ? root.theme.fontMeta : 12
                        }

                        KFlatButton {
                            visible: String(modelData.source_url || "").length > 0
                            text: "刷新"
                            theme: root.theme
                            enabled: !!root.source && !root.busy
                            onClicked: root.source.refreshKazumiPlugin(
                                String(modelData.id || ""))
                        }

                        KFlatButton {
                            text: "删除"
                            theme: root.theme
                            enabled: !!root.source && !root.busy
                            onClicked: root.source.removeKazumiPlugin(
                                String(modelData.id || ""))
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        Layout.leftMargin: 10
                        Layout.rightMargin: 10
                        visible: String(modelData.source_url || "").length > 0
                        text: String(modelData.source_url || "")
                        color: root.theme ? root.theme.textMuted : palette.windowText
                        font.pixelSize: root.theme ? root.theme.fontMeta : 12
                        elide: Text.ElideMiddle
                    }

                    Label {
                        Layout.fillWidth: true
                        Layout.leftMargin: 10
                        Layout.rightMargin: 10
                        text: "搜索：" + String(modelData.search_mode || "xpath")
                            + " · 选集：" + String(modelData.chapter_mode || "xpath")
                        color: root.theme ? root.theme.textSecondary : palette.windowText
                        font.pixelSize: root.theme ? root.theme.fontMeta : 12
                    }

                    KSwitch {
                        Layout.fillWidth: true
                        Layout.leftMargin: 10
                        Layout.rightMargin: 10
                        theme: root.theme
                        text: "启用此播放源"
                        checked: !!modelData.enabled
                        enabled: !!modelData.supported && !!root.source && !root.busy
                        onToggled: {
                            if (root.source)
                                root.source.setKazumiPluginEnabled(
                                    String(modelData.id || ""), checked)
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        Layout.leftMargin: 10
                        Layout.rightMargin: 10
                        visible: issueText.length > 0
                        text: issueText
                        color: root.theme ? root.theme.danger : palette.windowText
                        font.pixelSize: root.theme ? root.theme.fontMeta : 12
                        wrapMode: Text.Wrap
                    }

                    Item {
                        Layout.preferredHeight: 4
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            visible: root.busy
            text: "正在获取 Kazumi 插件…"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
        }
    }
}

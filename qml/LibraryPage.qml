import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var backend
    property var theme
    property var continueItems: []
    property string lastContinueJson: ""
    signal resumeRequested(string key)
    signal removeHistoryRequested(string key)

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function syncContinue() {
        if (!backend)
            return
        if (backend.continueJson !== lastContinueJson) {
            lastContinueJson = backend.continueJson
            continueItems = parseItems(lastContinueJson)
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            page.syncContinue()
        }
    }

    Component.onCompleted: {
        lastContinueJson = backend ? backend.continueJson : "[]"
        continueItems = parseItems(lastContinueJson)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg

            ColumnLayout {
                spacing: 2

                Label {
                    text: "继续观看"
                    color: theme.textPrimary
                    font.pixelSize: theme.fontDisplay
                    font.bold: true
                }

                Label {
                    text: "本地播放进度，按最近观看排序"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }
            }

            Item { Layout.fillWidth: true }

            Label {
                visible: page.continueItems.length > 0
                text: page.continueItems.length + " 条记录"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: page.continueItems.length === 0
                title: "还没有观看记录"
                detail: "从番剧详情页点任意一集开播后，这里会按最近观看时间列出进度。"
            }

            Flickable {
                anchors.fill: parent
                visible: page.continueItems.length > 0
                clip: true
                contentWidth: width
                contentHeight: continueGrid.height
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                FluidFlow {
                    id: continueGrid
                    x: theme.gapLg
                    width: parent.width - theme.gapLg * 2
                    minItemWidth: 272
                    spacing: theme.gapMd

                    Repeater {
                        model: page.continueItems

                        delegate: ContinueCard {
                            width: continueGrid.itemWidth
                            item: modelData
                            theme: page.theme
                            onActivated: page.resumeRequested(modelData.key)
                            onRemoveRequested: page.removeHistoryRequested(modelData.key)
                        }
                    }
                }
            }
        }
    }
}

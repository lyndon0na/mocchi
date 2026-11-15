import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var theme
    property var items: []
    property string lastSearchJson: ""
    property var history: []
    property string lastHistoryJson: ""
    signal openSubject(int id)

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function doSearch(remember) {
        debounce.stop()
        if (field.text.trim().length === 0) {
            items = []
            bangumi.search("", 0)
            return
        }
        if (remember)
            bangumi.rememberSearch(field.text)
        bangumi.search(field.text, 0)
    }

    function syncFromBackend() {
        if (bangumi.searchJson !== lastSearchJson) {
            lastSearchJson = bangumi.searchJson
            items = parseItems(lastSearchJson)
        }
        if (bangumi.searchHistoryJson !== lastHistoryJson) {
            lastHistoryJson = bangumi.searchHistoryJson
            history = parseItems(lastHistoryJson)
        }
    }

    Connections {
        target: bangumi
        function onChanged() {
            page.syncFromBackend()
        }
    }

    Component.onCompleted: {
        lastSearchJson = bangumi.searchJson
        items = parseItems(lastSearchJson)
        lastHistoryJson = bangumi.searchHistoryJson
        history = parseItems(lastHistoryJson)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        ColumnLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: 2

            Label {
                text: "搜索番剧"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Label {
                text: "在 Bangumi 动画条目中搜索"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapXs
            visible: field.text.trim().length === 0 && page.history.length > 0

            Label {
                text: "最近"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
                Layout.rightMargin: theme.gapXs
            }

            Flow {
                Layout.fillWidth: true
                spacing: theme.gapXs

                Repeater {
                    model: page.history

                    delegate: Button {
                        text: modelData
                        Accessible.name: "历史搜索 " + modelData
                        focusPolicy: Qt.NoFocus
                        font.pixelSize: theme.fontMeta
                        onClicked: {
                            field.text = modelData
                            page.doSearch(true)
                        }
                    }
                }
            }

            KFlatButton {
                text: "清空"
                Accessible.name: "清空搜索历史"
                theme: page.theme
                onClicked: bangumi.clearSearchHistory()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapSm

            TextField {
                id: field
                Layout.fillWidth: true
                placeholderText: "输入番剧名，回车搜索"
                selectByMouse: true
                onAccepted: page.doSearch(true)
                onTextChanged: {
                    if (text.trim().length === 0) {
                        debounce.stop()
                        page.items = []
                        bangumi.search("", 0)
                    } else {
                        debounce.restart()
                    }
                }
            }

            Button {
                text: "搜索"
                Accessible.name: "执行搜索"
                enabled: field.text.trim().length > 0 && !bangumi.busy
                onClicked: page.doSearch(true)
            }

            Button {
                text: "清空"
                Accessible.name: "清空输入"
                visible: field.text.length > 0
                onClicked: {
                    field.text = ""
                    field.forceActiveFocus()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapXs

            Label {
                text: "排序"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
                Layout.rightMargin: theme.gapXs
            }

            Repeater {
                model: [
                    { label: "匹配", value: "match" },
                    { label: "热度", value: "heat" },
                    { label: "评分", value: "score" },
                    { label: "排名", value: "rank" }
                ]

                delegate: Button {
                    text: modelData.label
                    Accessible.name: "排序 " + modelData.label
                    checkable: true
                    checked: bangumi.searchSort === modelData.value
                    focusPolicy: Qt.NoFocus
                    font.pixelSize: theme.fontMeta
                    onClicked: bangumi.setSearchSort(modelData.value)
                }
            }

            Item { Layout.fillWidth: true }
        }

        ErrorBanner {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            theme: page.theme
            text: bangumi.error
            onDismissed: bangumi.clearError()
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: field.text.trim().length === 0
                title: "输入番剧名开始搜索"
                detail: "搜索只查询 Bangumi 动画条目，不需要登录。"
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: field.text.trim().length > 0 && page.items.length === 0 && bangumi.busy
                detail: "正在搜索…"
                busy: true
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: field.text.trim().length > 0
                    && page.items.length === 0
                    && !bangumi.busy
                title: "没有找到匹配的番剧"
                detail: "换一个中文名、日文名或别名再试试。"
            }

            Flickable {
                anchors.fill: parent
                visible: page.items.length > 0
                clip: true
                contentWidth: width
                contentHeight: grid.height
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                Flow {
                    id: grid
                    x: theme.gapLg
                    width: parent.width - theme.gapLg * 2
                    spacing: theme.gapLg

                    Repeater {
                        model: page.items

                        delegate: SubjectCard {
                            width: 210
                            item: modelData
                            theme: page.theme
                            onClicked: page.openSubject(modelData.id)
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            visible: page.items.length > 0

            Label {
                text: "共 " + bangumi.searchTotal + " 条结果"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }

            Item { Layout.fillWidth: true }

            Button {
                text: "加载更多"
                visible: bangumi.searchHasMore
                enabled: !bangumi.busy
                onClicked: bangumi.search(field.text, bangumi.searchOffset)
            }
        }
    }

    Timer {
        id: debounce
        interval: 350
        onTriggered: page.doSearch(false)
    }
}

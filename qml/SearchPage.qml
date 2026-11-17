import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var theme
    property bool active: false
    property var items: []
    property var history: []
    property var feed: ({
        todayLabel: "",
        today: [],
        recent: []
    })
    property string lastSearchJson: ""
    property string lastHistoryJson: ""
    property string lastExploreJson: ""
    property bool searchMode: false
    signal openSubject(int id)

    readonly property var sections: [
        { key: "recent", title: "" },
        { key: "today", title: "今日放送" }
    ]

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function parseFeed(text) {
        var empty = { todayLabel: "", today: [], recent: [] }
        try {
            var value = JSON.parse(text || "{}")
            if (!value || typeof value !== "object")
                return empty
            return {
                todayLabel: value.todayLabel || "",
                today: Array.isArray(value.today) ? value.today : [],
                recent: Array.isArray(value.recent) ? value.recent : []
            }
        } catch (error) {
            return empty
        }
    }

    function sectionItems(key) {
        var value = feed ? feed[key] : null
        return Array.isArray(value) ? value : []
    }

    function feedTotal() {
        return sectionItems("today").length + sectionItems("recent").length
    }

    function doSearch(remember) {
        var keyword = field.text.trim()
        if (keyword.length === 0) {
            searchMode = false
            items = []
            return
        }
        searchMode = true
        if (remember)
            bangumi.rememberSearch(field.text)
        bangumi.search(field.text, 0)
    }

    function chooseHistory(keyword) {
        historyPopup.close()
        field.text = keyword
        field.forceActiveFocus()
        doSearch(true)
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
        if (bangumi.exploreJson !== lastExploreJson) {
            lastExploreJson = bangumi.exploreJson
            feed = parseFeed(lastExploreJson)
        }
    }

    function ensureFeed() {
        if (active && bangumi && !bangumi.exploreLoaded && !bangumi.exploreBusy)
            bangumi.explore()
    }

    function openHistory() {
        if (field.text.length === 0 && history.length > 0)
            historyPopup.open()
    }

    onActiveChanged: ensureFeed()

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
        lastExploreJson = bangumi.exploreJson
        feed = parseFeed(lastExploreJson)
        page.ensureFeed()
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
            spacing: theme.gapLg

            Label {
                text: "探索"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
                Layout.alignment: Qt.AlignVCenter
            }

            Item { Layout.fillWidth: true }

            TextField {
                id: field
                Layout.preferredWidth: 360
                placeholderText: "搜索番剧名、原名或别名，回车搜索"
                rightPadding: clearButton.visible ? 58 : 34
                selectByMouse: true
                onAccepted: {
                    historyPopup.close()
                    page.doSearch(true)
                }
                onActiveFocusChanged: {
                    if (activeFocus)
                        page.openHistory()
                    else
                        historyPopup.close()
                }
                onTextChanged: {
                    if (text.trim().length === 0) {
                        page.searchMode = false
                        page.items = []
                        if (activeFocus)
                            page.openHistory()
                    } else {
                        historyPopup.close()
                    }
                }

                Button {
                    id: clearButton
                    visible: field.text.length > 0
                    anchors.right: searchButton.left
                    anchors.rightMargin: 2
                    anchors.verticalCenter: parent.verticalCenter
                    width: 24
                    height: 24
                    padding: 0
                    flat: true
                    focusPolicy: Qt.NoFocus
                    Accessible.name: "清空输入"
                    onClicked: {
                        field.text = ""
                        field.forceActiveFocus()
                    }

                    contentItem: Item {
                        NavIcon {
                            anchors.centerIn: parent
                            width: 13
                            height: 13
                            name: "x"
                            color: page.theme.textMuted
                        }
                    }

                    background: Rectangle {
                        radius: page.theme.radiusControl
                        color: clearButton.hovered ? page.theme.hover : "transparent"
                    }
                }

                Button {
                    id: searchButton
                    anchors.right: parent.right
                    anchors.rightMargin: 4
                    anchors.verticalCenter: parent.verticalCenter
                    width: 26
                    height: 26
                    padding: 0
                    flat: true
                    focusPolicy: Qt.NoFocus
                    enabled: field.text.trim().length > 0
                    Accessible.name: "搜索"
                    onClicked: page.doSearch(true)

                    contentItem: Item {
                        NavIcon {
                            anchors.centerIn: parent
                            width: 14
                            height: 14
                            name: "search"
                            color: searchButton.enabled
                                ? page.theme.accent
                                : page.theme.textMuted
                        }
                    }

                    background: Rectangle {
                        radius: page.theme.radiusControl
                        color: searchButton.hovered ? page.theme.hover : "transparent"
                    }
                }

                // 最近搜索：只在输入框获得焦点且还没输入时浮在它下面。
                Popup {
                    id: historyPopup

                    parent: field
                    x: 0
                    y: field.height + 4
                    width: field.width
                    padding: page.theme.gapMd
                    focus: false
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

                    background: Rectangle {
                        radius: page.theme.radiusSurface
                        color: page.theme.surfaceRaised
                        border.width: 1
                        border.color: page.theme.hairline
                    }

                    contentItem: ColumnLayout {
                        spacing: page.theme.gapSm

                        RowLayout {
                            Layout.fillWidth: true

                            Label {
                                text: "最近搜索"
                                color: page.theme.textMuted
                                font.pixelSize: page.theme.fontMeta
                            }

                            Item { Layout.fillWidth: true }

                            KFlatButton {
                                text: "清空"
                                Accessible.name: "清空搜索历史"
                                theme: page.theme
                                onClicked: {
                                    bangumi.clearSearchHistory()
                                    historyPopup.close()
                                }
                            }
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: page.theme.gapXs

                            Repeater {
                                model: page.history

                                delegate: Button {
                                    text: modelData
                                    Accessible.name: "历史搜索 " + modelData
                                    focusPolicy: Qt.NoFocus
                                    font.pixelSize: page.theme.fontMeta
                                    onClicked: page.chooseHistory(modelData)
                                }
                            }
                        }
                    }
                }
            }
        }

        ErrorBanner {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            theme: page.theme
            text: bangumi.error
            onDismissed: bangumi.clearError()
        }

        // —— 搜索结果 ——
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: theme.gapSm
            visible: page.searchMode && page.items.length > 0

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: theme.gapLg
                spacing: theme.gapXs

                Label {
                    text: "共 " + bangumi.searchTotal + " 条结果"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }

                Item { Layout.fillWidth: true }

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
            }

            Flickable {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                contentWidth: width
                contentHeight: resultGrid.height
                ScrollBar.vertical: KScrollBar { theme: page.theme }

                FluidFlow {
                    id: resultGrid
                    width: parent.width - theme.gapLg
                    minItemWidth: 200
                    spacing: theme.gapLg

                    Repeater {
                        model: page.items

                        delegate: SubjectCard {
                            width: resultGrid.itemWidth
                            item: modelData
                            theme: page.theme
                            onClicked: page.openSubject(modelData.id)
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: theme.gapLg
                visible: bangumi.searchHasMore

                Item { Layout.fillWidth: true }

                Button {
                    text: "加载更多"
                    enabled: !bangumi.searchBusy
                    onClicked: bangumi.search(field.text, bangumi.searchOffset)
                }
            }
        }

        // —— 探索内容 ——
        Flickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.searchMode && page.feedTotal() > 0
            clip: true
            contentWidth: width
            contentHeight: feedColumn.height + theme.gapSm
            ScrollBar.vertical: KScrollBar { theme: page.theme }

            Column {
                id: feedColumn
                width: parent.width - page.theme.gapLg
                spacing: page.theme.gapXl

                Repeater {
                    model: page.sections

                    delegate: Column {
                        id: section
                        width: feedColumn.width
                        spacing: page.theme.gapSm

                        property var sectionItems: page.sectionItems(modelData.key)
                        visible: sectionItems.length > 0

                        RowLayout {
                            width: parent.width
                            spacing: page.theme.gapSm
                            visible: modelData.title.length > 0

                            Label {
                                text: modelData.title
                                color: page.theme.textPrimary
                                font.pixelSize: page.theme.fontHeading
                                font.bold: true
                            }

                            Label {
                                visible: modelData.key === "today"
                                    && page.feed.todayLabel.length > 0
                                text: "· " + page.feed.todayLabel
                                color: page.theme.textMuted
                                font.pixelSize: page.theme.fontMeta
                                Layout.alignment: Qt.AlignBottom
                            }

                            Item { Layout.fillWidth: true }
                        }

                        FluidFlow {
                            id: sectionGrid
                            width: parent.width
                            minItemWidth: 176
                            spacing: page.theme.gapMd

                            Repeater {
                                model: section.sectionItems

                                delegate: SubjectCard {
                                    width: sectionGrid.itemWidth
                                    item: modelData
                                    theme: page.theme
                                    onClicked: page.openSubject(modelData.id)
                                }
                            }
                        }
                    }
                }
            }
        }

        SubjectSkeletonGrid {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: theme.gapLg
            visible: !page.searchMode && page.feedTotal() === 0 && bangumi.exploreBusy
            theme: page.theme
            count: 12
            minItemWidth: 176
            gap: theme.gapMd
        }

        SubjectSkeletonGrid {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: theme.gapLg
            visible: page.searchMode && page.items.length === 0 && bangumi.searchBusy
            theme: page.theme
            count: 10
            minItemWidth: 200
            gap: theme.gapLg
            withHeader: true
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: !page.searchMode && page.feedTotal() === 0 && !bangumi.exploreBusy
                && bangumi.exploreError.length > 0
            title: "探索内容暂时加载失败"
            detail: bangumi.exploreError
            actionText: "重试"
            onAction: bangumi.explore()
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: !page.searchMode && page.feedTotal() === 0 && !bangumi.exploreBusy
                && bangumi.exploreError.length === 0
            title: "暂时没有可展示的内容"
            detail: "用右上角的搜索框直接找番剧试试。"
        }

        StatusView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            theme: page.theme
            visible: page.searchMode && page.items.length === 0 && !bangumi.searchBusy
            title: "没有找到匹配的番剧"
            detail: "换一个中文名、日文名或别名再试试。"
        }
    }
}

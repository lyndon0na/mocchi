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
        { key: "recent", title: "近期注目" },
        { key: "today", title: "今日放送" }
    ]

    readonly property var sortOptions: [
        { value: "match", label: "匹配" },
        { value: "heat", label: "热度" },
        { value: "score", label: "评分" },
        { value: "rank", label: "排名" }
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
            spacing: theme.gapMd

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "探索"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Item { Layout.fillWidth: true }

            Rectangle {
                id: searchBox
                Layout.alignment: Qt.AlignVCenter
                Layout.preferredWidth: 320
                Layout.minimumWidth: 160
                Layout.preferredHeight: 32
                radius: theme.radiusButton
                color: theme.chipSurface
                border.width: field.activeFocus ? 1 : 0
                border.color: Qt.rgba(theme.accent.r, theme.accent.g,
                                      theme.accent.b, 0.55)

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 8
                    anchors.rightMargin: 6
                    spacing: 6

                    Button {
                        id: searchButton
                        Layout.alignment: Qt.AlignVCenter
                        Layout.preferredWidth: 18
                        Layout.preferredHeight: 18
                        padding: 0
                        flat: true
                        focusPolicy: Qt.NoFocus
                        hoverEnabled: true
                        enabled: field.text.trim().length > 0
                        Accessible.name: "搜索"
                        onClicked: {
                            historyPopup.close()
                            page.doSearch(true)
                        }

                        contentItem: Item {
                            NavIcon {
                                anchors.centerIn: parent
                                width: 15
                                height: 15
                                name: "search"
                                color: searchButton.enabled && searchButton.hovered
                                    ? page.theme.accentText
                                    : page.theme.textMuted
                            }
                        }

                        background: Item {}
                    }

                    TextField {
                        id: field
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        padding: 0
                        background: Rectangle { color: "transparent" }
                        placeholderText: "搜索番剧名、原名或别名，回车搜索"
                        placeholderTextColor: page.theme.textMuted
                        color: page.theme.textPrimary
                        selectionColor: page.theme.accent
                        selectedTextColor: page.theme.accentForeground
                        font.pixelSize: page.theme.fontBody
                        verticalAlignment: TextInput.AlignVCenter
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
                    }

                    Item {
                        visible: field.text.length > 0
                        Layout.preferredWidth: 18
                        Layout.preferredHeight: 18

                        Rectangle {
                            anchors.fill: parent
                            radius: 9
                            color: clearHover.hovered ? page.theme.hover : "transparent"

                            HoverHandler {
                                id: clearHover
                            }

                            Text {
                                anchors.centerIn: parent
                                text: "×"
                                color: page.theme.textMuted
                                font.pixelSize: 15
                            }

                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    field.text = ""
                                    field.forceActiveFocus()
                                }
                            }
                        }
                    }
                }

                // 最近搜索：只在输入框获得焦点且还没输入时浮在它下面。
                Popup {
                    id: historyPopup

                    parent: searchBox
                    x: 0
                    y: searchBox.height + 6
                    width: searchBox.width
                    padding: page.theme.gapMd
                    focus: false
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

                    background: Rectangle {
                        radius: page.theme.radiusCard
                        color: page.theme.surfaceRaised
                        border.width: 1
                        border.color: page.theme.hairline
                    }

                    contentItem: ColumnLayout {
                        spacing: page.theme.gapSm

                        RowLayout {
                            Layout.fillWidth: true

                            Label {
                                Layout.alignment: Qt.AlignVCenter
                                text: "最近搜索"
                                color: page.theme.textMuted
                                font.pixelSize: page.theme.fontMeta
                            }

                            Item { Layout.fillWidth: true }

                            KFlatButton {
                                text: "清空"
                                Accessible.name: "清空搜索历史"
                                focusPolicy: Qt.NoFocus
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
                                    id: historyChip

                                    text: modelData
                                    Accessible.name: "历史搜索 " + modelData
                                    focusPolicy: Qt.NoFocus
                                    hoverEnabled: true
                                    implicitHeight: 26
                                    leftPadding: 10
                                    rightPadding: 10
                                    topPadding: 0
                                    bottomPadding: 0
                                    onClicked: page.chooseHistory(modelData)

                                    contentItem: Text {
                                        text: historyChip.text
                                        color: page.theme.textPrimary
                                        font.pixelSize: page.theme.fontMeta
                                        horizontalAlignment: Text.AlignHCenter
                                        verticalAlignment: Text.AlignVCenter
                                    }

                                    background: Rectangle {
                                        radius: page.theme.radiusButton
                                        color: historyChip.hovered || historyChip.down
                                            ? page.theme.selected
                                            : page.theme.chipSurface
                                    }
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
            spacing: theme.gapMd
            visible: page.searchMode && page.items.length > 0

            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: theme.gapLg
                spacing: theme.gapSm

                Label {
                    Layout.alignment: Qt.AlignVCenter
                    text: "共 " + bangumi.searchTotal + " 条结果"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }

                Item { Layout.fillWidth: true }

                Row {
                    Layout.alignment: Qt.AlignVCenter
                    spacing: theme.gapXs

                    Repeater {
                        model: page.sortOptions

                        delegate: ChipTab {
                            theme: page.theme
                            text: modelData.label
                            selected: bangumi.searchSort === modelData.value
                            onClicked: bangumi.setSearchSort(modelData.value)
                        }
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
                    minItemWidth: 190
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

            Item {
                Layout.fillWidth: true
                Layout.rightMargin: theme.gapLg
                visible: bangumi.searchHasMore
                Layout.preferredHeight: visible ? 40 : 0

                KFlatButton {
                    anchors.centerIn: parent
                    text: bangumi.searchBusy ? "加载中…" : "加载更多"
                    enabled: !bangumi.searchBusy
                    theme: page.theme
                    focusPolicy: Qt.NoFocus
                    leftPadding: 16
                    rightPadding: 16
                    font.pixelSize: theme.fontBody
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
                spacing: page.theme.gapSection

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
                                Layout.alignment: Qt.AlignVCenter
                                text: modelData.title
                                color: page.theme.textPrimary
                                font.pixelSize: page.theme.fontHomeHeading
                                font.bold: true
                            }

                            Label {
                                Layout.alignment: Qt.AlignVCenter
                                visible: modelData.key === "today"
                                    && page.feed.todayLabel.length > 0
                                text: page.feed.todayLabel
                                color: page.theme.textMuted
                                font.pixelSize: page.theme.fontHomeMeta
                            }

                            Item { Layout.fillWidth: true }
                        }

                        FluidFlow {
                            id: sectionGrid
                            width: parent.width
                            minItemWidth: 190
                            spacing: page.theme.gapLg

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
            minItemWidth: 190
            gap: theme.gapLg
        }

        SubjectSkeletonGrid {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: theme.gapLg
            visible: page.searchMode && page.items.length === 0 && bangumi.searchBusy
            theme: page.theme
            minItemWidth: 190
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

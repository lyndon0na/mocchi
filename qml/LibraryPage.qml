import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var backend
    property var theme
    property var items: []
    property var continueItems: []
    property int activeType: 3
    property bool lastLoggedIn: false
    property bool lastRestoring: false
    property string lastCollectionsJson: ""
    property string lastContinueJson: ""
    signal openSubject(int id)
    signal loginRequested()
    signal resumeRequested(string key)
    signal removeHistoryRequested(string key)

    readonly property var tabs: [
        { label: "在看", value: 3 },
        { label: "想看", value: 1 },
        { label: "看过", value: 2 },
        { label: "搁置", value: 4 },
        { label: "抛弃", value: 5 },
        { label: "全部", value: 0 }
    ]

    function parseItems(text) {
        try {
            var value = JSON.parse(text || "[]")
            return Array.isArray(value) ? value : []
        } catch (error) {
            return []
        }
    }

    function reload() {
        if (bangumi.loggedIn && !bangumi.restoring)
            bangumi.loadCollections(activeType, 0)
    }

    function selectType(type) {
        activeType = type
        bangumi.rememberCollectionType(type)
        reload()
    }

    function emptyTitle() {
        return activeType === 3 ? "还没有在看的番剧" : "这个分类还没有番剧"
    }

    function syncFromBackend() {
        var becameReady = false
        if (bangumi.loggedIn !== lastLoggedIn) {
            lastLoggedIn = bangumi.loggedIn
            if (lastLoggedIn) {
                if (!bangumi.restoring)
                    becameReady = true
            } else {
                items = []
                lastCollectionsJson = ""
            }
        }
        if (bangumi.restoring !== lastRestoring) {
            lastRestoring = bangumi.restoring
            if (!lastRestoring && bangumi.loggedIn && bangumi.error.length === 0)
                becameReady = true
        }
        if (becameReady)
            reload()
        if (bangumi.collectionsJson !== lastCollectionsJson) {
            lastCollectionsJson = bangumi.collectionsJson
            items = parseItems(lastCollectionsJson)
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
        target: bangumi
        function onChanged() {
            page.syncFromBackend()
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            page.syncContinue()
        }
    }

    Component.onCompleted: {
        activeType = bangumi.collectionType
        lastLoggedIn = bangumi.loggedIn
        lastRestoring = bangumi.restoring
        lastCollectionsJson = bangumi.collectionsJson
        items = parseItems(lastCollectionsJson)
        lastContinueJson = backend ? backend.continueJson : "[]"
        continueItems = parseItems(lastContinueJson)
        if (bangumi.loggedIn && !bangumi.restoring)
            reload()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true

            ColumnLayout {
                spacing: 2

                Label {
                    text: "我的番剧"
                    color: theme.textPrimary
                    font.pixelSize: theme.fontDisplay
                    font.bold: true
                }

                Label {
                    text: "Bangumi 收藏与观看进度"
                    color: theme.textMuted
                    font.pixelSize: theme.fontMeta
                }
            }

            Item { Layout.fillWidth: true }

            Label {
                text: bangumi.status
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }

            Button {
                text: "刷新"
                enabled: bangumi.loggedIn && !bangumi.busy
                onClicked: page.reload()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: theme.gapSm
            visible: page.continueItems.length > 0

            Label {
                text: "继续观看"
                color: theme.textPrimary
                font.pixelSize: theme.fontHeading
                font.bold: true
            }

            Flow {
                Layout.fillWidth: true
                spacing: theme.gapMd

                Repeater {
                    model: page.continueItems.slice(0, 4)

                    delegate: ContinueCard {
                        item: modelData
                        theme: page.theme
                        onActivated: page.resumeRequested(modelData.key)
                        onRemoveRequested: page.removeHistoryRequested(modelData.key)
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 40
            spacing: theme.gapXs

            Button {
                text: "在看"
                checkable: true
                checked: page.activeType === 3
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(3)
            }
            Button {
                text: "想看"
                checkable: true
                checked: page.activeType === 1
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(1)
            }
            Button {
                text: "看过"
                checkable: true
                checked: page.activeType === 2
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(2)
            }
            Button {
                text: "搁置"
                checkable: true
                checked: page.activeType === 4
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(4)
            }
            Button {
                text: "抛弃"
                checkable: true
                checked: page.activeType === 5
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(5)
            }
            Button {
                text: "全部"
                checkable: true
                checked: page.activeType === 0
                focusPolicy: Qt.NoFocus
                onClicked: page.selectType(0)
            }

            Item { Layout.fillWidth: true }

            Label {
                visible: bangumi.loggedIn && page.items.length > 0
                text: page.items.length + " / " + bangumi.collectionsTotal + " 部"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }
        }

        ErrorBanner {
            Layout.fillWidth: true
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
                visible: bangumi.restoring && !bangumi.loggedIn
                detail: "正在恢复登录…"
                busy: true
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: !bangumi.loggedIn && !bangumi.restoring
                title: "登录 Bangumi 后查看收藏"
                detail: "登录后可以按在看、想看、看过等状态浏览自己的番剧库。"
                actionText: "登录 Bangumi"
                onAction: page.loginRequested()
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: bangumi.loggedIn && page.items.length === 0 && bangumi.busy
                title: ""
                detail: "正在读取收藏…"
                busy: true
            }

            StatusView {
                anchors.fill: parent
                theme: page.theme
                visible: bangumi.loggedIn && page.items.length === 0
                    && !bangumi.busy && !bangumi.restoring
                    && bangumi.error.length === 0
                title: page.emptyTitle()
                detail: "可以在 Bangumi 网页端添加收藏，或在搜索页浏览番剧。"
            }

            Flickable {
                anchors.fill: parent
                visible: bangumi.loggedIn && page.items.length > 0
                clip: true
                contentWidth: width
                contentHeight: grid.height
                ScrollBar.vertical: ScrollBar { }

                Flow {
                    id: grid
                    width: parent.width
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
            visible: bangumi.loggedIn && page.items.length > 0

            Item { Layout.fillWidth: true }

            Button {
                text: "加载更多"
                visible: bangumi.collectionsHasMore
                enabled: !bangumi.busy
                onClicked: bangumi.loadCollections(page.activeType, bangumi.collectionsOffset)
            }
        }
    }
}

import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 手动选择弹幕标题的二级弹窗：搜索 Bilibili / 巴哈姆特条目，按条目记住选择。
Dialog {
    id: dialog

    property var danmaku: null
    property var theme: null
    // Popup/Dialog 自带只读的 availableWidth/availableHeight（内容可用区），
    // 这里用 hostWidth/hostHeight 表示宿主页面尺寸，用于自适应宽高与居中。
    property real hostWidth: 1180
    property real hostHeight: 760

    // 当前搜索会话状态：每次打开重置，关闭后丢弃；用户编辑过搜索框后不再被条目名覆盖。
    property bool searchEdited: false
    property bool searchAttempted: false
    property string lastSubjectTitle: ""
    property string lastSource: ""
    property string lastTitleMatchLabel: ""
    property string candidatesJsonCache: ""
    property var candidates: []

    readonly property color textColor: theme ? theme.mediaText : "white"
    readonly property color mutedColor: theme ? theme.mediaTextMuted : "#B0B0B0"
    readonly property color dangerColor: theme ? theme.chromeDanger : "#FF8080"
    readonly property color borderColor: theme ? theme.mediaBorder : "#404040"
    readonly property color accentColor: theme ? theme.accent : "#4C8DFF"
    readonly property color accentText: theme ? theme.accentForeground : "black"
    readonly property int bodySize: theme ? theme.fontBody : 13
    readonly property int metaSize: theme ? theme.fontMeta : 12
    readonly property int captionSize: theme ? theme.fontCaption : 11
    readonly property int gapXs: theme ? theme.gapXs : 4
    readonly property int gapSm: theme ? theme.gapSm : 8
    readonly property int gapMd: theme ? theme.gapMd : 12
    readonly property int gapLg: theme ? theme.gapLg : 16
    readonly property bool busy: danmaku ? !!danmaku.titleSearchBusy : false
    readonly property string errorText: danmaku ? (danmaku.titleSearchError || "") : ""
    readonly property string titleMatchLabel: danmaku ? (danmaku.titleMatchLabel || "") : ""
    readonly property string subjectTitle: danmaku ? (danmaku.subjectTitle || "") : ""
    readonly property string sourceHint: {
        var source = danmaku ? String(danmaku.source || "auto") : "auto"
        if (source === "bilibili")
            return qsTr("Bilibili")
        if (source === "bahamut")
            return qsTr("巴哈姆特動畫瘋")
        if (source === "none")
            return qsTr("未启用任何来源")
        return qsTr("Bilibili + 巴哈姆特動畫瘋")
    }
    readonly property bool showCandidates: candidates.length > 0 && !busy
    readonly property bool showStateMessage: !showCandidates

    // 弹窗始终使用深色媒体令牌；显式设置 palette，避免浅色系统主题下
    // TextField 光标 / 选中与滚动条回退色沿用浅色 palette。
    palette.window: theme ? theme.mediaSurface : "#202020"
    palette.windowText: textColor
    palette.base: theme ? theme.mediaSurface : "#202020"
    palette.text: textColor
    palette.placeholderText: mutedColor
    palette.highlight: accentColor
    palette.highlightedText: accentText
    palette.buttonText: textColor

    title: qsTr("手动选择标题")
    modal: true
    standardButtons: Dialog.NoButton
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    header: null
    padding: 0
    width: Math.max(320, Math.min(680, hostWidth - 96))
    height: Math.max(300, Math.min(620, hostHeight - 96))
    x: Math.round((hostWidth - width) / 2)
    y: Math.round((hostHeight - height) / 2)

    onOpened: {
        searchEdited = false
        searchAttempted = false
        candidates = []
        candidatesJsonCache = danmaku ? (danmaku.titleCandidatesJson || "[]") : "[]"
        lastSubjectTitle = subjectTitle
        lastSource = danmaku ? (danmaku.source || "") : ""
        lastTitleMatchLabel = titleMatchLabel
        searchField.text = subjectTitle
        if (subjectTitle.trim().length > 0)
            runTitleSearch()
        searchField.forceActiveFocus()
    }

    onClosed: {
        searchEdited = false
        searchAttempted = false
    }

    function runTitleSearch() {
        if (!danmaku)
            return
        searchAttempted = true
        danmaku.searchTitles(searchField.text.trim())
    }

    function parseCandidates(text) {
        try {
            var parsed = JSON.parse(text || "[]")
            return Array.isArray(parsed) ? parsed : []
        } catch (error) {
            return []
        }
    }

    function syncCandidates() {
        var text = danmaku ? (danmaku.titleCandidatesJson || "[]") : "[]"
        if (text === candidatesJsonCache)
            return
        candidatesJsonCache = text
        candidates = parseCandidates(text)
    }

    // 桥接所有属性共用一个 changed 信号，QML 的 onXxxChanged 每次都会触发；
    // 因此只比较缓存值，真正变化时才处理，避免误重置状态或覆盖用户输入。
    function handleSubjectTitle() {
        if (!opened || !danmaku)
            return
        var title = subjectTitle
        if (title === lastSubjectTitle)
            return
        lastSubjectTitle = title
        searchAttempted = false
        candidates = []
        candidatesJsonCache = danmaku.titleCandidatesJson || "[]"
        if (searchEdited)
            return
        if (searchField.text !== title)
            searchField.text = title
        if (title.trim().length > 0)
            runTitleSearch()
    }

    function handleSource() {
        if (!opened || !danmaku)
            return
        var source = danmaku.source || ""
        if (source === lastSource)
            return
        lastSource = source
        searchAttempted = false
    }

    function handleTitleMatchLabel() {
        if (!opened || !danmaku)
            return
        var label = titleMatchLabel
        if (label === lastTitleMatchLabel)
            return
        lastTitleMatchLabel = label
        searchAttempted = false
    }

    function selectCandidate(candidate) {
        if (!candidate)
            return
        if (danmaku)
            danmaku.selectTitle(candidate.id, candidate.source, candidate.title)
        close()
    }

    function clearManualTitle() {
        if (danmaku)
            danmaku.clearTitleMatch()
        close()
    }

    Connections {
        target: dialog.danmaku

        function onSubjectTitleChanged() {
            dialog.handleSubjectTitle()
        }
        function onSourceChanged() {
            dialog.handleSource()
        }
        function onTitleMatchLabelChanged() {
            dialog.handleTitleMatchLabel()
        }
        function onTitleCandidatesJsonChanged() {
            if (dialog.opened)
                dialog.syncCandidates()
        }
    }

    background: Rectangle {
        color: dialog.theme ? dialog.theme.mediaSurface : "#202020"
        radius: dialog.theme ? dialog.theme.mediaRadius : 10
        border.width: 1
        border.color: dialog.borderColor
    }

    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.gapLg
            Layout.rightMargin: dialog.gapSm
            Layout.topMargin: dialog.gapLg
            Layout.bottomMargin: dialog.gapMd
            spacing: dialog.gapSm

            ColumnLayout {
                Layout.fillWidth: true
                spacing: dialog.gapXs

                Label {
                    Layout.fillWidth: true
                    text: qsTr("手动选择标题")
                    color: dialog.textColor
                    font.pixelSize: dialog.theme ? dialog.theme.fontTitle : 18
                    font.weight: Font.Medium
                }

                Label {
                    Layout.fillWidth: true
                    text: qsTr("搜索并选择作品条目；按条目记忆，优先于站点映射与自动搜索。")
                    color: dialog.mutedColor
                    font.pixelSize: dialog.bodySize
                    wrapMode: Text.WordWrap
                }

                Label {
                    Layout.fillWidth: true
                    text: qsTr("当前搜索来源：%1").arg(dialog.sourceHint)
                    color: dialog.mutedColor
                    font.pixelSize: dialog.metaSize
                    wrapMode: Text.WordWrap
                }
            }

            PlayerIconButton {
                theme: dialog.theme
                iconName: "x"
                iconSize: 16
                iconOpacity: 0.85
                implicitWidth: 28
                implicitHeight: 28
                Layout.alignment: Qt.AlignTop
                Accessible.name: qsTr("关闭标题选择")
                onClicked: dialog.close()
            }
        }

        Rectangle {
            id: currentMatchBanner

            Layout.fillWidth: true
            Layout.leftMargin: dialog.gapLg
            Layout.rightMargin: dialog.gapLg
            Layout.bottomMargin: dialog.gapMd
            visible: dialog.titleMatchLabel.length > 0
            implicitHeight: currentMatchContent.implicitHeight + 20
            radius: dialog.theme ? dialog.theme.radiusSmall : 4
            color: dialog.theme ? dialog.theme.mediaSelected : "#335588"
            border.width: 1
            border.color: dialog.accentColor

            RowLayout {
                id: currentMatchContent

                x: 12
                y: 10
                width: parent.width - 24
                spacing: dialog.gapMd

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2

                    Label {
                        Layout.fillWidth: true
                        text: qsTr("当前手动标题")
                        color: dialog.mutedColor
                        font.pixelSize: dialog.captionSize
                    }

                    Label {
                        Layout.fillWidth: true
                        text: dialog.titleMatchLabel
                        color: dialog.textColor
                        font.pixelSize: dialog.bodySize
                        wrapMode: Text.WordWrap
                    }
                }

                Rectangle {
                    id: clearMatchButton

                    readonly property bool hovered: clearMatchHover.hovered

                    Layout.alignment: Qt.AlignVCenter
                    implicitWidth: clearMatchLabel.implicitWidth + 22
                    implicitHeight: 30
                    radius: dialog.theme ? dialog.theme.radiusSmall : 4
                    color: clearMatchButton.hovered
                        ? (dialog.theme ? dialog.theme.mediaHover : "#333333")
                        : "transparent"
                    border.width: 1
                    border.color: dialog.accentColor

                    Label {
                        id: clearMatchLabel
                        anchors.centerIn: parent
                        text: qsTr("恢复自动匹配")
                        color: dialog.textColor
                        font.pixelSize: dialog.metaSize
                    }

                    HoverHandler { id: clearMatchHover }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: dialog.clearManualTitle()
                    }

                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("恢复自动匹配")
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.gapLg
            Layout.rightMargin: dialog.gapLg
            Layout.bottomMargin: dialog.gapMd
            spacing: dialog.gapSm

            TextField {
                id: searchField

                Layout.fillWidth: true
                implicitHeight: 36
                leftPadding: 12
                rightPadding: 12
                topPadding: 0
                bottomPadding: 0
                verticalAlignment: TextInput.AlignVCenter
                color: dialog.textColor
                placeholderText: qsTr("输入作品标题或原名")
                placeholderTextColor: dialog.mutedColor
                selectionColor: dialog.accentColor
                selectedTextColor: dialog.accentText
                selectByMouse: true
                font.pixelSize: dialog.bodySize
                onAccepted: dialog.runTitleSearch()
                onTextEdited: dialog.searchEdited = true
                background: Rectangle {
                    radius: dialog.theme ? dialog.theme.radiusSmall : 4
                    color: dialog.theme ? dialog.theme.mediaHover : "#303030"
                    border.width: 1
                    border.color: searchField.activeFocus
                        ? dialog.accentColor : dialog.borderColor
                }
            }

            Rectangle {
                id: searchButton

                readonly property bool hovered: searchHover.hovered
                readonly property bool active: dialog.danmaku !== null

                implicitWidth: Math.max(72, searchButtonLabel.implicitWidth + 28)
                implicitHeight: 36
                radius: dialog.theme ? dialog.theme.radiusSmall : 4
                color: !searchButton.active
                    ? (dialog.theme ? dialog.theme.mediaHover : "#303030")
                    : (searchButton.hovered
                        ? Qt.lighter(dialog.accentColor, 1.08) : dialog.accentColor)
                opacity: searchButton.active ? 1 : 0.55
                border.width: 1
                border.color: searchButton.active
                    ? dialog.accentColor : dialog.borderColor

                Label {
                    id: searchButtonLabel
                    anchors.centerIn: parent
                    text: qsTr("搜索")
                    color: searchButton.active ? dialog.accentText : dialog.mutedColor
                    font.pixelSize: dialog.bodySize
                }

                HoverHandler { id: searchHover }

                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: dialog.runTitleSearch()
                }

                Accessible.role: Accessible.Button
                Accessible.name: qsTr("搜索作品标题")
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: dialog.gapLg
            Layout.rightMargin: dialog.gapLg
            Layout.bottomMargin: dialog.gapMd

            ListView {
                id: candidateList

                anchors.fill: parent
                visible: dialog.showCandidates
                clip: true
                spacing: 8
                model: dialog.candidates
                boundsBehavior: Flickable.StopAtBounds

                ScrollBar.vertical: KScrollBar {
                    theme: dialog.theme
                    handleColor: dialog.mutedColor
                }

                delegate: Rectangle {
                    id: candidateCard

                    required property var modelData

                    readonly property string titleText: modelData.title || ""
                    readonly property string detailText: modelData.detail || ""
                    readonly property string sourceText: modelData.sourceLabel
                        || modelData.source || ""
                    readonly property bool hovered: candidateHover.hovered

                    width: ListView.view ? ListView.view.width : 0
                    height: candidateBody.implicitHeight + 20
                    radius: dialog.theme ? dialog.theme.radiusSmall : 4
                    color: hovered
                        ? (dialog.theme ? dialog.theme.mediaHover : "#333333")
                        : "transparent"
                    border.width: 1
                    border.color: hovered ? dialog.accentColor : dialog.borderColor

                    ColumnLayout {
                        id: candidateBody

                        x: 12
                        y: 10
                        width: parent.width - 24
                        spacing: 4

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: dialog.gapSm

                            Label {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                text: candidateCard.titleText
                                color: dialog.textColor
                                font.pixelSize: dialog.bodySize
                                font.weight: Font.Medium
                                wrapMode: Text.WordWrap
                            }

                            Rectangle {
                                Layout.alignment: Qt.AlignVCenter
                                visible: candidateCard.sourceText.length > 0
                                implicitWidth: sourceBadgeLabel.implicitWidth + 12
                                implicitHeight: 18
                                radius: 3
                                color: dialog.theme
                                    ? dialog.theme.mediaSelected : "#335588"
                                border.width: 1
                                border.color: dialog.borderColor

                                Label {
                                    id: sourceBadgeLabel
                                    anchors.centerIn: parent
                                    text: candidateCard.sourceText
                                    color: dialog.mutedColor
                                    font.pixelSize: dialog.captionSize
                                }
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            visible: candidateCard.detailText.length > 0
                            text: candidateCard.detailText
                            color: dialog.mutedColor
                            font.pixelSize: dialog.metaSize
                            wrapMode: Text.WordWrap
                        }
                    }

                    HoverHandler { id: candidateHover }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: dialog.selectCandidate(candidateCard.modelData)
                    }

                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("选择 %1").arg(candidateCard.titleText)
                }
            }

            ColumnLayout {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: dialog.showStateMessage
                spacing: dialog.gapSm

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    visible: dialog.busy
                    text: qsTr("正在搜索候选作品…")
                    color: dialog.mutedColor
                    font.pixelSize: dialog.bodySize
                }

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    visible: !dialog.busy && dialog.searchAttempted
                             && dialog.errorText.length > 0
                    text: dialog.errorText
                    color: dialog.dangerColor
                    font.pixelSize: dialog.bodySize
                    wrapMode: Text.WordWrap
                }

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    visible: !dialog.busy && dialog.searchAttempted
                             && dialog.errorText.length === 0
                    text: qsTr("没有找到候选作品，可尝试日文原名或繁体译名，或关闭后调整开启的来源再搜索")
                    color: dialog.mutedColor
                    font.pixelSize: dialog.bodySize
                    wrapMode: Text.WordWrap
                }

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    visible: !dialog.busy && !dialog.searchAttempted
                    text: qsTr("输入作品标题开始搜索")
                    color: dialog.mutedColor
                    font.pixelSize: dialog.bodySize
                    wrapMode: Text.WordWrap
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.gapLg
            Layout.rightMargin: dialog.gapLg
            Layout.bottomMargin: dialog.gapLg
            spacing: dialog.gapSm

            ElidedLabel {
                Layout.fillWidth: true
                text: dialog.showCandidates
                    ? qsTr("共 %1 个候选，点击即可选择").arg(dialog.candidates.length)
                    : ""
                color: dialog.mutedColor
                font.pixelSize: dialog.metaSize
                elide: Text.ElideRight
            }

            Rectangle {
                id: closeButton

                readonly property bool hovered: closeHover.hovered

                Layout.alignment: Qt.AlignVCenter
                implicitWidth: closeButtonLabel.implicitWidth + 28
                implicitHeight: 32
                radius: dialog.theme ? dialog.theme.radiusSmall : 4
                color: closeButton.hovered
                    ? (dialog.theme ? dialog.theme.mediaHover : "#333333")
                    : "transparent"
                border.width: 1
                border.color: closeButton.hovered
                    ? dialog.accentColor : dialog.borderColor

                Label {
                    id: closeButtonLabel
                    anchors.centerIn: parent
                    text: qsTr("关闭")
                    color: dialog.textColor
                    font.pixelSize: dialog.metaSize
                }

                HoverHandler { id: closeHover }

                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: dialog.close()
                }

                Accessible.role: Accessible.Button
                Accessible.name: qsTr("关闭")
            }
        }
    }
}

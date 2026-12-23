import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 详情页右侧主栏：无卡片开放分区，顺序固定为简介、剧集、角色、关联与推荐。
Item {
    id: mainRoot

    property var controller
    property var theme
    property real horizontalPadding: 22
    property real topPadding: 4
    property real bottomPadding: 26
    property bool summaryExpanded: false

    signal batchRequested(var anchor)
    signal recordRequested(var anchor)

    readonly property var subject: controller ? controller.subject : null
    readonly property bool loggedIn: controller && controller.bangumi
        ? controller.bangumi.loggedIn === true : false
    readonly property int characterTotal: {
        if (!mainRoot.controller)
            return 0
        var total = mainRoot.controller.bangumi
            ? Number(mainRoot.controller.bangumi.charactersTotal) || 0 : 0
        return Math.max(total, mainRoot.controller.characters.length)
    }
    // 角色不再按定位筛选，直接按当前可用宽度展示固定数量，超出部分进「更多角色」。
    readonly property int characterItemWidth: 72
    readonly property int characterSpacing: 20
    readonly property int visibleCharacterCount: {
        var available = Math.max(0, mainRoot.width - mainRoot.horizontalPadding * 2)
        var fit = Math.floor((available + characterSpacing)
            / (characterItemWidth + characterSpacing))
        return Math.max(1, fit)
    }
    readonly property var visibleCharacters: {
        var list = mainRoot.controller && Array.isArray(mainRoot.controller.characters)
            ? mainRoot.controller.characters : []
        return list.slice(0, mainRoot.visibleCharacterCount)
    }
    readonly property bool hasCharacters: mainRoot.controller
        && mainRoot.controller.characters.length > 0
    readonly property bool hasRelated: mainRoot.controller
        && (mainRoot.controller.relations.length > 0
            || mainRoot.controller.recs.length > 0)
    readonly property bool showCharactersSkeleton: mainRoot.controller
        && mainRoot.controller.showCharactersSkeleton === true
    readonly property bool showRelatedSkeleton: mainRoot.controller
        && mainRoot.controller.showRelatedSkeleton === true

    implicitWidth: parent ? parent.width : 800
    implicitHeight: contentColumn.implicitHeight + topPadding + bottomPadding
    width: parent ? parent.width : 800
    height: implicitHeight

    function relatedMeta(item) {
        if (!item)
            return ""
        var parts = []
        var date = String(item.date || "")
        if (date.length >= 4)
            parts.push(date.slice(0, 4))
        var platform = String(item.platform || "")
        if (platform.length > 0 && platform !== "TV")
            parts.push(platform)
        if (item.eps > 0)
            parts.push(item.eps + " 集")
        if (item.score > 0)
            parts.push(item.score.toFixed(1) + " 分")
        return parts.join(" · ")
    }

    function bar(alpha) {
        return Qt.rgba(mainRoot.theme.textPrimary.r, mainRoot.theme.textPrimary.g,
                       mainRoot.theme.textPrimary.b, alpha)
    }

    function characterName(item) {
        if (!item)
            return ""
        return item.name_cn && item.name_cn.length > 0 ? item.name_cn : (item.name || "")
    }

    function characterCasts(item) {
        if (!item || !Array.isArray(item.casts) || item.casts.length === 0)
            return ""
        return "CV. " + item.casts.join(" / ")
    }

    Connections {
        target: mainRoot.controller
        function onSubjectIdChanged() {
            mainRoot.summaryExpanded = false
        }
    }

    Column {
        id: contentColumn
        x: mainRoot.horizontalPadding
        y: mainRoot.topPadding
        width: Math.max(0, mainRoot.width - mainRoot.horizontalPadding * 2)
        spacing: 22

        // —— 简介（开放式文字区块） ——
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 22

                Rectangle {
                    id: summaryBar
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: mainRoot.theme.accent
                }

                Text {
                    anchors.left: summaryBar.right
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: "简介"
                    color: mainRoot.theme.textPrimary
                    font.pixelSize: 15
                    font.bold: true
                }
            }

            Flow {
                width: parent.width
                spacing: 6
                visible: mainRoot.controller
                    && mainRoot.controller.metaChips.length > 0

                Repeater {
                    model: mainRoot.controller ? mainRoot.controller.metaChips : []

                    delegate: Rectangle {
                        required property var modelData

                        height: 20
                        width: metaChipText.implicitWidth + 16
                        radius: 10
                        color: mainRoot.theme.metaSurface
                        border.width: 1
                        border.color: mainRoot.theme.metaBorder

                        Text {
                            id: metaChipText
                            anchors.centerIn: parent
                            text: modelData
                            color: mainRoot.theme.textSecondary
                            font.pixelSize: 10
                        }
                    }
                }
            }

            Text {
                id: summaryText
                width: parent.width
                visible: text.length > 0
                text: mainRoot.subject ? (mainRoot.subject.summary || "") : ""
                color: mainRoot.theme.textPrimary
                opacity: 0.82
                font.pixelSize: 13
                lineHeight: 1.68
                wrapMode: Text.Wrap
                maximumLineCount: mainRoot.summaryExpanded ? 10000 : 6
                elide: mainRoot.summaryExpanded ? Text.ElideNone : Text.ElideRight
            }

            Text {
                width: parent.width
                visible: !summaryText.visible
                text: "暂无简介"
                color: mainRoot.theme.textMuted
                font.pixelSize: 12
            }

            Item {
                width: 68
                height: 18
                visible: mainRoot.summaryExpanded || summaryText.truncated

                Text {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: mainRoot.summaryExpanded ? "收起" : "展开全文"
                    color: mainRoot.theme.accentText
                    font.pixelSize: 11
                    font.bold: true
                }

                HoverHandler {
                    cursorShape: Qt.PointingHandCursor
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: mainRoot.summaryExpanded = !mainRoot.summaryExpanded
                }
            }

            Flow {
                width: parent.width
                spacing: 6
                visible: mainRoot.controller
                    && mainRoot.controller.tagItems.length > 0

                Repeater {
                    model: mainRoot.controller ? mainRoot.controller.tagItems : []

                    delegate: Rectangle {
                        required property var modelData

                        height: 20
                        width: tagText.implicitWidth + 14
                        radius: 5
                        color: mainRoot.theme.tagSurface
                        border.width: 1
                        border.color: mainRoot.theme.tagBorder

                        Text {
                            id: tagText
                            anchors.centerIn: parent
                            text: modelData
                            color: mainRoot.theme.tagText
                            font.pixelSize: 10
                        }
                    }
                }
            }
        }

        // —— 剧集（紧跟简介） ——
        Column {
            width: parent.width
            spacing: 10

            Item {
                width: parent.width
                height: 28

                Rectangle {
                    id: episodesBar
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: 14
                    radius: 2
                    color: mainRoot.theme.accent
                }

                Text {
                    anchors.left: episodesBar.right
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: "剧集"
                    color: mainRoot.theme.textPrimary
                    font.pixelSize: 14
                    font.bold: true
                }

                Row {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    KFlatButton {
                        id: batchButton
                        text: "批量 ▾"
                        theme: mainRoot.theme
                        height: 28
                        enabled: mainRoot.controller
                            ? mainRoot.controller.shownEpisodes.length > 0 : false
                        onClicked: {
                            if (mainRoot.controller) {
                                mainRoot.controller.tileMenuClose()
                                mainRoot.controller.collectionMenuClose()
                                mainRoot.controller.recordPopupClose()
                            }
                            mainRoot.batchRequested(batchButton)
                        }
                    }

                    KFlatButton {
                        id: episodeRecordButton
                        text: "评价"
                        theme: mainRoot.theme
                        height: 28
                        visible: mainRoot.loggedIn
                        onClicked: {
                            if (mainRoot.controller) {
                                mainRoot.controller.tileMenuClose()
                                mainRoot.controller.collectionMenuClose()
                                mainRoot.controller.batchMenuClose()
                            }
                            mainRoot.recordRequested(episodeRecordButton)
                        }
                    }
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: mainRoot.theme.divider
            }

            Row {
                width: parent.width
                spacing: 4

                Repeater {
                    model: mainRoot.controller ? mainRoot.controller.tabs : []

                    delegate: Button {
                        id: typeTab
                        required property var modelData

                        readonly property bool selected: mainRoot.controller
                            && mainRoot.controller.activeType === modelData.value

                        Accessible.role: Accessible.RadioButton
                        Accessible.name: "剧集分类 " + modelData.label
                        Accessible.checkable: true
                        Accessible.checked: typeTab.selected
                        Accessible.onPressAction: if (mainRoot.controller) {
                            mainRoot.controller.activeType = modelData.value
                        }
                        focusPolicy: Qt.NoFocus
                        height: 28
                        width: typeTabText.implicitWidth + 20
                        padding: 0
                        onClicked: if (mainRoot.controller) {
                            mainRoot.controller.activeType = modelData.value
                        }

                        background: Rectangle {
                            radius: 6
                            color: typeTab.selected
                                ? mainRoot.theme.selected
                                : (typeTabHover.hovered
                                   ? mainRoot.theme.hover : "transparent")
                            border.width: typeTab.selected ? 1 : 0
                            border.color: mainRoot.theme.accentSoftBorder
                        }

                        contentItem: Text {
                            id: typeTabText
                            text: modelData.label
                                + (mainRoot.controller
                                   && mainRoot.controller.typeCount(modelData.value) > 0
                                   ? " " + mainRoot.controller.typeCount(modelData.value) : "")
                            color: typeTab.selected
                                ? mainRoot.theme.accentText : mainRoot.theme.textSecondary
                            font.pixelSize: 11
                            font.bold: typeTab.selected
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }

                        HoverHandler {
                            id: typeTabHover
                            cursorShape: Qt.PointingHandCursor
                        }
                    }
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.controller
                        && mainRoot.controller.episodes.length > 0
                        && mainRoot.controller.episodesLoading
                    text: "更新中…"
                    color: mainRoot.theme.textMuted
                    font.pixelSize: 11
                }
            }

            Item {
                width: parent.width
                height: mainRoot.controller && mainRoot.controller.showEpisodeSkeleton
                    ? epSkeleton.implicitHeight : episodeFlow.implicitHeight

                Flow {
                    id: episodeFlow
                    width: mainRoot.controller ? mainRoot.controller.gridWidth : parent.width
                    spacing: mainRoot.theme.gapSm
                    visible: mainRoot.controller
                        && !mainRoot.controller.showEpisodeSkeleton

                    Repeater {
                        model: mainRoot.controller ? mainRoot.controller.shownEpisodes : []

                        delegate: EpisodeTile {
                            required property var modelData

                            width: mainRoot.controller
                                ? mainRoot.controller.tileWidth : 0
                            compact: mainRoot.controller
                                ? !mainRoot.controller.episodeThumbsActive : true
                            item: modelData
                            theme: mainRoot.theme
                            unaired: mainRoot.controller
                                ? mainRoot.controller.isUnaired(modelData) : false
                            watched: mainRoot.controller
                                && mainRoot.controller.episodeStates[modelData.id] === 2
                            current: mainRoot.controller
                                && mainRoot.controller.resumeEpisodeId > 0
                                && mainRoot.controller.resumeEpisodeId === modelData.id
                            progress: mainRoot.controller && mainRoot.controller.resumeItem
                                ? mainRoot.controller.resumeItem.progress || 0 : 0
                            markable: mainRoot.controller
                                ? mainRoot.controller.canMarkEpisodes : false
                            pending: mainRoot.controller
                                && mainRoot.controller.bangumi.episodeStatePendingId
                                    === modelData.id
                            locked: mainRoot.controller
                                && (mainRoot.controller.bangumi.episodeStatePendingId !== 0
                                    || mainRoot.controller.bangumi.episodeBatchPending)
                            onActivated: function (item) {
                                if (mainRoot.controller)
                                    mainRoot.controller.openEpisode(item)
                            }
                            onWatchedToggled: function (item, watched) {
                                if (mainRoot.controller)
                                    mainRoot.controller.toggleWatched(item, watched)
                            }
                            onMenuRequested: function (item, anchor) {
                                if (mainRoot.controller)
                                    mainRoot.controller.openTileMenu(item, anchor)
                            }
                        }
                    }
                }

                Flow {
                    id: epSkeleton
                    width: mainRoot.controller ? mainRoot.controller.gridWidth : parent.width
                    spacing: mainRoot.theme.gapSm
                    visible: mainRoot.controller
                        && mainRoot.controller.showEpisodeSkeleton

                    Repeater {
                        model: mainRoot.controller
                            ? Math.max(1, mainRoot.controller.gridColumns * 2) : 4

                        delegate: EpisodeSkeletonTile {
                            theme: mainRoot.theme
                            tileWidth: mainRoot.controller
                                ? mainRoot.controller.tileWidth : 0
                            compact: mainRoot.controller
                                ? !mainRoot.controller.episodeThumbsActive : true
                        }
                    }

                    SequentialAnimation on opacity {
                        running: epSkeleton.visible
                        loops: Animation.Infinite

                        NumberAnimation {
                            from: 1
                            to: 0.55
                            duration: 900
                            easing.type: Easing.InOutSine
                        }

                        NumberAnimation {
                            from: 0.55
                            to: 1
                            duration: 900
                            easing.type: Easing.InOutSine
                        }
                    }
                }
            }

            Item {
                width: parent.width
                height: 150
                visible: mainRoot.controller
                    && mainRoot.controller.shownEpisodes.length === 0
                    && !mainRoot.controller.showEpisodeSkeleton
                    && (!mainRoot.controller.episodesLoading
                        || mainRoot.controller.episodes.length > 0)

                StatusView {
                    anchors.fill: parent
                    theme: mainRoot.theme
                    title: "这个分类还没有剧集"
                    detail: "换一个剧集分类看看，或稍后刷新。"
                }
            }

            RowLayout {
                width: parent.width
                visible: mainRoot.controller
                    && mainRoot.controller.bangumi.episodesHasMore === true
                    && !mainRoot.controller.episodesLoading

                Item { Layout.fillWidth: true }

                KFlatButton {
                    text: "加载更多剧集"
                    theme: mainRoot.theme
                    variant: "outline"
                    enabled: mainRoot.controller
                        && !mainRoot.controller.bangumi.busy
                    onClicked: if (mainRoot.controller) {
                        mainRoot.controller.bangumi.loadEpisodes(
                            mainRoot.controller.subjectId,
                            mainRoot.controller.bangumi.episodesOffset)
                    }
                }
            }
        }

        // —— 角色（圆形头像横排） ——
        Column {
            width: parent.width
            spacing: 10
            visible: mainRoot.hasCharacters || mainRoot.showCharactersSkeleton

            Item {
                width: parent.width
                height: 22

                Rectangle {
                    id: charactersBar
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasCharacters
                    width: 3
                    height: 14
                    radius: 2
                    color: mainRoot.theme.accent
                }

                Text {
                    anchors.left: charactersBar.right
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasCharacters
                    text: "角色"
                    color: mainRoot.theme.textPrimary
                    font.pixelSize: 14
                    font.bold: true
                }

                Text {
                    anchors.left: charactersBar.right
                    anchors.leftMargin: 52
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasCharacters
                    text: "共 " + mainRoot.characterTotal + " 位"
                    color: mainRoot.theme.textMuted
                    font.pixelSize: 10
                }

                Text {
                    id: allCharactersLink
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasCharacters
                        && mainRoot.controller.characters.length > mainRoot.visibleCharacters.length
                    text: "更多角色 →"
                    color: mainRoot.theme.accentText
                    font.pixelSize: 11

                    MouseArea {
                        anchors.fill: parent
                        anchors.margins: -4
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: if (mainRoot.controller)
                            mainRoot.controller.openAllCharacters()
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.showCharactersSkeleton
                    width: 42
                    height: 14
                    radius: 5
                    color: mainRoot.bar(0.18)
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: mainRoot.theme.divider
            }

            Row {
                id: characterRow
                width: parent.width
                height: 94
                spacing: mainRoot.characterSpacing
                visible: mainRoot.hasCharacters

                Repeater {
                    model: mainRoot.visibleCharacters

                    delegate: Item {
                        required property var modelData

                        width: mainRoot.characterItemWidth
                        height: characterRow.height

                            Column {
                                width: parent.width
                                anchors.horizontalCenter: parent.horizontalCenter
                                spacing: 4

                                Item {
                                    width: 58
                                    height: 58
                                    anchors.horizontalCenter: parent.horizontalCenter

                                    RoundedImage {
                                        id: characterImage
                                        anchors.fill: parent
                                        source: modelData.avatar || ""
                                        radius: width / 2
                                        borderWidth: 1
                                        borderColor: mainRoot.theme.hairline
                                        backgroundColor: mainRoot.theme.surfaceRaised
                                        fillMode: Image.PreserveAspectCrop
                                        verticalAlignment: Image.Top
                                        asynchronous: true
                                        cache: true
                                        sourceSize: Qt.size(116, 282)
                                    }

                                    Text {
                                        anchors.centerIn: parent
                                        visible: characterImage.status !== Image.Ready
                                        text: mainRoot.characterName(modelData).charAt(0) || "?"
                                        color: mainRoot.theme.textMuted
                                        font.pixelSize: 20
                                        font.bold: true
                                    }
                                }

                                Text {
                                    width: parent.width
                                    text: mainRoot.characterName(modelData)
                                    color: mainRoot.theme.textPrimary
                                    font.pixelSize: 11
                                    font.bold: true
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }

                                Text {
                                    width: parent.width
                                    visible: text.length > 0
                                    text: mainRoot.characterCasts(modelData)
                                    color: mainRoot.theme.textMuted
                                    font.pixelSize: 10
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }
                            }
                        }
                    }
                }

            Row {
                id: characterSkeletonRow
                width: parent.width
                height: 94
                spacing: 20
                visible: mainRoot.showCharactersSkeleton

                Repeater {
                    model: 6

                    delegate: Column {
                        width: 72
                        spacing: 5

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 58
                            height: 58
                            radius: 29
                            color: mainRoot.bar(0.09)
                        }

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 48
                            height: 10
                            radius: 4
                            color: mainRoot.bar(0.12)
                        }

                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 38
                            height: 8
                            radius: 4
                            color: mainRoot.bar(0.07)
                        }
                    }
                }

                SequentialAnimation on opacity {
                    running: characterSkeletonRow.visible
                    loops: Animation.Infinite

                    NumberAnimation {
                        from: 1
                        to: 0.55
                        duration: 900
                        easing.type: Easing.InOutSine
                    }

                    NumberAnimation {
                        from: 0.55
                        to: 1
                        duration: 900
                        easing.type: Easing.InOutSine
                    }
                }
            }
        }

        // —— 关联与推荐（合并为一个横向封面架） ——
        Column {
            width: parent.width
            spacing: 10
            visible: mainRoot.hasRelated || mainRoot.showRelatedSkeleton

            Item {
                width: parent.width
                height: 22

                Rectangle {
                    id: relatedBar
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasRelated
                    width: 3
                    height: 14
                    radius: 2
                    color: mainRoot.theme.accent
                }

                Text {
                    anchors.left: relatedBar.right
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasRelated
                    text: "关联与推荐"
                    color: mainRoot.theme.textPrimary
                    font.pixelSize: 14
                    font.bold: true
                }

                Text {
                    anchors.left: relatedBar.right
                    anchors.leftMargin: 94
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.hasRelated
                    text: "关联作品 · 相似推荐"
                    color: mainRoot.theme.textMuted
                    font.pixelSize: 10
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: mainRoot.showRelatedSkeleton
                    width: 74
                    height: 14
                    radius: 5
                    color: mainRoot.bar(0.18)
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: mainRoot.theme.divider
            }

            Flickable {
                id: shelfFlick
                width: parent.width
                height: 190
                contentWidth: shelfRow.width
                contentHeight: height
                clip: true
                flickableDirection: Flickable.HorizontalFlick
                boundsBehavior: Flickable.StopAtBounds
                visible: mainRoot.hasRelated
                ScrollBar.horizontal: KScrollBar {
                    theme: mainRoot.theme
                    orientation: Qt.Horizontal
                    height: 6
                }

                Row {
                    id: shelfRow
                    height: shelfFlick.height
                    spacing: 12

                    Repeater {
                        model: mainRoot.controller
                            ? mainRoot.controller.relations : []

                        delegate: ShelfCard {
                            item: modelData
                            badge: modelData.relation && modelData.relation.length > 0
                                ? modelData.relation : "关联"
                            rec: false
                            simText: ""
                            metaText: mainRoot.relatedMeta(modelData)
                            theme: mainRoot.theme
                            controller: mainRoot.controller
                        }
                    }

                    Repeater {
                        model: mainRoot.controller
                            ? mainRoot.controller.recs : []

                        delegate: ShelfCard {
                            item: modelData
                            badge: "推荐"
                            rec: true
                            simText: modelData.sim > 0 ? modelData.sim + "% 相似" : ""
                            metaText: mainRoot.relatedMeta(modelData)
                            theme: mainRoot.theme
                            controller: mainRoot.controller
                        }
                    }
                }
            }

            Row {
                id: relatedSkeletonRow
                width: parent.width
                height: 190
                spacing: 12
                visible: mainRoot.showRelatedSkeleton

                Repeater {
                    model: 5

                    delegate: Column {
                        width: 104
                        spacing: 5

                        Rectangle {
                            width: 104
                            height: 147
                            radius: 7
                            color: mainRoot.bar(0.08)
                            border.width: 1
                            border.color: mainRoot.bar(0.10)
                        }

                        Rectangle {
                            width: 82
                            height: 11
                            radius: 4
                            color: mainRoot.bar(0.12)
                        }

                        Rectangle {
                            width: 60
                            height: 9
                            radius: 4
                            color: mainRoot.bar(0.07)
                        }
                    }
                }

                SequentialAnimation on opacity {
                    running: relatedSkeletonRow.visible
                    loops: Animation.Infinite

                    NumberAnimation {
                        from: 1
                        to: 0.55
                        duration: 900
                        easing.type: Easing.InOutSine
                    }

                    NumberAnimation {
                        from: 0.55
                        to: 1
                        duration: 900
                        easing.type: Easing.InOutSine
                    }
                }
            }
        }
    }

    component ShelfCard: Item {
        id: shelfCard

        property var item: ({})
        property string badge: ""
        property bool rec: false
        property string simText: ""
        property string metaText: ""
        property var theme
        property var controller

        width: 104
        height: shelfColumn.implicitHeight

        HoverHandler {
            id: shelfHover
            cursorShape: Qt.PointingHandCursor
        }

        MouseArea {
            anchors.fill: parent
            hoverEnabled: true
            onClicked: {
                if (shelfCard.controller && shelfCard.item
                        && shelfCard.item.id > 0)
                    shelfCard.controller.requestOpenSubject(shelfCard.item.id)
            }
        }

        Column {
            id: shelfColumn
            width: parent.width
            spacing: 2

            Item {
                width: 104
                height: 147

                RoundedImage {
                    id: shelfImage
                    anchors.fill: parent
                    source: shelfCard.item.cover || ""
                    radius: 7
                    borderWidth: 1
                    borderColor: shelfCard.theme.hairline
                    backgroundColor: shelfCard.theme.shelfCoverBg
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: true
                    blur: shelfCard.theme.nsfwBlur && shelfCard.item.nsfw === true
                    sourceSize: Qt.size(208, 294)
                }

                Text {
                    anchors.centerIn: parent
                    visible: shelfImage.status !== Image.Ready
                    text: (shelfCard.item.title || "?").charAt(0)
                    color: shelfCard.theme.textMuted
                    font.pixelSize: 24
                    font.bold: true
                }

                Rectangle {
                    anchors.fill: parent
                    radius: 7
                    visible: shelfHover.hovered
                    color: "transparent"
                    border.width: 1
                    border.color: shelfCard.theme.accent
                }

                Rectangle {
                    visible: shelfCard.badge.length > 0
                    anchors.top: parent.top
                    anchors.left: parent.left
                    anchors.topMargin: 6
                    anchors.leftMargin: 6
                    height: 18
                    width: badgeText.implicitWidth + 12
                    radius: 9
                    color: shelfCard.rec
                        ? shelfCard.theme.badgeRecBg : shelfCard.theme.badgeOverlay
                    border.width: shelfCard.rec ? 1 : 0
                    border.color: shelfCard.theme.accentSoftBorder

                    Text {
                        id: badgeText
                        anchors.centerIn: parent
                        text: shelfCard.badge
                        color: shelfCard.rec
                            ? shelfCard.theme.badgeRecText : shelfCard.theme.badgeText
                        font.pixelSize: 9
                        font.bold: true
                    }
                }

                Rectangle {
                    visible: shelfCard.rec && shelfCard.simText.length > 0
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.topMargin: 6
                    anchors.rightMargin: 6
                    height: 18
                    width: simTextLabel.implicitWidth + 12
                    radius: 9
                    color: shelfCard.theme.badgeOverlaySoft

                    Text {
                        id: simTextLabel
                        anchors.centerIn: parent
                        text: shelfCard.simText
                        color: shelfCard.theme.badgeText
                        font.pixelSize: 9
                    }
                }
            }

            Text {
                width: parent.width
                text: shelfCard.item.title || shelfCard.item.name_cn
                    || shelfCard.item.name || ""
                color: shelfCard.theme.textPrimary
                font.pixelSize: 11
                font.bold: true
                elide: Text.ElideRight
            }

            Text {
                width: parent.width
                text: shelfCard.metaText
                color: shelfCard.theme.textMuted
                font.pixelSize: 10
                elide: Text.ElideRight
            }
        }
    }
}

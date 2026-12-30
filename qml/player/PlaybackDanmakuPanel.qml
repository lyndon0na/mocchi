import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

// 弹幕设置面板：开关 / 已加载计数 / 来源按钮与标题搜索 / 偏移 / 样式 / 按集手动匹配。
Rectangle {
    id: panel

    property var danmaku: null
    property var theme: null
    property bool open: false
    property real popupBottom: 0
    property real rightInset: 0

    signal closeRequested()
    signal titlePickerRequested()

    readonly property color textColor: theme ? theme.mediaText : "white"
    readonly property color mutedColor: theme ? theme.mediaTextMuted : "#B0B0B0"
    readonly property color dangerColor: theme ? theme.chromeDanger : "#FF8080"
    readonly property color surfaceColor: theme ? theme.mediaSurface : "#202020"
    readonly property color borderColor: theme ? theme.mediaBorder : "#404040"
    readonly property color accentColor: theme ? theme.accent : "#4C8DFF"
    readonly property color accentText: theme ? theme.accentForeground : "black"
    readonly property int captionSize: theme ? theme.fontCaption : 11
    readonly property int metaSize: theme ? theme.fontMeta : 12
    readonly property int sectionSize: theme ? theme.fontSection : 14
    readonly property int gapSm: theme ? theme.gapSm : 8
    readonly property int gapMd: theme ? theme.gapMd : 12
    readonly property int gapLg: theme ? theme.gapLg : 16
    readonly property int gapXs: theme ? theme.gapXs : 4
    readonly property string titleMatchLabel: danmaku ? (danmaku.titleMatchLabel || "") : ""
    readonly property int loadedCommentCount: danmaku ? Math.max(0, danmaku.commentCount || 0) : 0
    readonly property bool hasLoadedComments: loadedCommentCount > 0
    readonly property bool toggleAvailable: hasLoadedComments
        || (danmaku !== null && !!danmaku.loading)
    readonly property string inlineStatus: {
        if (hasLoadedComments)
            return qsTr("已加载 %1 条弹幕").arg(loadedCommentCount)
        if (danmaku && danmaku.loading)
            return qsTr("匹配中…")
        return ""
    }

    anchors.right: parent.right
    anchors.rightMargin: gapLg + rightInset
    y: popupBottom - height
    width: 320
    height: Math.min(body.implicitHeight + gapLg * 2,
                     Math.max(180, parent.height - 140))
    radius: theme ? theme.mediaRadius : 10
    color: surfaceColor
    border.width: 1
    border.color: borderColor
    opacity: open ? 1 : 0
    visible: opacity > 0
    Behavior on opacity { NumberAnimation { duration: theme ? theme.motionFast : 120 } }

    onOpenChanged: {
        if (open)
            syncFields()
    }

    Component.onCompleted: syncFields()

    function syncFields() {
        if (!danmaku)
            return
        blockedField.text = danmaku.blockedWords || ""
        manualField.text = danmaku.manualRef || ""
    }

    Connections {
        target: panel.danmaku
        function onBlockedWordsChanged() {
            if (!blockedField.activeFocus)
                blockedField.text = panel.danmaku.blockedWords || ""
        }
        function onManualRefChanged() {
            if (!manualField.activeFocus)
                manualField.text = panel.danmaku.manualRef || ""
        }
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton
    }

    Flickable {
        id: flick

        anchors.fill: parent
        anchors.margins: gapLg
        contentHeight: body.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        ColumnLayout {
            id: body

            width: flick.width
            spacing: gapMd

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("弹幕")
                    color: textColor
                    font.pixelSize: sectionSize
                    font.weight: Font.Medium
                }

                PlayerIconButton {
                    theme: panel.theme
                    iconName: "refresh"
                    iconSize: 15
                    iconOpacity: 0.85
                    enabled: panel.danmaku !== null && panel.danmaku.enabled
                    implicitWidth: 26
                    implicitHeight: 26
                    Accessible.name: qsTr("刷新弹幕")
                    onClicked: if (panel.danmaku) panel.danmaku.reload()
                }

                PlayerIconButton {
                    theme: panel.theme
                    iconName: "x"
                    iconSize: 14
                    iconOpacity: 0.85
                    implicitWidth: 26
                    implicitHeight: 26
                    Accessible.name: qsTr("关闭弹幕设置")
                    onClicked: panel.closeRequested()
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.alignment: Qt.AlignVCenter
                    text: qsTr("显示弹幕")
                    color: textColor
                    font.pixelSize: metaSize
                }

                Label {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    visible: text.length > 0
                    text: panel.inlineStatus
                    color: mutedColor
                    font.pixelSize: captionSize
                    elide: Text.ElideRight
                }

                Rectangle {
                    id: toggle

                    readonly property bool checked: panel.danmaku ? panel.danmaku.enabled : false
                    readonly property bool available: panel.toggleAvailable

                    implicitWidth: 40
                    implicitHeight: 22
                    radius: height / 2
                    color: checked ? accentColor : (theme ? theme.switchTrack : "#505050")
                    opacity: checked && !available ? 0.42 : 1

                    Behavior on color { ColorAnimation { duration: theme ? theme.motionFast : 120 } }
                    Behavior on opacity { NumberAnimation { duration: theme ? theme.motionFast : 120 } }

                    Rectangle {
                        width: 16
                        height: 16
                        radius: height / 2
                        y: (parent.height - height) / 2
                        x: toggle.checked ? parent.width - width - 3 : 3
                        color: toggle.checked ? accentText : (theme ? theme.switchKnob : "white")
                        Behavior on x { NumberAnimation { duration: theme ? theme.motionSelection : 140; easing.type: Easing.OutCubic } }
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: if (panel.danmaku) panel.danmaku.setEnabled(!panel.danmaku.enabled)
                    }

                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("显示弹幕")
                }
            }

            Label {
                Layout.fillWidth: true
                visible: text.length > 0
                text: panel.danmaku ? (panel.danmaku.error || "") : ""
                color: dangerColor
                font.pixelSize: captionSize
                wrapMode: Text.WordWrap
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: gapSm

                RowLayout {
                    Layout.fillWidth: true
                    spacing: gapSm

                    Label {
                        Layout.alignment: Qt.AlignVCenter
                        text: qsTr("来源")
                        color: mutedColor
                        font.pixelSize: metaSize
                    }

                    Item { Layout.fillWidth: true }

                    PlayerIconButton {
                        id: titleSearchButton
                        objectName: "titleSearchButton"

                        readonly property bool hasSelection: panel.titleMatchLabel.length > 0

                        theme: panel.theme
                        iconName: "search"
                        iconSize: 16
                        iconOpacity: 0.85
                        selected: hasSelection
                        iconColor: hasSelection ? accentColor : (theme ? theme.mediaText : "white")
                        implicitWidth: 30
                        implicitHeight: 30
                        Layout.alignment: Qt.AlignVCenter
                        Accessible.name: hasSelection ? qsTr("更换手动标题") : qsTr("手动选择标题")
                        onClicked: panel.titlePickerRequested()
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: gapSm

                    Rectangle {
                        id: bilibiliSourceButton

                        readonly property bool selected: panel.danmaku
                            ? !!panel.danmaku.bilibiliEnabled : true
                        readonly property int commentCount: panel.danmaku
                            ? Math.max(0, panel.danmaku.bilibiliCount || 0) : 0
                        readonly property bool active: selected && commentCount > 0
                        readonly property bool hovered: bilibiliSourceHover.hovered

                        Layout.alignment: Qt.AlignVCenter
                        implicitWidth: bilibiliSourceLabel.implicitWidth + 22
                        implicitHeight: 28
                        radius: theme ? theme.radiusSmall : 4
                        color: active
                            ? (theme ? theme.mediaSelected : "#335588")
                            : (hovered ? (theme ? theme.mediaHover : "#333333") : "transparent")
                        border.width: 1
                        border.color: active ? accentColor : borderColor

                        Label {
                            id: bilibiliSourceLabel
                            anchors.centerIn: parent
                            text: "Bilibili"
                            color: bilibiliSourceButton.selected ? textColor : mutedColor
                            font.pixelSize: metaSize
                        }

                        Rectangle {
                            id: bilibiliCountBadge

                            readonly property bool active: bilibiliSourceButton.active

                            visible: panel.danmaku !== null
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.rightMargin: -4
                            anchors.topMargin: -7
                            implicitWidth: Math.max(16, bilibiliCountLabel.implicitWidth + 8)
                            height: 15
                            radius: width / 2
                            color: active
                                ? accentColor
                                : (theme ? theme.mediaSelected : "#303030")
                            border.width: 1
                            border.color: active ? surfaceColor : borderColor

                            Label {
                                id: bilibiliCountLabel
                                anchors.centerIn: parent
                                text: String(bilibiliSourceButton.commentCount)
                                color: bilibiliCountBadge.active ? accentText : mutedColor
                                font.pixelSize: Math.max(9, captionSize - 2)
                                font.weight: bilibiliCountBadge.active ? Font.DemiBold : Font.Normal
                            }
                        }

                        HoverHandler { id: bilibiliSourceHover }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: if (panel.danmaku)
                                panel.danmaku.setBilibiliEnabled(!bilibiliSourceButton.selected)
                        }

                        Accessible.role: Accessible.Button
                        Accessible.checkable: true
                        Accessible.checked: bilibiliSourceButton.selected
                        Accessible.name: qsTr("Bilibili 弹幕，%1 条").arg(
                            bilibiliSourceButton.commentCount)
                    }

                    Rectangle {
                        id: bahamutSourceButton

                        readonly property bool selected: panel.danmaku
                            ? !!panel.danmaku.bahamutEnabled : true
                        readonly property int commentCount: panel.danmaku
                            ? Math.max(0, panel.danmaku.bahamutCount || 0) : 0
                        readonly property bool active: selected && commentCount > 0
                        readonly property bool hovered: bahamutSourceHover.hovered

                        Layout.alignment: Qt.AlignVCenter
                        implicitWidth: bahamutSourceLabel.implicitWidth + 22
                        implicitHeight: 28
                        radius: theme ? theme.radiusSmall : 4
                        color: active
                            ? (theme ? theme.mediaSelected : "#335588")
                            : (hovered ? (theme ? theme.mediaHover : "#333333") : "transparent")
                        border.width: 1
                        border.color: active ? accentColor : borderColor

                        Label {
                            id: bahamutSourceLabel
                            anchors.centerIn: parent
                            text: qsTr("巴哈姆特動畫瘋")
                            color: bahamutSourceButton.selected ? textColor : mutedColor
                            font.pixelSize: metaSize
                        }

                        Rectangle {
                            id: bahamutCountBadge

                            readonly property bool active: bahamutSourceButton.active

                            visible: panel.danmaku !== null
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.rightMargin: -4
                            anchors.topMargin: -7
                            implicitWidth: Math.max(16, bahamutCountLabel.implicitWidth + 8)
                            height: 15
                            radius: width / 2
                            color: active
                                ? accentColor
                                : (theme ? theme.mediaSelected : "#303030")
                            border.width: 1
                            border.color: active ? surfaceColor : borderColor

                            Label {
                                id: bahamutCountLabel
                                anchors.centerIn: parent
                                text: String(bahamutSourceButton.commentCount)
                                color: bahamutCountBadge.active ? accentText : mutedColor
                                font.pixelSize: Math.max(9, captionSize - 2)
                                font.weight: bahamutCountBadge.active ? Font.DemiBold : Font.Normal
                            }
                        }

                        HoverHandler { id: bahamutSourceHover }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: if (panel.danmaku)
                                panel.danmaku.setBahamutEnabled(!bahamutSourceButton.selected)
                        }

                        Accessible.role: Accessible.Button
                        Accessible.checkable: true
                        Accessible.checked: bahamutSourceButton.selected
                        Accessible.name: qsTr("巴哈姆特動畫瘋弹幕，%1 条").arg(
                            bahamutSourceButton.commentCount)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("时间偏移")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.danmaku ? Math.round(panel.danmaku.offsetMs / 1000) : 0
                    from: -60
                    to: 60
                    suffix: qsTr(" 秒")
                    accessibleName: qsTr("弹幕时间偏移")
                    onValueEdited: function (value) {
                        if (panel.danmaku)
                            panel.danmaku.setOffsetMs(value * 1000)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("字号")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.danmaku ? panel.danmaku.fontSize : 34
                    from: 16
                    to: 64
                    accessibleName: qsTr("弹幕字号")
                    onValueEdited: function (value) {
                        if (panel.danmaku)
                            panel.danmaku.setFontSize(value)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("不透明度")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.danmaku ? panel.danmaku.opacity : 90
                    from: 10
                    to: 100
                    suffix: "%"
                    accessibleName: qsTr("弹幕不透明度")
                    onValueEdited: function (value) {
                        if (panel.danmaku)
                            panel.danmaku.setOpacity(value)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("滚动区域")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.danmaku ? panel.danmaku.areaPercent : 40
                    from: 10
                    to: 100
                    suffix: "%"
                    accessibleName: qsTr("弹幕滚动区域")
                    onValueEdited: function (value) {
                        if (panel.danmaku)
                            panel.danmaku.setAreaPercent(value)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: gapSm

                Label {
                    Layout.fillWidth: true
                    text: qsTr("滚动时长")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                PlayerStepper {
                    theme: panel.theme
                    value: panel.danmaku ? panel.danmaku.scrollSeconds : 8
                    from: 3
                    to: 20
                    suffix: qsTr(" 秒")
                    accessibleName: qsTr("弹幕滚动时长")
                    onValueEdited: function (value) {
                        if (panel.danmaku)
                            panel.danmaku.setScrollSeconds(value)
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: gapXs

                Label {
                    text: qsTr("屏蔽词")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                TextField {
                    id: blockedField

                    Layout.fillWidth: true
                    implicitHeight: 32
                    leftPadding: 10
                    rightPadding: 10
                    topPadding: 0
                    bottomPadding: 0
                    verticalAlignment: TextInput.AlignVCenter
                    color: textColor
                    placeholderText: qsTr("逗号分隔，例如：剧透, 广告")
                    placeholderTextColor: mutedColor
                    selectByMouse: true
                    font.pixelSize: metaSize
                    onEditingFinished: if (panel.danmaku) panel.danmaku.setBlockedWords(text)
                    background: Rectangle {
                        radius: theme ? theme.radiusSmall : 4
                        color: theme ? theme.mediaHover : "#303030"
                        border.width: 1
                        border.color: blockedField.activeFocus ? accentColor : borderColor
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: gapXs

                Label {
                    text: qsTr("手动匹配（按集）")
                    color: mutedColor
                    font.pixelSize: metaSize
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    TextField {
                        id: manualField

                        Layout.fillWidth: true
                        implicitHeight: 32
                        leftPadding: 10
                        rightPadding: 10
                        topPadding: 0
                        bottomPadding: 0
                        verticalAlignment: TextInput.AlignVCenter
                        color: textColor
                        placeholderText: "ss46089 / md21087073 / baha:35242"
                        placeholderTextColor: mutedColor
                        selectByMouse: true
                        font.pixelSize: metaSize
                        onAccepted: if (panel.danmaku) panel.danmaku.setManualRef(text)
                        background: Rectangle {
                            radius: theme ? theme.radiusSmall : 4
                            color: theme ? theme.mediaHover : "#303030"
                            border.width: 1
                            border.color: manualField.activeFocus ? accentColor : borderColor
                        }
                    }

                    PlayerIconButton {
                        theme: panel.theme
                        iconName: "check"
                        iconSize: 15
                        iconOpacity: 0.9
                        implicitWidth: 30
                        implicitHeight: 30
                        Accessible.name: qsTr("应用手动匹配")
                        onClicked: if (panel.danmaku) panel.danmaku.setManualRef(manualField.text)
                    }
                }

                Label {
                    Layout.fillWidth: true
                    text: qsTr("按集指定，只作用于对应来源：B 站填 ss 号、md 号或番剧链接；巴哈填 baha:视频 sn 或 animeVideo.php 链接。留空恢复该来源自动匹配。")
                    color: mutedColor
                    font.pixelSize: captionSize
                    wrapMode: Text.WordWrap
                }
            }

            Label {
                Layout.fillWidth: true
                text: qsTr("弹幕来自公开接口：Bilibili / 巴哈姆特動畫瘋")
                color: mutedColor
                font.pixelSize: captionSize
                wrapMode: Text.WordWrap
            }
        }
    }
}

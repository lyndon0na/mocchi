import QtQuick
import QtQuick.Controls

// 音轨 / 字幕轨菜单；每次打开现读后端轨道列表。
PlaybackPopover {
    id: menu

    property var backend: null
    property string kind: "audio"
    property var rows: []
    property bool closeSelected: false

    signal trackSelected(string kind, int id, string label)
    signal styleRequested()
    signal loadSubtitleRequested()

    readonly property bool isSub: kind === "sub"
    readonly property int rowHeight: 34
    readonly property int dividerHeight: isSub ? 9 : 0
    readonly property int loadRowHeight: isSub ? rowHeight : 0
    readonly property int styleRowHeight: isSub ? rowHeight : 0
    readonly property bool hasCloseRow: isSub && rows.length > 0
                                      && rows[0].empty !== true

    popupWidth: 260

    function openAt(anchor) {
        rebuild()
        bodyHeight = (hasCloseRow ? rowHeight : 0) + rows.length * rowHeight
                   + dividerHeight + loadRowHeight + styleRowHeight
        openAbove(anchor)
        Qt.callLater(function () { menu.ensureRowVisible(menu.selectedRowIndex(), menu.rowHeight) })
    }

    function selectedRowIndex() {
        for (var i = 0; i < menu.rows.length; ++i) {
            if (menu.rows[i].selected === true)
                return i
        }
        return 0
    }

    function rebuild() {
        var list = []
        var tracks = []
        try {
            tracks = JSON.parse(menu.backend ? menu.backend.tracksJson() : "[]")
        } catch (error) {
            tracks = []
        }
        var anySelected = false
        for (var i = 0; i < tracks.length; ++i) {
            if (tracks[i].kind !== menu.kind)
                continue
            list.push({
                "id": tracks[i].id,
                "label": tracks[i].label,
                "selected": tracks[i].selected === true,
                "empty": false
            })
            if (tracks[i].selected)
                anySelected = true
        }
        if (list.length === 0) {
            list.push({
                "id": -2,
                "label": menu.isSub
                    ? qsTr("此视频没有字幕轨道")
                    : (menu.kind === "video"
                        ? qsTr("此视频没有可切换画质") : qsTr("此视频没有音轨")),
                "selected": false,
                "empty": true
            })
        }
        menu.rows = list
        menu.closeSelected = menu.isSub && list[0].empty !== true && !anySelected
    }

    headerItems: PlaybackPopoverRow {
        width: parent.width
        theme: menu.theme
        visible: menu.hasCloseRow
        text: qsTr("关闭字幕")
        selected: menu.closeSelected
        onClicked: {
            menu.trackSelected("sub", -1, qsTr("关闭字幕"))
            menu.close()
        }
    }

    Repeater {
        model: menu.rows

        delegate: PlaybackPopoverRow {
            required property var modelData

            width: parent.width
            theme: menu.theme
            text: modelData.label
            selected: modelData.selected === true
            interactive: modelData.empty !== true
            onClicked: {
                menu.trackSelected(menu.kind, modelData.id, modelData.label)
                menu.close()
            }
        }
    }

    footerItems: Item {
        width: parent.width
        height: visible ? menu.dividerHeight + menu.loadRowHeight + menu.styleRowHeight : 0
        visible: menu.isSub

        Rectangle {
            anchors.top: parent.top
            anchors.topMargin: 4
            anchors.horizontalCenter: parent.horizontalCenter
            width: parent.width - 16
            height: 1
            color: menu.theme
                ? Qt.rgba(menu.theme.mediaText.r, menu.theme.mediaText.g,
                          menu.theme.mediaText.b, 0.12)
                : "transparent"
        }

        PlaybackPopoverRow {
            anchors.top: parent.top
            anchors.topMargin: menu.dividerHeight
            width: parent.width
            theme: menu.theme
            text: qsTr("载入字幕…")
            onClicked: menu.loadSubtitleRequested()
        }

        PlaybackPopoverRow {
            anchors.top: parent.top
            anchors.topMargin: menu.dividerHeight + menu.loadRowHeight
            width: parent.width
            theme: menu.theme
            text: qsTr("字幕样式…")
            trailingIcon: "chevron-right"
            onClicked: menu.styleRequested()
        }
    }
}

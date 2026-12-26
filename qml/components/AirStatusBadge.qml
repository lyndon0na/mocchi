import QtQuick

// 番剧放送状态角标。`status` 对应 Rust 侧 `air_status` 字段：
// finished / airing / upcoming；空串或未知值不显示。
// 调用方通过传入空 `status` 控制隐藏，不要在外层覆盖 visible。
Rectangle {
    id: badge

    property string status: ""
    property var theme

    readonly property string label: {
        if (status === "finished")
            return "已完结"
        if (status === "airing")
            return "放送中"
        if (status === "upcoming")
            return "未开播"
        return ""
    }

    visible: label.length > 0
    height: 20
    width: labelItem.implicitWidth + 16
    radius: 10
    color: Qt.rgba(theme.surfaceRaised.r, theme.surfaceRaised.g,
                   theme.surfaceRaised.b, 0.93)
    border.width: 1
    border.color: theme.hairline

    Text {
        id: labelItem
        anchors.centerIn: parent
        text: badge.label
        color: badge.status === "airing"
            ? badge.theme.success
            : (badge.status === "upcoming"
               ? badge.theme.accentText : badge.theme.textSecondary)
        font.pixelSize: 10
        font.bold: true
        textFormat: Text.PlainText
    }
}

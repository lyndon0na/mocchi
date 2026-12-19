import QtQuick
import QtQuick.Controls

// 可选胶囊按钮：分类、排序与模式选项统一用它，选中态用高亮底色 + 描边。
Button {
    id: tab

    property var theme
    property bool selected: false

    focusPolicy: Qt.NoFocus
    hoverEnabled: true
    implicitHeight: 32
    leftPadding: 14
    rightPadding: 14

    Accessible.role: Accessible.RadioButton
    Accessible.checkable: true
    Accessible.checked: selected

    background: Rectangle {
        radius: tab.theme ? tab.theme.radiusButton : 8
        color: tab.selected
            ? (tab.theme ? tab.theme.selected : tab.palette.highlight)
            : tab.hovered
              ? (tab.theme ? tab.theme.hover : "transparent")
              : "transparent"
        border.width: tab.selected ? 1 : 0
        border.color: tab.theme
            ? Qt.rgba(tab.theme.accent.r, tab.theme.accent.g, tab.theme.accent.b, 0.55)
            : "transparent"
    }

    contentItem: Text {
        text: tab.text
        color: tab.selected
            ? (tab.theme ? tab.theme.accentText : tab.palette.highlightedText)
            : (tab.theme ? tab.theme.textPrimary : tab.palette.buttonText)
        font.pixelSize: tab.theme ? tab.theme.fontBody : tab.font.pixelSize
        font.bold: tab.selected
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        opacity: tab.enabled ? 1.0 : 0.5
    }
}

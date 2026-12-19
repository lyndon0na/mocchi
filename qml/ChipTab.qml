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

    // 按加粗字宽预留固定尺寸，切换选中项时不因字重变化导致选项跳动。
    TextMetrics {
        id: boldMetrics
        font.pixelSize: tab.theme ? tab.theme.fontBody : tab.font.pixelSize
        font.bold: true
        text: tab.text
    }

    implicitWidth: boldMetrics.width + leftPadding + rightPadding

    Accessible.role: Accessible.RadioButton
    Accessible.checkable: true
    Accessible.checked: selected

    readonly property int motionDuration: theme ? theme.motionFast : 120

    // 选中胶囊由 ChipTabBar 统一绘制并滑动，这里只保留文字状态与悬停反馈。
    background: Rectangle {
        radius: tab.theme ? tab.theme.radiusButton : 8
        color: tab.hovered && !tab.selected
            ? (tab.theme ? tab.theme.hover : "transparent")
            : "transparent"

        Behavior on color {
            ColorAnimation { duration: tab.motionDuration }
        }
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

        Behavior on color {
            ColorAnimation { duration: tab.motionDuration }
        }
    }
}

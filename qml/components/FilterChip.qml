import QtQuick
import QtQuick.Controls

// 筛选面板里的独立胶囊选项：与 ChipTab 保持一致的字重与选中描边。
Button {
    id: chip

    property var theme
    property bool selected: false

    focusPolicy: Qt.NoFocus
    hoverEnabled: true
    implicitHeight: 28
    leftPadding: 10
    rightPadding: 10
    topPadding: 0
    bottomPadding: 0

    TextMetrics {
        id: boldMetrics
        font.pixelSize: chip.theme ? chip.theme.fontMeta : chip.font.pixelSize
        font.bold: true
        text: chip.text
    }

    implicitWidth: Math.ceil(boldMetrics.width) + leftPadding + rightPadding + 8

    Accessible.role: Accessible.RadioButton
    Accessible.checkable: true
    Accessible.checked: selected
    Accessible.name: text

    background: Rectangle {
        radius: chip.theme ? chip.theme.radiusButton : 8
        color: chip.selected
            ? (chip.theme ? chip.theme.selected : chip.palette.highlight)
            : chip.hovered
              ? (chip.theme ? chip.theme.hover : chip.palette.window)
              : (chip.theme ? chip.theme.chipSurface : chip.palette.button)
        border.width: chip.selected ? 1 : 0
        border.color: chip.theme
            ? Qt.rgba(chip.theme.accent.r, chip.theme.accent.g,
                      chip.theme.accent.b, 0.55)
            : "transparent"
        opacity: chip.enabled ? 1.0 : 0.55
    }

    contentItem: ElidedText {
        text: chip.text
        color: chip.selected
            ? (chip.theme ? chip.theme.accentText : chip.palette.highlightedText)
            : (chip.theme ? chip.theme.textPrimary : chip.palette.buttonText)
        font.pixelSize: chip.theme ? chip.theme.fontMeta : chip.font.pixelSize
        font.bold: chip.selected
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        opacity: chip.enabled ? 1.0 : 0.5
    }
}

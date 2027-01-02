import QtQuick
import QtQuick.Controls
import QtQuick.Templates as T

// 统一主题的下拉选择框：chipSurface 底、32px 高，弹出列表与排序菜单一致。
T.ComboBox {
    id: control

    property var theme

    implicitWidth: 140
    implicitHeight: 32
    font.pixelSize: theme ? theme.fontBody : 13
    focusPolicy: Qt.NoFocus
    hoverEnabled: true

    contentItem: ElidedText {
        text: control.displayText
        color: control.theme ? control.theme.textPrimary : control.palette.text
        font.pixelSize: control.font.pixelSize
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        leftPadding: 10
        rightPadding: 28
        opacity: control.enabled ? 1.0 : 0.5
    }

    indicator: Text {
        x: control.width - width - 10
        y: (control.height - height) / 2
        text: "▾"
        color: control.theme ? control.theme.textMuted : control.palette.mid
        font.pixelSize: control.theme ? control.theme.fontCaption : 11
        opacity: control.enabled ? 1.0 : 0.5
    }

    background: Rectangle {
        radius: control.theme ? control.theme.radiusButton : 8
        color: control.theme ? control.theme.chipSurface : control.palette.button
        border.width: 1
        border.color: control.popup.visible || control.activeFocus
            ? (control.theme
               ? Qt.rgba(control.theme.accent.r, control.theme.accent.g,
                         control.theme.accent.b, 0.55)
               : control.palette.highlight)
            : (control.theme ? control.theme.hairline : control.palette.mid)
        opacity: control.enabled ? 1.0 : 0.55

        Behavior on border.color {
            ColorAnimation {
                duration: control.theme ? control.theme.motionFast : 120
                easing.type: Easing.OutCubic
            }
        }
    }

    popup: Popup {
        y: control.height + 4
        width: control.width
        implicitHeight: contentItem.implicitHeight + topPadding + bottomPadding
        padding: 4
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent

        background: Rectangle {
            radius: control.theme ? control.theme.radiusCard : 10
            color: control.theme ? control.theme.surfaceRaised : control.palette.window
            border.width: 1
            border.color: control.theme ? control.theme.hairline : control.palette.mid
        }

        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: control.popup.visible ? control.delegateModel : null
            currentIndex: control.highlightedIndex
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar { theme: control.theme }
        }
    }

    delegate: ItemDelegate {
        id: option

        required property var model
        required property int index

        width: control.popup.availableWidth
        implicitHeight: 30
        hoverEnabled: true
        leftPadding: 8
        rightPadding: 8
        topPadding: 0
        bottomPadding: 0
        highlighted: control.highlightedIndex === option.index

        contentItem: ElidedText {
            text: control.textRole
                ? (option.model[control.textRole] !== undefined
                    ? option.model[control.textRole] : "")
                : option.model
            color: control.currentIndex === option.index
                ? (control.theme ? control.theme.accentText : control.palette.highlightedText)
                : (control.theme ? control.theme.textPrimary : control.palette.text)
            font.pixelSize: control.theme ? control.theme.fontBody : control.font.pixelSize
            font.bold: control.currentIndex === option.index
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight

            Behavior on color {
                ColorAnimation {
                    duration: control.theme ? control.theme.motionFast : 120
                    easing.type: Easing.OutCubic
                }
            }
        }

        background: Rectangle {
            radius: control.theme ? control.theme.radiusControl : 4
            color: control.currentIndex === option.index
                ? (control.theme ? control.theme.selected : control.palette.highlight)
                : option.hovered
                  ? (control.theme ? control.theme.hover : control.palette.window)
                  : "transparent"

            Behavior on color {
                ColorAnimation {
                    duration: control.theme ? control.theme.motionFast : 120
                    easing.type: Easing.OutCubic
                }
            }
        }
    }
}

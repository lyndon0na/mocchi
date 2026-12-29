import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var backend
    property var theme

    implicitHeight: layout.implicitHeight

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 9

        ScrollView {
            id: blacklistScroll
            Layout.fillWidth: true
            Layout.preferredHeight: 108
            clip: true
            background: Item {}

            ScrollBar.vertical: KScrollBar {
                parent: blacklistScroll
                x: blacklistScroll.mirrored
                    ? 0 : blacklistScroll.availableWidth - width
                y: blacklistScroll.topPadding
                height: blacklistScroll.availableHeight
                theme: root.theme
                autoHide: false
            }
            ScrollBar.horizontal.policy: ScrollBar.AlwaysOff

            TextArea {
                id: blacklistField

                width: blacklistScroll.availableWidth
                padding: 9
                placeholderText: "每行一个指纹，如 -XL0018- 或 client:Xunlei；# 注释，不区分大小写"
                placeholderTextColor: root.theme
                    ? root.theme.textMuted : palette.windowText
                color: root.theme ? root.theme.textPrimary : palette.windowText
                selectionColor: root.theme
                    ? root.theme.accent : palette.highlight
                selectedTextColor: root.theme
                    ? root.theme.accentForeground : palette.highlightedText
                font.pixelSize: root.theme ? root.theme.fontBody : 13
                wrapMode: TextArea.Wrap
                selectByMouse: true
                text: root.backend ? root.backend.btPeerBlacklist : ""
                onTextChanged: {
                    if (!root.backend
                            || blacklistField.text === root.backend.btPeerBlacklist)
                        return
                    blacklistSave.restart()
                }

                background: Rectangle {
                    radius: root.theme ? root.theme.radiusButton : 8
                    color: root.theme ? root.theme.chipSurface : "transparent"
                    border.width: 1
                    border.color: blacklistField.activeFocus
                        ? Qt.rgba(root.theme.accent.r, root.theme.accent.g,
                                  root.theme.accent.b, 0.55)
                        : (root.theme ? root.theme.hairline : "transparent")
                }
            }
        }

        Label {
            Layout.fillWidth: true
            text: "匹配 peer_id 与客户端名；清空即停用。"
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            wrapMode: Text.Wrap
            lineHeight: 1.25
        }
    }

    Timer {
        id: blacklistSave
        interval: 500
        repeat: false
        onTriggered: if (root.backend)
            root.backend.setBtPeerBlacklist(blacklistField.text)
    }

    Component.onDestruction: {
        blacklistSave.stop()
        if (root.backend
                && blacklistField.text !== root.backend.btPeerBlacklist)
            root.backend.setBtPeerBlacklist(blacklistField.text)
    }
}

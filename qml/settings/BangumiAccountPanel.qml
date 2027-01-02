import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var bangumi
    property var theme

    signal loginRequested()
    signal logoutRequested()

    readonly property bool loggedIn: bangumi ? bangumi.loggedIn : false
    readonly property string accountName: bangumi
        ? (String(bangumi.nickname || "").length > 0
            ? bangumi.nickname : String(bangumi.username || ""))
        : ""
    readonly property string accountId: bangumi
        ? String(bangumi.username || "") : ""
    readonly property string accountSubtitle: loggedIn
        ? (accountId.length > 0 ? "@" + accountId : "")
        : "登录后同步收藏、评分与观看进度"
    readonly property string statusLabel: !bangumi ? "未连接"
        : (bangumi.restoring ? "恢复中…"
            : (bangumi.loggedIn ? "已连接"
                : (String(bangumi.status || "").length > 0
                    ? bangumi.status : "未登录")))

    implicitHeight: layout.implicitHeight

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 12

            Rectangle {
                Layout.preferredWidth: 42
                Layout.preferredHeight: 42
                radius: 21
                color: root.theme ? root.theme.selected : "transparent"
                clip: true

                Image {
                    id: avatar
                    anchors.fill: parent
                    source: root.bangumi ? root.bangumi.avatar : ""
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: true
                    smooth: true
                    mipmap: true
                    sourceSize.width: width > 0
                        ? Math.ceil(width * Screen.devicePixelRatio) : 0
                    sourceSize.height: 0
                    visible: status === Image.Ready
                }

                Text {
                    anchors.centerIn: parent
                    visible: avatar.status !== Image.Ready
                    text: root.accountName.length > 0
                        ? root.accountName.charAt(0) : "?"
                    color: root.theme ? root.theme.accentText : "transparent"
                    font.pixelSize: root.theme ? root.theme.fontTitle : 18
                    font.bold: true
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                ElidedLabel {
                    Layout.fillWidth: true
                    text: root.loggedIn && root.accountName.length > 0
                        ? root.accountName : "Bangumi"
                    color: root.theme ? root.theme.textPrimary : palette.windowText
                    font.pixelSize: root.theme ? root.theme.fontBody : 13
                    font.bold: true
                    elide: Text.ElideRight
                }

                ElidedLabel {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.accountSubtitle
                    color: root.theme ? root.theme.textMuted : palette.windowText
                    font.pixelSize: root.theme ? root.theme.fontMeta : 12
                    elide: Text.ElideRight
                }
            }

            Rectangle {
                Layout.alignment: Qt.AlignVCenter
                implicitWidth: statusText.implicitWidth + 18
                implicitHeight: 24
                radius: 12
                color: root.loggedIn
                    ? (root.theme ? root.theme.successSurface : "transparent")
                    : (root.theme ? root.theme.chipSurface : "transparent")

                Label {
                    id: statusText
                    anchors.centerIn: parent
                    text: root.statusLabel
                    color: root.loggedIn
                        ? (root.theme ? root.theme.success : palette.windowText)
                        : (root.theme ? root.theme.textSecondary : palette.windowText)
                    font.pixelSize: root.theme ? root.theme.fontCaption : 11
                    font.bold: true
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: root.bangumi && root.bangumi.pendingWatchCount > 0
            spacing: 10

            ElidedLabel {
                Layout.fillWidth: true
                text: root.bangumi
                    ? root.bangumi.pendingWatchCount + " 条观看进度待同步"
                    : ""
                color: root.theme ? root.theme.textSecondary : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                elide: Text.ElideRight
            }

            KFlatButton {
                theme: root.theme
                text: "立即同步"
                variant: "outline"
                focusPolicy: Qt.NoFocus
                enabled: root.bangumi
                    && !root.bangumi.busy && root.bangumi.loggedIn
                onClicked: if (root.bangumi)
                    root.bangumi.syncPendingWatches()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 10

            ElidedLabel {
                Layout.fillWidth: root.loggedIn
                visible: root.loggedIn
                text: "收藏与观看记录同步到 Bangumi"
                color: root.theme ? root.theme.textMuted : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                elide: Text.ElideRight
            }

            Item {
                Layout.fillWidth: !root.loggedIn
                visible: !root.loggedIn
            }

            KFlatButton {
                theme: root.theme
                text: root.bangumi && root.bangumi.restoring
                    ? "恢复中…"
                    : (root.loggedIn ? "退出登录" : "登录 Bangumi")
                variant: root.loggedIn ? "outline" : "primary"
                focusPolicy: Qt.NoFocus
                enabled: root.bangumi
                    && !root.bangumi.busy && !root.bangumi.restoring
                onClicked: {
                    if (root.loggedIn)
                        logoutDialog.open()
                    else
                        root.loginRequested()
                }
            }
        }
    }

    ConfirmDialog {
        id: logoutDialog

        theme: root.theme
        title: "退出登录"
        message: "确定要退出 Bangumi 登录吗？"
        detail: root.accountId.length > 0
            ? "账号 @" + root.accountId
              + " 的登录会话和本地缓存将从本机清除；已同步的收藏与观看记录不受影响。"
            : "登录会话和本地缓存将从本机清除；已同步的收藏与观看记录不受影响。"
        confirmText: "退出登录"

        onConfirmed: root.logoutRequested()
    }
}

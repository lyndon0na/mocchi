import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root

    property var pikpak
    property var theme
    property bool active: true
    property string prefilledUser: ""
    property bool passwordMasked: false
    property bool wasLoggedIn: false
    property bool draftDirty: false
    property bool restoreAfterClearCancel: false

    readonly property string passwordMask: "••••••••••"

    implicitHeight: layout.implicitHeight

    function savedPassword() {
        return root.pikpak
            && root.pikpak.credentialsSaved
            && root.pikpak.savedUsername.length > 0
            && pikpakUserField.text.trim() === root.pikpak.savedUsername
    }

    function syncAccount() {
        if (!root.pikpak)
            return
        var saved = root.pikpak.credentialsSaved
            ? root.pikpak.savedUsername : ""
        if (saved.length === 0) {
            if (!root.pikpak.loggedIn
                    && pikpakUserField.text === root.prefilledUser)
                pikpakUserField.text = ""
            root.prefilledUser = ""
            return
        }
        if (pikpakUserField.text.length === 0
                || pikpakUserField.text === root.prefilledUser) {
            pikpakUserField.text = saved
            root.prefilledUser = saved
        }
    }

    function syncPasswordMask() {
        if (!root.pikpak)
            return
        if (root.pikpak.busy) {
            if (root.passwordMasked) {
                root.passwordMasked = false
                pikpakPasswordField.text = ""
            }
            return
        }
        if (root.savedPassword()) {
            if (pikpakPasswordField.text.length === 0
                    || root.passwordMasked) {
                root.passwordMasked = true
                pikpakPasswordField.text = root.passwordMask
            }
        } else if (root.passwordMasked) {
            root.passwordMasked = false
            pikpakPasswordField.text = ""
        }
    }

    function handlePasswordEdited() {
        if (!root.passwordMasked)
            return
        root.passwordMasked = false
        var typed = pikpakPasswordField.text.split(root.passwordMask).join("")
        if (typed.length > 0 && typed.indexOf("•") === -1) {
            pikpakPasswordField.text = typed
            pikpakPasswordField.cursorPosition = typed.length
        } else {
            pikpakPasswordField.text = ""
        }
    }

    function submitCredentials() {
        if (!root.pikpak)
            return
        autoSaveTimer.stop()
        var password = root.passwordMasked ? "" : pikpakPasswordField.text
        if (password.length === 0 && root.savedPassword()) {
            if (root.pikpak.captchaUrl.length > 0)
                root.pikpak.retryCaptcha(pikpakCaptchaField.text)
            else
                root.pikpak.loginWithSaved()
            return
        }
        root.pikpak.login(pikpakUserField.text, password,
                          pikpakCaptchaField.text, true)
    }

    function submitCaptcha() {
        if (!root.pikpak)
            return
        var password = root.passwordMasked ? "" : pikpakPasswordField.text
        if (password.length > 0)
            root.pikpak.login(pikpakUserField.text, password,
                              pikpakCaptchaField.text, true)
        else
            root.pikpak.retryCaptcha(pikpakCaptchaField.text)
    }

    function clearCredentials() {
        if (!root.pikpak)
            return
        autoSaveTimer.stop()
        root.passwordMasked = false
        root.draftDirty = false
        pikpakUserField.text = ""
        pikpakPasswordField.text = ""
        pikpakCaptchaField.text = ""
        root.prefilledUser = ""
        root.pikpak.clearError()
        if (root.pikpak.loggedIn || root.pikpak.credentialsSaved)
            root.pikpak.logout()
    }

    function requestClearCredentials(restoreOnCancel) {
        if (!root.pikpak)
            return
        autoSaveTimer.stop()
        if (!root.pikpak.loggedIn && !root.pikpak.credentialsSaved) {
            root.clearCredentials()
            return
        }
        if (clearCredentialsDialog.opened)
            return
        root.restoreAfterClearCancel = restoreOnCancel
        clearCredentialsDialog.open()
    }

    function cancelClearCredentials() {
        if (root.restoreAfterClearCancel) {
            root.draftDirty = false
            root.syncAccount()
            root.syncPasswordMask()
        } else if (root.draftDirty) {
            autoSaveTimer.restart()
        }
        root.restoreAfterClearCancel = false
    }

    function autoSave() {
        if (!root.pikpak || root.pikpak.busy)
            return
        if (pikpakUserField.text.trim().length === 0
                || root.passwordMasked
                || pikpakPasswordField.text.length === 0)
            return
        root.pikpak.saveCredentials(pikpakUserField.text,
                                    pikpakPasswordField.text)
        root.draftDirty = false
    }

    Timer {
        id: autoSaveTimer
        interval: 500
        repeat: false
        onTriggered: root.autoSave()
    }

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 12

        GridLayout {
            Layout.fillWidth: true
            columns: root.width < 440 ? 1 : 2
            columnSpacing: root.theme ? root.theme.gapMd : 12
            rowSpacing: root.theme ? root.theme.gapSm : 8

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 4

                Label {
                    text: "账号"
                    color: root.theme ? root.theme.textMuted : palette.windowText
                    font.pixelSize: root.theme ? root.theme.fontMeta : 12
                }

                KTextField {
                    id: pikpakUserField
                    Layout.fillWidth: true
                    theme: root.theme
                    placeholderText: "邮箱或用户名"
                    enabled: root.pikpak && !root.pikpak.busy
                    onTextEdited: {
                        root.draftDirty = true
                        root.syncPasswordMask()
                    }
                    onEditingFinished: {
                        if (pikpakUserField.text.length === 0)
                            root.requestClearCredentials(true)
                        else
                            autoSaveTimer.restart()
                    }
                    onAccepted: pikpakPasswordField.forceActiveFocus()
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 4

                Label {
                    text: "密码"
                    color: root.theme ? root.theme.textMuted : palette.windowText
                    font.pixelSize: root.theme ? root.theme.fontMeta : 12
                }

                KTextField {
                    id: pikpakPasswordField
                    Layout.fillWidth: true
                    theme: root.theme
                    placeholderText: root.pikpak && root.pikpak.busy
                        ? "正在登录…"
                        : (root.savedPassword()
                            ? root.passwordMask : "PikPak 密码")
                    echoMode: TextInput.Password
                    enabled: root.pikpak && !root.pikpak.busy
                    onActiveFocusChanged: {
                        if (!activeFocus)
                            root.syncPasswordMask()
                    }
                    onTextEdited: {
                        root.draftDirty = true
                        root.handlePasswordEdited()
                    }
                    onEditingFinished: autoSaveTimer.restart()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Label {
                Layout.fillWidth: true
                text: root.pikpak && root.pikpak.credentialsSaved
                    ? "凭据已保存到系统钥匙串；改动后自动更新。"
                    : "填写后自动保存到系统钥匙串。"
                color: root.theme ? root.theme.textMuted : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                wrapMode: Text.Wrap
                lineHeight: 1.25
            }

            KFlatButton {
                theme: root.theme
                visible: root.pikpak
                    && (root.pikpak.loggedIn || root.pikpak.credentialsSaved)
                text: "清除凭据"
                variant: "flat"
                focusPolicy: Qt.NoFocus
                enabled: root.pikpak && !root.pikpak.busy
                onClicked: root.requestClearCredentials(
                    pikpakUserField.text.length === 0)
            }

            KFlatButton {
                theme: root.theme
                text: root.pikpak && root.pikpak.busy
                    ? "连接中…" : "验证连接"
                variant: "primary"
                focusPolicy: Qt.NoFocus
                enabled: root.pikpak
                    && !root.pikpak.busy
                    && root.pikpak.captchaUrl.length === 0
                    && pikpakUserField.text.trim().length > 0
                    && (root.passwordMasked
                        || pikpakPasswordField.text.length > 0
                        || root.savedPassword())
                onClicked: root.submitCredentials()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: root.pikpak && root.pikpak.captchaUrl.length > 0
            spacing: 8

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: root.theme ? root.theme.hairline : "transparent"
            }

            Label {
                Layout.fillWidth: true
                text: "需要先完成人机验证"
                color: root.theme ? root.theme.textPrimary : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontBody : 13
                font.bold: true
            }

            Label {
                Layout.fillWidth: true
                text: "打开验证页完成验证，再粘贴令牌重试。"
                color: root.theme ? root.theme.textMuted : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                wrapMode: Text.Wrap
                lineHeight: 1.25
            }

            KTextField {
                id: pikpakCaptchaField
                Layout.fillWidth: true
                theme: root.theme
                placeholderText: "粘贴验证令牌（可选）"
                enabled: root.pikpak && !root.pikpak.busy
                onAccepted: root.submitCaptcha()
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                KFlatButton {
                    theme: root.theme
                    text: "打开验证页"
                    variant: "outline"
                    focusPolicy: Qt.NoFocus
                    onClicked: if (root.pikpak)
                        Qt.openUrlExternally(root.pikpak.captchaUrl)
                }

                Item { Layout.fillWidth: true }

                KFlatButton {
                    theme: root.theme
                    text: "验证后重试"
                    variant: "primary"
                    focusPolicy: Qt.NoFocus
                    enabled: root.pikpak && !root.pikpak.busy
                    onClicked: root.submitCaptcha()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: root.pikpak && root.pikpak.error.length > 0
            spacing: 8

            Label {
                Layout.fillWidth: true
                text: root.pikpak ? root.pikpak.error : ""
                color: root.theme ? root.theme.danger : palette.windowText
                font.pixelSize: root.theme ? root.theme.fontMeta : 12
                wrapMode: Text.Wrap
            }

            KFlatButton {
                theme: root.theme
                text: "清除"
                focusPolicy: Qt.NoFocus
                onClicked: if (root.pikpak)
                    root.pikpak.clearError()
            }
        }
    }

    ConfirmDialog {
        id: clearCredentialsDialog

        theme: root.theme
        title: root.pikpak && root.pikpak.loggedIn
            ? "退出登录" : "清除凭据"
        message: root.pikpak && root.pikpak.loggedIn
            ? "确定要退出 PikPak 登录吗？"
            : "确定要清除已保存的 PikPak 凭据吗？"
        detail: root.pikpak && root.pikpak.loggedIn
            ? "退出后会清除本机登录会话以及系统钥匙串中保存的账号和密码。"
            : "系统钥匙串中保存的账号和密码将被删除，下次播放需要重新登录。"
        confirmText: root.pikpak && root.pikpak.loggedIn
            ? "退出登录" : "清除凭据"

        onConfirmed: {
            root.restoreAfterClearCancel = false
            root.clearCredentials()
        }
        onCanceled: root.cancelClearCredentials()
    }

    Connections {
        target: root.pikpak
        function onChanged() {
            if (!root.pikpak)
                return
            if (root.pikpak.loggedIn && !root.wasLoggedIn) {
                root.passwordMasked = false
                root.draftDirty = false
                pikpakPasswordField.text = ""
                pikpakCaptchaField.text = ""
            }
            root.wasLoggedIn = root.pikpak.loggedIn
            root.syncAccount()
            root.syncPasswordMask()
        }
    }

    Component.onCompleted: {
        root.initialize()
    }

    onPikpakChanged: root.initialize()

    onActiveChanged: {
        if (!active) {
            root.passwordMasked = false
            root.draftDirty = false
            pikpakPasswordField.text = ""
            pikpakCaptchaField.text = ""
        } else {
            root.syncPasswordMask()
        }
    }

    function initialize() {
        if (!root.pikpak)
            return
        root.wasLoggedIn = root.pikpak.loggedIn
        root.syncAccount()
        if (root.active)
            root.syncPasswordMask()
        root.draftDirty = false
    }

    Component.onDestruction: {
        autoSaveTimer.stop()
        if (!root.draftDirty || !root.pikpak)
            return
        if (pikpakUserField.text.trim().length === 0)
            return
        else
            root.autoSave()
    }
}

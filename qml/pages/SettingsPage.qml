pragma ComponentBehavior: Bound

import QtQuick
import io.ani 1.0
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var pikpak
    property var backend
    property var source
    property var theme
    property bool active: false
    property bool pikpakWasLoggedIn: false
    property string pikpakPrefilledUser: ""
    readonly property string pikpakPasswordMask: "••••••••••"
    property bool pikpakPasswordMasked: false
    readonly property var languageChoices: [
        { "value": "zh", "label": "中文" },
        { "value": "yue", "label": "粤语" },
        { "value": "en", "label": "英语" },
        { "value": "ja", "label": "日语" },
        { "value": "ko", "label": "韩语" }
    ]
    readonly property var audioLanguageOptions: [
        { "value": "auto", "label": "默认" }
    ].concat(languageChoices)
    readonly property var subtitleLanguageOptions: [
        { "value": "auto", "label": "自动" }
    ].concat(languageChoices)
    readonly property var anime4kOptions: [
        { "value": 0, "label": "关闭" },
        { "value": 1, "label": "A 高画质" },
        { "value": 2, "label": "B 均衡" },
        { "value": 3, "label": "C 轻量" }
    ]
    readonly property var bandwidthLimitOptions: [
        { "value": 0, "label": "不限速" },
        { "value": 512, "label": "512 KB/s" },
        { "value": 1024, "label": "1 MB/s" },
        { "value": 2048, "label": "2 MB/s" },
        { "value": 4096, "label": "4 MB/s" },
        { "value": 8192, "label": "8 MB/s" },
        { "value": 16384, "label": "16 MB/s" },
        { "value": 32768, "label": "32 MB/s" },
        { "value": 65536, "label": "64 MB/s" }
    ]
    signal bangumiLoginRequested()
    signal bangumiLogoutRequested()

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: theme.gapMd

            Label {
                Layout.alignment: Qt.AlignVCenter
                text: "设置"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Item { Layout.fillWidth: true }
        }

        Flickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentWidth: width
            contentHeight: content.height
            ScrollBar.vertical: KScrollBar { theme: page.theme }

            ColumnLayout {
                id: content
                x: Math.max(0, (parent.width - width) / 2)
                width: Math.min(parent.width, 640)
                spacing: theme.gapXl

                // —— 账号 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "账号"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: accountsBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: accountsBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                Rectangle {
                                    Layout.preferredWidth: 40
                                    Layout.preferredHeight: 40
                                    radius: 20
                                    color: theme.selected
                                    clip: true

                                    Image {
                                        id: bangumiAvatar
                                        anchors.fill: parent
                                        source: page.bangumi.avatar
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                        cache: true
                                        visible: status === Image.Ready
                                    }

                                    Text {
                                        anchors.centerIn: parent
                                        visible: !bangumiAvatar.visible
                                        text: (page.bangumi.nickname.length > 0
                                            ? page.bangumi.nickname
                                            : "?").charAt(0)
                                        color: theme.accent
                                        font.pixelSize: theme.fontTitle
                                        font.bold: true
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 2

                                    Label {
                                        Layout.fillWidth: true
                                        text: "Bangumi"
                                        color: theme.textPrimary
                                        font.pixelSize: theme.fontBody
                                        font.bold: true
                                    }

                                    Label {
                                        Layout.fillWidth: true
                                        text: page.bangumi.loggedIn
                                            ? "@" + page.bangumi.username + " · 收藏与观看记录"
                                            : "收藏与观看记录"
                                        color: theme.textMuted
                                        font.pixelSize: theme.fontMeta
                                        elide: Text.ElideRight
                                    }
                                }

                                Label {
                                    Layout.alignment: Qt.AlignVCenter
                                    text: page.bangumi.status
                                    color: page.bangumi.loggedIn
                                        ? theme.textSecondary
                                        : theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                }

                                KFlatButton {
                                    Layout.alignment: Qt.AlignVCenter
                                    text: page.bangumi.restoring
                                        ? "恢复中…"
                                        : (page.bangumi.loggedIn ? "退出登录" : "登录 Bangumi")
                                    variant: page.bangumi.loggedIn ? "outline" : "primary"
                                    theme: page.theme
                                    focusPolicy: Qt.NoFocus
                                    enabled: !page.bangumi.busy && !page.bangumi.restoring
                                    onClicked: {
                                        if (page.bangumi.loggedIn)
                                            page.bangumiLogoutRequested()
                                        else
                                            page.bangumiLoginRequested()
                                    }
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                                visible: page.bangumi.pendingWatchCount > 0
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                visible: page.bangumi.pendingWatchCount > 0
                                spacing: theme.gapMd

                                Label {
                                    Layout.fillWidth: true
                                    text: page.bangumi.pendingWatchCount + " 条观看进度待同步"
                                    color: theme.textSecondary
                                    font.pixelSize: theme.fontMeta
                                    elide: Text.ElideRight
                                }

                                KFlatButton {
                                    text: "立即同步"
                                    variant: "outline"
                                    theme: page.theme
                                    focusPolicy: Qt.NoFocus
                                    enabled: !page.bangumi.busy && page.bangumi.loggedIn
                                    onClicked: page.bangumi.syncPendingWatches()
                                }
                            }
                        }
                    }
                }

                // —— 内容 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "内容"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: contentBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: contentBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "显示 NSFW 内容"
                                checked: page.backend ? page.backend.showNsfw : true
                                onToggled: if (page.backend)
                                    page.backend.setShowNsfw(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "模糊 NSFW 封面"
                                checked: page.backend ? page.backend.nsfwBlur : true
                                onToggled: if (page.backend)
                                    page.backend.setNsfwBlur(checked)
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "开启后，搜索、探索与筛选浏览会包含 NSFW 条目；NSFW 封面默认模糊，可关闭。"
                                      + "Bangumi 接口需要登录后才能返回 NSFW 内容。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                // —— BT ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "BT"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: btBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: btBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapXs

                                KSwitch {
                                    Layout.fillWidth: true
                                    theme: page.theme
                                    text: "使用 PikPak 秒传取链"
                                    checked: page.backend ? page.backend.pikpakEnabled : true
                                    onToggled: if (page.backend)
                                        page.backend.setPikPakEnabled(checked)
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: "磁力播放优先通过 PikPak 秒传取链；未登录、没有缓存或取链失败时自动回退 BT。"
                                          + "关闭后已保存的 PikPak 账号仍会保留。"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    wrapMode: Text.Wrap
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: theme.gapXs

                                    Label {
                                        text: "账号"
                                        color: theme.textMuted
                                        font.pixelSize: theme.fontMeta
                                    }

                                    KTextField {
                                        id: pikpakUserField
                                        Layout.fillWidth: true
                                        theme: theme
                                        placeholderText: "邮箱或用户名"
                                        enabled: !page.pikpak.busy
                                        onTextEdited: page.syncPikPakPasswordMask()
                                        onEditingFinished: {
                                            if (pikpakUserField.text.length === 0)
                                                page.clearPikPakCredentials()
                                            else
                                                pikpakAutoSave.restart()
                                        }
                                        onAccepted: pikpakPasswordField.forceActiveFocus()
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: theme.gapXs

                                    Label {
                                        text: "密码"
                                        color: theme.textMuted
                                        font.pixelSize: theme.fontMeta
                                    }

                                    KTextField {
                                        id: pikpakPasswordField
                                        Layout.fillWidth: true
                                        theme: theme
                                        placeholderText: page.pikpak.busy
                                            ? "正在登录…"
                                            : (page.savedPikPakPassword()
                                                ? page.pikpakPasswordMask
                                                : "PikPak 密码")
                                        echoMode: TextInput.Password
                                        enabled: !page.pikpak.busy
                                        onActiveFocusChanged: {
                                            if (!activeFocus)
                                                page.syncPikPakPasswordMask()
                                        }
                                        onTextEdited: page.handlePikPakPasswordEdited()
                                        onEditingFinished: pikpakAutoSave.restart()
                                    }
                                }

                                KFlatButton {
                                    Layout.alignment: Qt.AlignBottom
                                    text: page.pikpak.busy ? "连接中…" : "测试"
                                    variant: "outline"
                                    theme: page.theme
                                    focusPolicy: Qt.NoFocus
                                    enabled: !page.pikpak.busy
                                        && page.pikpak.captchaUrl.length === 0
                                        && pikpakUserField.text.trim().length > 0
                                        && (page.pikpakPasswordMasked
                                            || pikpakPasswordField.text.length > 0
                                            || page.savedPikPakPassword())
                                    onClicked: page.submitPikPakCredentials()
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                visible: page.pikpak.loggedIn
                                text: "连接正常，可以秒传取链"
                                color: theme.success
                                font.pixelSize: theme.fontMeta
                            }

                            Label {
                                Layout.fillWidth: true
                                text: page.pikpak.credentialsSaved
                                    ? "账号和密码已自动保存在系统钥匙串，令牌过期会自动重登；清空账号就不再使用 PikPak。"
                                    : "填入账号和密码后会自动保存到系统钥匙串；清空账号就不再使用 PikPak。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                visible: page.pikpak.captchaUrl.length > 0
                                spacing: theme.gapSm

                                Rectangle {
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 1
                                    color: theme.hairline
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: "PikPak 要求先完成人机验证"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                    font.bold: true
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: "在浏览器完成验证后，把页面给出的验证令牌粘贴到下面。"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    wrapMode: Text.Wrap
                                }

                                KTextField {
                                    id: pikpakCaptchaField
                                    Layout.fillWidth: true
                                    theme: theme
                                    placeholderText: "粘贴验证令牌（可选）"
                                    enabled: !page.pikpak.busy
                                    onAccepted: page.submitPikPakCaptcha()
                                }

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: theme.gapSm

                                    KFlatButton {
                                        text: "打开验证页面"
                                        variant: "outline"
                                        theme: page.theme
                                        focusPolicy: Qt.NoFocus
                                        onClicked: Qt.openUrlExternally(page.pikpak.captchaUrl)
                                    }

                                    Item { Layout.fillWidth: true }

                                    KFlatButton {
                                        text: "验证后重试"
                                        variant: "primary"
                                        theme: page.theme
                                        focusPolicy: Qt.NoFocus
                                        enabled: !page.pikpak.busy
                                        onClicked: page.submitPikPakCaptcha()
                                    }
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                visible: page.pikpak.error.length > 0
                                spacing: theme.gapSm

                                Label {
                                    Layout.fillWidth: true
                                    text: page.pikpak.error
                                    color: theme.danger
                                    font.pixelSize: theme.fontMeta
                                    wrapMode: Text.Wrap
                                }

                                KFlatButton {
                                    text: "清除"
                                    theme: page.theme
                                    focusPolicy: Qt.NoFocus
                                    onClicked: page.pikpak.clearError()
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                Label {
                                    Layout.fillWidth: true
                                    text: "全局下载限速"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                }

                                KComboBox {
                                    id: downloadLimitBox
                                    Layout.alignment: Qt.AlignVCenter
                                    Layout.preferredWidth: 180
                                    theme: page.theme
                                    model: page.bandwidthLimitOptions
                                    textRole: "label"
                                    valueRole: "value"

                                    Component.onCompleted: syncFromBackend()
                                    onActivated: if (page.backend)
                                        page.backend.setDownloadLimitKbps(currentValue)

                                    function syncFromBackend() {
                                        if (!page.backend)
                                            return
                                        var index = indexOfValue(page.backend.downloadLimitKbps)
                                        if (index >= 0 && index !== currentIndex)
                                            currentIndex = index
                                    }
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                Label {
                                    Layout.fillWidth: true
                                    text: "全局上传限速"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                }

                                KComboBox {
                                    id: uploadLimitBox
                                    Layout.alignment: Qt.AlignVCenter
                                    Layout.preferredWidth: 180
                                    theme: page.theme
                                    model: page.bandwidthLimitOptions
                                    textRole: "label"
                                    valueRole: "value"

                                    Component.onCompleted: syncFromBackend()
                                    onActivated: if (page.backend)
                                        page.backend.setUploadLimitKbps(currentValue)

                                    function syncFromBackend() {
                                        if (!page.backend)
                                            return
                                        var index = indexOfValue(page.backend.uploadLimitKbps)
                                        if (index >= 0 && index !== currentIndex)
                                            currentIndex = index
                                    }
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "这里是全局限速，不是单任务限速：所有 BT 下载与 PikPak 串流"
                                      + "共享下载额度，所有 BT 上传共享上传额度；近期有上传的任务"
                                      + "优先使用，空闲任务只留探测额度。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                // —— Peer 指纹黑名单 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "Peer 指纹黑名单"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: blacklistBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: blacklistBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            ScrollView {
                                id: btPeerBlacklistScroll
                                Layout.fillWidth: true
                                Layout.preferredHeight: 96
                                clip: true
                                background: Item {}
                                ScrollBar.vertical: KScrollBar {
                                    parent: btPeerBlacklistScroll
                                    x: btPeerBlacklistScroll.mirrored
                                        ? 0 : btPeerBlacklistScroll.availableWidth - width
                                    y: btPeerBlacklistScroll.topPadding
                                    height: btPeerBlacklistScroll.availableHeight
                                    theme: page.theme
                                }
                                ScrollBar.horizontal.policy: ScrollBar.AlwaysOff

                                TextArea {
                                    id: btPeerBlacklistField

                                    width: btPeerBlacklistScroll.availableWidth
                                    padding: 8
                                    placeholderText: "每行一个指纹，例如 -XL0018- 或 client:Xunlei\n# 可写注释；不区分大小写"
                                    placeholderTextColor: page.theme.textMuted
                                    color: page.theme.textPrimary
                                    selectionColor: page.theme.accent
                                    selectedTextColor: page.theme.accentForeground
                                    font.pixelSize: page.theme.fontBody
                                    wrapMode: TextArea.Wrap
                                    selectByMouse: true
                                    text: page.backend ? page.backend.btPeerBlacklist : ""
                                    onTextChanged: btPeerBlacklistSave.restart()
                                    background: Rectangle {
                                        radius: page.theme.radiusButton
                                        color: page.theme.chipSurface
                                        border.width: 1
                                        border.color: btPeerBlacklistField.activeFocus
                                            ? Qt.rgba(page.theme.accent.r, page.theme.accent.g,
                                                      page.theme.accent.b, 0.55)
                                            : page.theme.hairline
                                    }
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "匹配 BitTorrent 握手的 peer_id、40 位十六进制 peer_id，"
                                      + "以及扩展握手里的客户端名。默认已预置常见吸血端；"
                                      + "清空后不启用，保存后对新连接生效。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }

                            Timer {
                                id: btPeerBlacklistSave
                                interval: 500
                                repeat: false
                                onTriggered: if (page.backend)
                                    page.backend.setBtPeerBlacklist(btPeerBlacklistField.text)
                            }
                        }
                    }
                }

                Timer {
                    id: pikpakAutoSave
                    interval: 500
                    repeat: false
                    onTriggered: page.autoSavePikPak()
                }

                // —— 播放器 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "播放器"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: playerBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: playerBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapXs

                                Label {
                                    Layout.fillWidth: true
                                    text: "超分（Anime4K）"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: "在 GPU 上处理画面，不改变字幕；设置会记住，播放中也能在控制栏切换。"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    wrapMode: Text.Wrap
                                    lineHeight: 1.35
                                }

                                ChipTabBar {
                                    Layout.topMargin: theme.gapXs
                                    theme: page.theme
                                    options: page.anime4kOptions
                                    currentValue: page.backend ? page.backend.anime4k : 0
                                    spacing: theme.gapXs
                                    onSelected: function (value) {
                                        if (page.backend)
                                            page.backend.setAnime4k(value)
                                    }
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: page.anime4kHint(page.backend ? page.backend.anime4k : 0)
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    wrapMode: Text.Wrap
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                Label {
                                    Layout.fillWidth: true
                                    text: "音轨语言"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                }

                                KComboBox {
                                    id: audioLangBox
                                    Layout.alignment: Qt.AlignVCenter
                                    Layout.preferredWidth: 180
                                    theme: page.theme
                                    model: page.audioLanguageOptions
                                    textRole: "label"
                                    valueRole: "value"

                                    Component.onCompleted: syncFromBackend()
                                    onActivated: if (page.backend)
                                        page.backend.setAudioLang(currentValue)

                                    function syncFromBackend() {
                                        if (!page.backend)
                                            return
                                        var index = indexOfValue(page.backend.audioLang)
                                        if (index >= 0 && index !== currentIndex)
                                            currentIndex = index
                                    }
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: theme.gapMd

                                Label {
                                    Layout.fillWidth: true
                                    text: "字幕语言"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                }

                                KComboBox {
                                    id: subLangBox
                                    Layout.alignment: Qt.AlignVCenter
                                    Layout.preferredWidth: 180
                                    theme: page.theme
                                    model: page.subtitleLanguageOptions
                                    textRole: "label"
                                    valueRole: "value"

                                    Component.onCompleted: syncFromBackend()
                                    onActivated: if (page.backend)
                                        page.backend.setSubLang(currentValue)

                                    function syncFromBackend() {
                                        if (!page.backend)
                                            return
                                        var index = indexOfValue(page.backend.subLang)
                                        if (index >= 0 && index !== currentIndex)
                                            currentIndex = index
                                    }
                                }
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "音轨默认使用视频自身的默认轨；字幕默认跟随当前系统语言。"
                                      + "手动指定只影响下次开播。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "看到 90% 后自动标记为看过"
                                checked: page.backend ? page.backend.autoMarkWatched : false
                                onToggled: if (page.backend)
                                    page.backend.setAutoMarkWatched(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                enabled: page.backend ? page.backend.autoMarkWatched : false
                                text: "未收藏时也在本机记录已看（电影直接加入看过）"
                                checked: page.backend ? page.backend.localWatchUncollected : true
                                onToggled: if (page.backend)
                                    page.backend.setLocalWatchUncollected(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "播完后自动播放下一集"
                                checked: page.backend ? page.backend.autoPlayNext : false
                                onToggled: if (page.backend)
                                    page.backend.setAutoPlayNext(checked)
                            }
                        }
                    }
                }

                // —— 资源搜索 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "资源搜索"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: sourceBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: sourceBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            Label {
                                Layout.fillWidth: true
                                text: "按 Bangumi ID 查询的主源默认开启；按标题搜索的备用站资源通常已被主源覆盖，"
                                    + "默认关闭。可按需独立开关每个站点。"
                                color: theme.textSecondary
                                font.pixelSize: theme.fontBody
                                wrapMode: Text.Wrap
                                lineHeight: 1.4
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "AniBT（按 ID）"
                                checked: page.source ? page.source.anibtEnabled : true
                                onToggled: if (page.source)
                                    page.source.setAnibtEnabled(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "AnimeGarden（按 ID）"
                                checked: page.source ? page.source.animegardenEnabled : true
                                onToggled: if (page.source)
                                    page.source.setAnimegardenEnabled(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "Mikan（按 ID）"
                                checked: page.source ? page.source.mikanByIdEnabled : true
                                onToggled: if (page.source)
                                    page.source.setMikanByIdEnabled(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "动漫花园（按标题）"
                                checked: page.source ? page.source.dmhyEnabled : false
                                onToggled: if (page.source)
                                    page.source.setDmhyEnabled(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "Mikan（按标题）"
                                checked: page.source ? page.source.mikanEnabled : false
                                onToggled: if (page.source)
                                    page.source.setMikanEnabled(checked)
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: theme.hairline
                            }

                            KSwitch {
                                Layout.fillWidth: true
                                theme: page.theme
                                text: "Nyaa"
                                checked: page.source ? page.source.nyaaEnabled : false
                                onToggled: if (page.source)
                                    page.source.setNyaaEnabled(checked)
                            }
                        }
                    }
                }

                // —— 本地数据 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "本地数据"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: localBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: localBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            Label {
                                Layout.fillWidth: true
                                text: "观看历史、BT 缓存与 Bangumi 离线数据都只保存在本机。"
                                color: theme.textSecondary
                                font.pixelSize: theme.fontBody
                                wrapMode: Text.Wrap
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "缓存不会自动清理；可在下载页删除单集缓存，或直接删除 ~/.cache/ani-qt。"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                // —— 关于 ——
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: theme.gapSm

                    Label {
                        text: "关于 ani-qt"
                        color: theme.textPrimary
                        font.pixelSize: theme.fontSectionLarge
                        font.bold: true
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: aboutBody.implicitHeight + theme.gapMd * 2
                        radius: theme.radiusCard
                        color: theme.surfaceRaised
                        border.width: 1
                        border.color: theme.hairline

                        ColumnLayout {
                            id: aboutBody
                            anchors.fill: parent
                            anchors.leftMargin: theme.gapLg
                            anchors.rightMargin: theme.gapLg
                            anchors.topMargin: theme.gapMd
                            anchors.bottomMargin: theme.gapMd
                            spacing: theme.gapSm

                            Label {
                                Layout.fillWidth: true
                                text: "版本 " + (Qt.application.version.length > 0
                                    ? Qt.application.version
                                    : "开发版")
                                color: theme.textSecondary
                                font.pixelSize: theme.fontBody
                            }

                            Label {
                                Layout.fillWidth: true
                                text: "Bangumi 番剧库与 BT / PikPak 播放器 · GPL-3.0-or-later"
                                color: theme.textMuted
                                font.pixelSize: theme.fontMeta
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: theme.gapLg
                }
            }
        }
    }

    function anime4kHint(mode) {
        if (mode === 1)
            return "A：适合大多数 1080p 动画，线条重建和锐化最强，GPU 占用最高。"
        if (mode === 2)
            return "B：适合 720p 或噪点、振铃较多的资源，画面更柔和。"
        if (mode === 3)
            return "C：适合低分辨率或本身干净的资源，是增强档里 GPU 占用最低的一档。"
        return "当前不启用 Anime4K；GPU 占用最低。"
    }

    function submitPikPakCredentials() {
        if (!page.pikpak)
            return
        pikpakAutoSave.stop()
        var password = page.pikpakPasswordMasked ? "" : pikpakPasswordField.text
        if (password.length === 0 && page.savedPikPakPassword()) {
            if (page.pikpak.captchaUrl.length > 0)
                page.pikpak.retryCaptcha(pikpakCaptchaField.text)
            else
                page.pikpak.loginWithSaved()
            return
        }
        page.pikpak.login(pikpakUserField.text, password,
                          pikpakCaptchaField.text, true)
    }

    function submitPikPakCaptcha() {
        if (!page.pikpak)
            return
        var password = page.pikpakPasswordMasked ? "" : pikpakPasswordField.text
        if (password.length > 0)
            page.pikpak.login(pikpakUserField.text, password,
                              pikpakCaptchaField.text, true)
        else
            page.pikpak.retryCaptcha(pikpakCaptchaField.text)
    }

    function clearPikPakCredentials() {
        if (!page.pikpak)
            return
        pikpakAutoSave.stop()
        page.pikpakPasswordMasked = false
        pikpakUserField.text = ""
        pikpakPasswordField.text = ""
        pikpakCaptchaField.text = ""
        page.pikpakPrefilledUser = ""
        page.pikpak.clearError()
        if (page.pikpak.loggedIn || page.pikpak.credentialsSaved)
            page.pikpak.logout()
    }

    function autoSavePikPak() {
        if (!page.pikpak || page.pikpak.busy)
            return
        if (pikpakUserField.text.trim().length === 0
                || page.pikpakPasswordMasked
                || pikpakPasswordField.text.length === 0)
            return
        page.pikpak.saveCredentials(pikpakUserField.text,
                                    pikpakPasswordField.text)
    }

    function savedPikPakPassword() {
        return page.pikpak
            && page.pikpak.credentialsSaved
            && page.pikpak.savedUsername.length > 0
            && pikpakUserField.text.trim() === page.pikpak.savedUsername
    }

    function syncPikPakAccount() {
        if (!page.pikpak)
            return
        var saved = page.pikpak.credentialsSaved ? page.pikpak.savedUsername : ""
        if (saved.length === 0) {
            if (!page.pikpak.loggedIn
                    && pikpakUserField.text === page.pikpakPrefilledUser)
                pikpakUserField.text = ""
            page.pikpakPrefilledUser = ""
            return
        }
        if (pikpakUserField.text.length === 0
                || pikpakUserField.text === page.pikpakPrefilledUser) {
            pikpakUserField.text = saved
            page.pikpakPrefilledUser = saved
        }
    }

    function syncPikPakPasswordMask() {
        if (!page.pikpak)
            return
        if (page.pikpak.busy) {
            if (page.pikpakPasswordMasked) {
                page.pikpakPasswordMasked = false
                pikpakPasswordField.text = ""
            }
            return
        }
        if (page.savedPikPakPassword()) {
            if (pikpakPasswordField.text.length === 0 || page.pikpakPasswordMasked) {
                page.pikpakPasswordMasked = true
                pikpakPasswordField.text = page.pikpakPasswordMask
            }
        } else if (page.pikpakPasswordMasked) {
            page.pikpakPasswordMasked = false
            pikpakPasswordField.text = ""
        }
    }

    function handlePikPakPasswordEdited() {
        if (!page.pikpakPasswordMasked)
            return
        page.pikpakPasswordMasked = false
        var typed = pikpakPasswordField.text.split(page.pikpakPasswordMask).join("")
        if (typed.length > 0 && typed.indexOf("•") === -1) {
            pikpakPasswordField.text = typed
            pikpakPasswordField.cursorPosition = typed.length
        } else {
            pikpakPasswordField.text = ""
        }
    }

    Connections {
        target: page.pikpak
        function onChanged() {
            if (!page.pikpak)
                return
            if (page.pikpak.loggedIn && !page.pikpakWasLoggedIn) {
                page.pikpakPasswordMasked = false
                pikpakPasswordField.text = ""
                pikpakCaptchaField.text = ""
            }
            page.pikpakWasLoggedIn = page.pikpak.loggedIn
            page.syncPikPakAccount()
            page.syncPikPakPasswordMask()
        }
    }

    Connections {
        target: page.backend
        function onChanged() {
            audioLangBox.syncFromBackend()
            subLangBox.syncFromBackend()
        }
    }

    Component.onCompleted: {
        page.syncPikPakAccount()
        page.syncPikPakPasswordMask()
        if (page.active)
            page.ensureSessions()
    }

    function ensureSessions() {
        page.bangumi.ensureSession()
        page.pikpak.loadCredentials()
    }

    onActiveChanged: {
        if (active)
            ensureSessions()
    }

    onVisibleChanged: {
        if (!visible) {
            page.pikpakPasswordMasked = false
            pikpakPasswordField.text = ""
            pikpakCaptchaField.text = ""
        } else {
            page.syncPikPakPasswordMask()
        }
    }
}

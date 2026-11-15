import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page

    property var bangumi
    property var pikpak
    property var backend
    property var theme
    signal pikpakLoginRequested()
    signal bangumiLoginRequested()
    signal bangumiLogoutRequested()

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: theme.gapLg
        anchors.topMargin: theme.gapLg
        anchors.bottomMargin: theme.gapLg
        spacing: theme.gapMd

        ColumnLayout {
            Layout.fillWidth: true
            Layout.rightMargin: theme.gapLg
            spacing: 2

            Label {
                text: "设置"
                color: theme.textPrimary
                font.pixelSize: theme.fontDisplay
                font.bold: true
            }

            Label {
                text: "账号、播放器与本地数据"
                color: theme.textMuted
                font.pixelSize: theme.fontMeta
            }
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
                width: Math.min(parent.width, 760)
                spacing: theme.gapLg

                // —— 账号 ——
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: accounts.implicitHeight + theme.gapLg * 2
                    radius: theme.radiusSurface
                    color: theme.surfaceRaised
                    border.color: theme.hairline

                    ColumnLayout {
                        id: accounts
                        anchors.fill: parent
                        anchors.margins: theme.gapLg
                        spacing: theme.gapMd

                        Label {
                            text: "账号"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontSection
                            font.bold: true
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: theme.gapMd

                            Rectangle {
                                Layout.preferredWidth: 40
                                Layout.preferredHeight: 40
                                radius: 20
                                color: theme.selected

                                Text {
                                    anchors.centerIn: parent
                                    text: "P"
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
                                    text: "PikPak"
                                    color: theme.textPrimary
                                    font.pixelSize: theme.fontBody
                                    font.bold: true
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: page.pikpak.loggedIn
                                        ? "@" + page.pikpak.username + " · 磁力秒传与取链"
                                        : "磁力秒传与播放取链"
                                    color: theme.textMuted
                                    font.pixelSize: theme.fontMeta
                                    elide: Text.ElideRight
                                }
                            }

                            Label {
                                text: page.pikpak.status
                                color: page.pikpak.loggedIn
                                    ? theme.textSecondary
                                    : theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }

                            Button {
                                text: page.pikpak.restoring
                                    ? "连接中…"
                                    : (page.pikpak.loggedIn ? "退出登录" : "登录 PikPak")
                                enabled: !page.pikpak.busy && !page.pikpak.restoring
                                onClicked: {
                                    if (page.pikpak.loggedIn)
                                        page.pikpak.logout()
                                    else
                                        page.pikpakLoginRequested()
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

                            Button {
                                text: "清除"
                                onClicked: page.pikpak.clearError()
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: page.pikpak.credentialsSaved
                                ? "已记住密码，登录过期时会自动重新登录；凭据只保存在系统钥匙串。"
                                : "账号令牌只保存在系统钥匙串；勾选「记住密码」后才会保存密码。"
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                            wrapMode: Text.Wrap
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            visible: page.pikpak.credentialsSaved
                            spacing: theme.gapSm

                            Label {
                                Layout.fillWidth: true
                                text: "自动登录账号：" + page.pikpak.savedUsername
                                color: theme.textSecondary
                                font.pixelSize: theme.fontMeta
                                elide: Text.ElideRight
                            }

                            Button {
                                text: "忘记密码"
                                enabled: !page.pikpak.busy
                                onClicked: page.pikpak.forgetCredentials()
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
                                text: page.bangumi.status
                                color: page.bangumi.loggedIn
                                    ? theme.textSecondary
                                    : theme.textMuted
                                font.pixelSize: theme.fontMeta
                            }

                            Button {
                                text: page.bangumi.restoring
                                    ? "恢复中…"
                                    : (page.bangumi.loggedIn ? "退出登录" : "登录 Bangumi")
                                enabled: !page.bangumi.busy && !page.bangumi.restoring
                                onClicked: {
                                    if (page.bangumi.loggedIn)
                                        page.bangumiLogoutRequested()
                                    else
                                        page.bangumiLoginRequested()
                                }
                            }
                        }
                    }
                }

                // —— 播放器 ——
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: playerSettings.implicitHeight + theme.gapLg * 2
                    radius: theme.radiusSurface
                    color: theme.surfaceRaised
                    border.color: theme.hairline

                    ColumnLayout {
                        id: playerSettings
                        anchors.fill: parent
                        anchors.margins: theme.gapLg
                        spacing: theme.gapMd

                        RowLayout {
                            Layout.fillWidth: true

                            Label {
                                text: "播放器"
                                color: theme.textPrimary
                                font.pixelSize: theme.fontSection
                                font.bold: true
                            }

                            Item { Layout.fillWidth: true }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: "超分（Anime4K）在 GPU 上处理画面，不改变字幕；设置会记住，播放中也能在控制栏切换。"
                            color: theme.textSecondary
                            font.pixelSize: theme.fontBody
                            wrapMode: Text.Wrap
                            lineHeight: 1.4
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: theme.gapXs

                            Button {
                                text: "关闭"
                                checkable: true
                                checked: page.backend ? page.backend.anime4k === 0 : true
                                focusPolicy: Qt.NoFocus
                                onClicked: page.backend.setAnime4k(0)
                            }

                            Button {
                                text: "A 高画质"
                                checkable: true
                                checked: page.backend ? page.backend.anime4k === 1 : false
                                focusPolicy: Qt.NoFocus
                                onClicked: page.backend.setAnime4k(1)
                            }

                            Button {
                                text: "B 均衡"
                                checkable: true
                                checked: page.backend ? page.backend.anime4k === 2 : false
                                focusPolicy: Qt.NoFocus
                                onClicked: page.backend.setAnime4k(2)
                            }

                            Button {
                                text: "C 轻量"
                                checkable: true
                                checked: page.backend ? page.backend.anime4k === 3 : false
                                focusPolicy: Qt.NoFocus
                                onClicked: page.backend.setAnime4k(3)
                            }

                            Item { Layout.fillWidth: true }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: page.anime4kHint(page.backend ? page.backend.anime4k : 0)
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                            wrapMode: Text.Wrap
                        }

                        CheckBox {
                            Layout.fillWidth: true
                            text: "看到 90% 后自动标记为看过"
                            checked: page.backend ? page.backend.autoMarkWatched : false
                            onClicked: if (page.backend) page.backend.setAutoMarkWatched(checked)
                        }

                        CheckBox {
                            Layout.fillWidth: true
                            text: "播完后自动播放下一集"
                            checked: page.backend ? page.backend.autoPlayNext : false
                            onClicked: if (page.backend) page.backend.setAutoPlayNext(checked)
                        }
                    }
                }

                // —— 本地数据 ——
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: localData.implicitHeight + theme.gapLg * 2
                    radius: theme.radiusSurface
                    color: theme.surfaceRaised
                    border.color: theme.hairline

                    ColumnLayout {
                        id: localData
                        anchors.fill: parent
                        anchors.margins: theme.gapLg
                        spacing: theme.gapSm

                        Label {
                            text: "本地数据"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontSection
                            font.bold: true
                        }

                        Label {
                            Layout.fillWidth: true
                            text: "观看历史、BT 缓存与 Bangumi 离线数据都只保存在本机。"
                            color: theme.textSecondary
                            font.pixelSize: theme.fontBody
                            wrapMode: Text.Wrap
                        }

                        Label {
                            Layout.fillWidth: true
                            text: "缓存不会自动清理；需要时可删除 ~/.cache/ani-qt。"
                            color: theme.textMuted
                            font.pixelSize: theme.fontMeta
                            wrapMode: Text.Wrap
                        }
                    }
                }

                // —— 关于 ——
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: about.implicitHeight + theme.gapLg * 2
                    radius: theme.radiusSurface
                    color: theme.surfaceRaised
                    border.color: theme.hairline

                    ColumnLayout {
                        id: about
                        anchors.fill: parent
                        anchors.margins: theme.gapLg
                        spacing: theme.gapSm

                        Label {
                            text: "关于 ani-qt"
                            color: theme.textPrimary
                            font.pixelSize: theme.fontSection
                            font.bold: true
                        }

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
            return "B：适合 720p 或噪点、振铃较多的片源，画面更柔和。"
        if (mode === 3)
            return "C：适合低分辨率或本身干净的片源，是增强档里 GPU 占用最低的一档。"
        return "当前不启用 Anime4K；GPU 占用最低。"
    }
}

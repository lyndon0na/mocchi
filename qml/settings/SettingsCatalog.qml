import QtQuick

QtObject {
    id: catalog

    signal loginRequested()
    signal logoutRequested()

    property var backend
    property var bangumi
    property var pikpak
    property var source
    property var theme
    property bool active: false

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

    readonly property var categoryOptions: [
        "account", "general", "playback", "downloads", "sources", "local"
    ]
    readonly property var categoryOrder: categoryOptions

    readonly property var categories: ({
        account: {
            id: "account",
            label: "账号",
            icon: "user",
            summary: function () {
                if (!catalog.bangumi)
                    return "未登录"
                if (catalog.bangumi.restoring)
                    return "恢复中…"
                return catalog.bangumi.loggedIn ? "已连接" : "未登录"
            },
            groups: [
                {
                    title: "Bangumi",
                    rows: [
                        { kind: "bangumi" }
                    ]
                }
            ]
        },
        general: {
            id: "general",
            label: "内容",
            icon: "eye",
            summary: function () {
                return catalog.backend && catalog.backend.showNsfw
                    ? "NSFW 开启" : "NSFW 隐藏"
            },
            groups: [
                {
                    title: "内容可见性",
                    hint: "搜索、探索与筛选",
                    rows: [
                        {
                            kind: "switch",
                            title: "显示 NSFW 内容",
                            checked: function () {
                                return catalog.backend ? catalog.backend.showNsfw : true
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setShowNsfw(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "模糊 NSFW 封面",
                            description: "列表与封面架模糊显示；详情页封面保持清晰。",
                            checked: function () {
                                return catalog.backend ? catalog.backend.nsfwBlur : true
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setNsfwBlur(value)
                            }
                        }
                    ]
                }
            ]
        },
        playback: {
            id: "playback",
            label: "播放",
            icon: "play",
            summary: function () {
                var mode = catalog.backend ? catalog.backend.anime4k : 0
                return catalog.anime4kLabel(mode)
            },
            groups: [
                {
                    title: "画面增强",
                    hint: "Anime4K 4.0.1",
                    rows: [
                        {
                            kind: "segmented",
                            title: "超分模式",
                            description: "仅处理画面，不改字幕；播放中也可以切换。",
                            options: catalog.anime4kOptions,
                            value: function () {
                                return catalog.backend ? catalog.backend.anime4k : 0
                            },
                            hint: function (value) {
                                return catalog.anime4kHint(value)
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setAnime4k(value)
                            }
                        }
                    ]
                },
                {
                    title: "语言",
                    hint: "手动选择影响下次开播",
                    rows: [
                        {
                            kind: "select",
                            title: "音轨语言",
                            description: "默认使用视频自带音轨；可指定偏好语言。",
                            options: catalog.audioLanguageOptions,
                            value: function () {
                                return catalog.backend ? catalog.backend.audioLang : "auto"
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setAudioLang(value)
                            }
                        },
                        {
                            kind: "select",
                            title: "字幕语言",
                            description: "自动跟随系统语言；可指定偏好语言。",
                            options: catalog.subtitleLanguageOptions,
                            value: function () {
                                return catalog.backend ? catalog.backend.subLang : "auto"
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setSubLang(value)
                            }
                        }
                    ]
                },
                {
                    title: "观看记录",
                    hint: "自动回写与连播",
                    rows: [
                        {
                            kind: "switch",
                            title: "看到 90% 后自动标记为看过",
                            description: "观看进度越过阈值后自动回写 Bangumi。",
                            checked: function () {
                                return catalog.backend ? catalog.backend.autoMarkWatched : false
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setAutoMarkWatched(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "未收藏时也记已看（电影同样）",
                            description: "开启“自动标记为看过”后，本机记录也会保存到已看。",
                            enabled: function () {
                                return catalog.backend ? catalog.backend.autoMarkWatched : false
                            },
                            checked: function () {
                                return catalog.backend ? catalog.backend.localWatchUncollected : true
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setLocalWatchUncollected(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "播完后自动播放下一集",
                            description: "结束后显示 5 秒倒计时，可随时取消。",
                            checked: function () {
                                return catalog.backend ? catalog.backend.autoPlayNext : false
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setAutoPlayNext(value)
                            }
                        }
                    ]
                }
            ]
        },
        downloads: {
            id: "downloads",
            label: "BT",
            icon: "switch-horizontal",
            summary: function () {
                var download = catalog.backend ? catalog.backend.downloadLimitKbps : 0
                var upload = catalog.backend ? catalog.backend.uploadLimitKbps : 0
                var rate = download === 0 && upload === 0 ? "不限速" : "已限速"
                var pikpakReady = catalog.pikpak
                    && (catalog.pikpak.loggedIn || catalog.pikpak.credentialsSaved)
                return rate + (pikpakReady ? " · PikPak" : "")
            },
            groups: [
                {
                    title: "PikPak",
                    hint: "未登录、无缓存或连接失败时会自动回退 BT。",
                    rows: [
                        {
                            kind: "switch",
                            title: "优先通过 PikPak 播放",
                            description: "关闭后保留账号。",
                            checked: function () {
                                return catalog.backend ? catalog.backend.pikpakEnabled : true
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setPikPakEnabled(value)
                            }
                        },
                        { kind: "pikpak" }
                    ]
                },
                {
                    title: "限速",
                    rows: [
                        {
                            kind: "select",
                            title: "下载",
                            description: "下载与播放缓存共享同一额度。",
                            options: catalog.bandwidthLimitOptions,
                            value: function () {
                                return catalog.backend ? catalog.backend.downloadLimitKbps : 0
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setDownloadLimitKbps(value)
                            }
                        },
                        {
                            kind: "select",
                            title: "上传",
                            description: "所有 BT 做种共享上传额度。",
                            options: catalog.bandwidthLimitOptions,
                            value: function () {
                                return catalog.backend ? catalog.backend.uploadLimitKbps : 0
                            },
                            set: function (value) {
                                if (catalog.backend)
                                    catalog.backend.setUploadLimitKbps(value)
                            }
                        }
                    ]
                },
                {
                    title: "Peer 指纹过滤",
                    hint: "只对新连接生效",
                    rows: [
                        { kind: "blacklist" }
                    ]
                }
            ]
        },
        sources: {
            id: "sources",
            label: "资源源",
            icon: "search",
            summary: function () {
                var total = 0
                var keys = ["anibtEnabled", "animegardenEnabled", "mikanByIdEnabled",
                            "dmhyEnabled", "mikanEnabled", "nyaaEnabled"]
                for (var i = 0; i < keys.length; ++i) {
                    if (catalog.source && catalog.source[keys[i]])
                        ++total
                }
                var kazumiTotal = 0
                var kazumiPlugins = []
                try {
                    kazumiPlugins = JSON.parse((catalog.source
                        && catalog.source.kazumiPluginsJson) || "[]")
                } catch (error) {
                    kazumiPlugins = []
                }
                for (var m = 0; m < kazumiPlugins.length; ++m) {
                    if (kazumiPlugins[m].enabled && kazumiPlugins[m].supported)
                        ++kazumiTotal
                }
                return total + " / 6"
                    + (kazumiTotal > 0 ? " · 插件 " + kazumiTotal : "")
            },
            groups: [
                {
                    title: "按 ID 搜索",
                    hint: "Bangumi ID",
                    rows: [
                        {
                            kind: "switch",
                            title: "AniBT",
                            checked: function () {
                                return catalog.source ? catalog.source.anibtEnabled : true
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setAnibtEnabled(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "AnimeGarden",
                            checked: function () {
                                return catalog.source ? catalog.source.animegardenEnabled : true
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setAnimegardenEnabled(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "Mikan",
                            description: "使用 Mikan 条目 ID。",
                            checked: function () {
                                return catalog.source ? catalog.source.mikanByIdEnabled : true
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setMikanByIdEnabled(value)
                            }
                        }
                    ]
                },
                {
                    title: "备用标题搜索",
                    hint: "默认关闭",
                    rows: [
                        {
                            kind: "switch",
                            title: "动漫花园",
                            checked: function () {
                                return catalog.source ? catalog.source.dmhyEnabled : false
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setDmhyEnabled(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "Mikan",
                            checked: function () {
                                return catalog.source ? catalog.source.mikanEnabled : false
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setMikanEnabled(value)
                            }
                        },
                        {
                            kind: "switch",
                            title: "Nyaa",
                            checked: function () {
                                return catalog.source ? catalog.source.nyaaEnabled : false
                            },
                            set: function (value) {
                                if (catalog.source)
                                    catalog.source.setNyaaEnabled(value)
                            }
                        }
                    ]
                },
                {
                    title: "Kazumi 插件",
                    hint: "规则 JSON · XPath / API",
                    rows: [
                        { kind: "kazumiPlugins" }
                    ]
                }
            ]
        },
        local: {
            id: "local",
            label: "本地",
            icon: "database",
            summary: function () {
                return "仅本机"
            },
            groups: [
                {
                    title: "本地数据",
                    rows: [
                        {
                            kind: "note",
                            title: "存储位置",
                            description: "仅保存在本机；Bangumi 登录令牌与 PikPak 凭据保存在系统钥匙串。"
                        },
                        {
                            kind: "note",
                            title: "缓存清理",
                            description: "缓存不会自动清理。可在下载页删除，或清理 ~/.cache/ani-qt。"
                        }
                    ]
                },
                {
                    title: "关于 ani-qt",
                    hint: "Linux 原生番剧客户端",
                    rows: [
                        {
                            kind: "note",
                            title: "版本",
                            description: (Qt.application.version.length > 0
                                ? Qt.application.version : "开发版")
                                + " · GPL-3.0-or-later"
                        },
                        {
                            kind: "note",
                            title: "技术栈",
                            description: "Rust + Qt 6 / QML · 内嵌 libmpv · KDE Wayland"
                        }
                    ]
                }
            ]
        }
    })

    function category(id) {
        return categories[id] || categories.account
    }

    function categoryIndex(id) {
        for (var i = 0; i < categoryOptions.length; ++i) {
            if (categoryOptions[i] === id)
                return i
        }
        return 0
    }

    function summaryFor(id) {
        var item = category(id)
        return item && item.summary ? String(item.summary()) : ""
    }

    function anime4kLabel(mode) {
        for (var i = 0; i < anime4kOptions.length; ++i) {
            if (anime4kOptions[i].value === mode)
                return anime4kOptions[i].label
        }
        return "关闭"
    }

    function anime4kHint(mode) {
        if (mode === 1)
            return "1080p 首选，锐化最强，GPU 占用最高。"
        if (mode === 2)
            return "适合 720p 或噪点资源，画面更柔和。"
        if (mode === 3)
            return "适合低清或干净片源，GPU 占用最低。"
        return "未启用，GPU 占用最低。"
    }

}

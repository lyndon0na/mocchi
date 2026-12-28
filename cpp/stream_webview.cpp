#include "stream_webview.h"

#include <QByteArray>
#include <QCoreApplication>
#include <QHash>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonParseError>
#include <QJsonValue>
#include <QList>
#include <QMetaObject>
#include <QObject>
#include <QPair>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QString>
#include <QThread>
#include <QTimer>
#include <QUrl>
#include <QUrlQuery>
#include <QVariant>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInfo>
#include <QWebEngineUrlRequestInterceptor>
#include <QtGlobal>

#if QT_VERSION < QT_VERSION_CHECK(6, 12, 0)
#include <QtWebEngineQuick/qtwebenginequickglobal.h>
#endif

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <memory>
#include <mutex>
#include <string>
#include <utility>

namespace {

constexpr int kDefaultTimeoutMs = 15000;
constexpr int kWaitMarginMs = 15000;
constexpr int kPollIntervalMs = 500;
constexpr int kMaxUrlLength = 8192;
const char kDefaultUserAgent[] =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

struct SniffOutcome {
    bool ok = false;
    bool unavailable = false;
    std::string url;
    std::vector<std::pair<std::string, std::string>> headers;
    std::string error;
};

struct SniffJob {
    QString page_url;
    QString user_agent;
    QList<QPair<QString, QString>> headers;
    int timeout_ms = kDefaultTimeoutMs;
    std::atomic<bool> abandoned{false};
    std::mutex mutex;
    std::condition_variable cv;
    bool finished = false;
    SniffOutcome outcome;

    void finish(SniffOutcome result) {
        {
            std::lock_guard<std::mutex> lock(mutex);
            if (finished) {
                return;
            }
            outcome = std::move(result);
            finished = true;
        }
        cv.notify_all();
    }
};

// 通用 WebView 嗅探脚本：hook fetch / XHR 拿到以 #EXTM3U 开头的播放列表
// 响应；不包含任何站点或规则特判。
const char kHookScriptSource[] = R"JS(
(function () {
  var TOKEN = "__ANISNIFF_TOKEN__";
  try {
    if (window.__aniStreamSniffHooked) return;
    window.__aniStreamSniffHooked = true;
    var fetchMethods = new WeakMap();
    function report(payload) {
      try { console.log(TOKEN + JSON.stringify(payload)); } catch (e) {}
    }
    function absoluteUrl(value) {
      try { return new URL(String(value), document.baseURI || location.href).href; } catch (e) { return String(value || ""); }
    }
    function startsWithPlaylist(text) {
      if (typeof text !== "string") return false;
      var trimmed = text.replace(/^\uFEFF/, "").trimStart();
      return trimmed.indexOf("#EXTM3U") === 0;
    }
    function reportPlaylist(url, method) {
      if (!url) return;
      report({ kind: "playlist", url: absoluteUrl(url), method: String(method || "GET").toUpperCase() });
    }
    function inspectBuffer(buffer) {
      try {
        if (!buffer || !buffer.byteLength) return false;
        var head = new Uint8Array(buffer, 0, Math.min(buffer.byteLength, 64));
        var text = new TextDecoder("utf-8").decode(head);
        return startsWithPlaylist(text);
      } catch (e) { return false; }
    }
    var originalFetch = window.fetch;
    if (typeof originalFetch === "function") {
      window.fetch = function (input, init) {
        var method = "GET";
        try { method = String((init && init.method) || (input && input.method) || "GET").toUpperCase(); } catch (e) {}
        var promise = originalFetch.apply(this, arguments);
        try {
          promise.then(function (response) {
            try { fetchMethods.set(response, method); } catch (e) {}
          }, function () {});
        } catch (e) {}
        return promise;
      };
    }
    var responsePrototype = window.Response && window.Response.prototype;
    if (responsePrototype && typeof responsePrototype.text === "function") {
      var originalText = responsePrototype.text;
      responsePrototype.text = function () {
        var response = this;
        var method = "GET";
        try { method = fetchMethods.get(response) || "GET"; } catch (e) {}
        return originalText.apply(this, arguments).then(function (text) {
          try { if (startsWithPlaylist(text)) reportPlaylist(response.url, method); } catch (e) {}
          return text;
        });
      };
    }
    if (responsePrototype && typeof responsePrototype.arrayBuffer === "function") {
      var originalArrayBuffer = responsePrototype.arrayBuffer;
      responsePrototype.arrayBuffer = function () {
        var response = this;
        var method = "GET";
        try { method = fetchMethods.get(response) || "GET"; } catch (e) {}
        return originalArrayBuffer.apply(this, arguments).then(function (buffer) {
          try { if (inspectBuffer(buffer)) reportPlaylist(response.url, method); } catch (e) {}
          return buffer;
        });
      };
    }
    var xhrPrototype = window.XMLHttpRequest && window.XMLHttpRequest.prototype;
    if (xhrPrototype && typeof xhrPrototype.open === "function" && typeof xhrPrototype.send === "function") {
      var originalOpen = xhrPrototype.open;
      var originalSend = xhrPrototype.send;
      xhrPrototype.open = function (method, url) {
        try {
          this.__aniStreamSniffMethod = String(method || "GET").toUpperCase();
          this.__aniStreamSniffUrl = url;
        } catch (e) {}
        return originalOpen.apply(this, arguments);
      };
      xhrPrototype.send = function () {
        var xhr = this;
        try {
          xhr.addEventListener("load", function () {
            try {
              var method = xhr.__aniStreamSniffMethod || "GET";
              var url = xhr.responseURL || xhr.__aniStreamSniffUrl || "";
              var responseType = xhr.responseType || "";
              if (responseType === "" || responseType === "text") {
                if (startsWithPlaylist(xhr.responseText)) reportPlaylist(url, method);
              } else if (responseType === "arraybuffer") {
                if (inspectBuffer(xhr.response)) reportPlaylist(url, method);
              }
            } catch (e) {}
          });
        } catch (e) {}
        return originalSend.apply(this, arguments);
      };
    }
  } catch (e) {}
})();
)JS";

const char kScanScriptSource[] = R"JS(
(function () {
  var TOKEN = "__ANISNIFF_TOKEN__";
  try {
    if (window.__aniStreamSniffScanInstalled) return;
    window.__aniStreamSniffScanInstalled = true;
    function report(payload) {
      try { console.log(TOKEN + JSON.stringify(payload)); } catch (e) {}
    }
    function absoluteUrl(value) {
      try { return new URL(String(value), document.baseURI || location.href).href; } catch (e) { return String(value || ""); }
    }
    function useful(url) {
      return typeof url === "string" && /^https?:\/\//i.test(url)
        && url.indexOf("googleads") < 0 && url.indexOf("googlesyndication") < 0
        && url.indexOf("doubleclick") < 0 && url.indexOf("prestrain") < 0
        && url.indexOf("adtrafficquality") < 0;
    }
    function reportMedia(url) {
      if (!url) return false;
      var absolute = absoluteUrl(url);
      if (!useful(absolute)) return false;
      report({ kind: "media", url: absolute });
      return true;
    }
    function scanVideo(video) {
      if (!video) return false;
      try {
        var direct = video.currentSrc || video.src;
        if (direct && /^https?:/i.test(direct) && useful(direct)) return reportMedia(direct);
        var attribute = video.getAttribute && video.getAttribute("src");
        if (attribute && useful(absoluteUrl(attribute))) return reportMedia(attribute);
        var sources = video.getElementsByTagName ? video.getElementsByTagName("source") : [];
        for (var i = 0; i < sources.length; i++) {
          var sourceUrl = sources[i].src || (sources[i].getAttribute && sources[i].getAttribute("src"));
          if (sourceUrl && useful(absoluteUrl(sourceUrl))) return reportMedia(sourceUrl);
        }
      } catch (e) {}
      return false;
    }
    function scanIframes(scope) {
      try {
        var iframes = scope && scope.getElementsByTagName ? scope.getElementsByTagName("iframe") : [];
        for (var i = 0; i < iframes.length; i++) {
          var src = iframes[i].src || (iframes[i].getAttribute && iframes[i].getAttribute("src"));
          if (src && useful(absoluteUrl(src))) report({ kind: "iframe", url: absoluteUrl(src) });
        }
      } catch (e) {}
    }
    window.__aniStreamSniffScan = function () {
      try {
        var videos = document.getElementsByTagName("video");
        for (var i = 0; i < videos.length; i++) {
          if (scanVideo(videos[i])) return;
        }
        scanIframes(document);
        try {
          var entries = performance.getEntriesByType("resource") || [];
          for (var j = 0; j < entries.length; j++) {
            var name = entries[j] && entries[j].name;
            if (typeof name === "string" && /\.(m3u8|mp4|webm|mkv|flv)(\?|#|$)/i.test(name) && useful(name)) {
              report({ kind: "media", url: name });
            }
          }
        } catch (e) {}
      } catch (e) {}
    };
    window.__aniStreamSniffScan();
    try {
      var observer = new MutationObserver(function (mutations) {
        for (var i = 0; i < mutations.length; i++) {
          var mutation = mutations[i];
          if (mutation.type === "attributes" && mutation.target && mutation.target.nodeName === "VIDEO") {
            if (scanVideo(mutation.target)) return;
          }
          var nodes = mutation.addedNodes || [];
          for (var j = 0; j < nodes.length; j++) {
            var node = nodes[j];
            if (!node || node.nodeType !== 1) continue;
            if (node.nodeName === "VIDEO" && scanVideo(node)) return;
            if (node.nodeName === "IFRAME") {
              var single = node.src || (node.getAttribute && node.getAttribute("src"));
              if (single && useful(absoluteUrl(single))) report({ kind: "iframe", url: absoluteUrl(single) });
            }
            if (node.getElementsByTagName) {
              var videos = node.getElementsByTagName("video");
              for (var k = 0; k < videos.length; k++) {
                if (scanVideo(videos[k])) return;
              }
              scanIframes(node);
            }
          }
        }
      });
      var start = function () {
        try {
          if (document.documentElement) {
            observer.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });
          }
        } catch (e) {}
      };
      if (document.documentElement) start(); else document.addEventListener("DOMContentLoaded", start);
    } catch (e) {}
  } catch (e) {}
})();
)JS";

bool hasMediaExtension(QString path) {
    path = path.toLower();
    static const char *const kExtensions[] = {".m3u8", ".mp4", ".webm", ".mkv", ".flv"};
    for (const char *extension : kExtensions) {
        if (path.endsWith(QLatin1String(extension))) {
            return true;
        }
    }
    return false;
}

bool isJunkUrl(const QString &url) {
    static const char *const kNeedles[] = {
        "googleads", "googlesyndication", "doubleclick", "prestrain", "adtrafficquality"};
    const QString lower = url.toLower();
    for (const char *needle : kNeedles) {
        if (lower.contains(QLatin1String(needle))) {
            return true;
        }
    }
    return false;
}

bool isStaticAssetPath(const QString &path) {
    const QString lower = path.toLower();
    static const char *const kSuffixes[] = {
        ".js", ".css", ".html", ".htm", ".json", ".xml", ".txt", ".map",
        ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".ico", ".bmp",
        ".woff", ".woff2", ".ttf", ".otf", ".eot", ".wasm",
        ".ts", ".m4s", ".aac", ".mp3", ".m4a", ".vtt", ".srt"};
    for (const char *suffix : kSuffixes) {
        if (lower.endsWith(QLatin1String(suffix))) {
            return true;
        }
    }
    return false;
}

bool isHttpUrl(const QUrl &url) {
    if (!url.isValid() || url.host().isEmpty()) {
        return false;
    }
    const QString scheme = url.scheme().toLower();
    return scheme == QLatin1String("http") || scheme == QLatin1String("https");
}

bool keepRequestHeader(const QByteArray &raw_name) {
    const QByteArray name = raw_name.trimmed().toLower();
    if (name.isEmpty() || name.startsWith(":")) {
        return false;
    }
    if (name.startsWith("sec-")) {
        return false;
    }
    static const char *const kDropped[] = {
        "host", "connection", "content-length", "content-type", "transfer-encoding",
        "upgrade-insecure-requests", "accept", "accept-encoding", "accept-language",
        "cache-control", "pragma", "range", "if-range", "if-none-match",
        "if-modified-since", "te", "trailer", "expect"};
    for (const char *dropped : kDropped) {
        if (name == dropped) {
            return false;
        }
    }
    return true;
}

QList<QPair<QString, QString>> capturedRequestHeaders(QWebEngineUrlRequestInfo &info)
{
    QList<QPair<QString, QString>> captured;
    const QHash<QByteArray, QByteArray> headers = info.httpHeaders();
    for (auto it = headers.cbegin(); it != headers.cend(); ++it) {
        if (it.value().isEmpty() || it.value().size() > 4096 || !keepRequestHeader(it.key())) {
            continue;
        }
        const QString name = QString::fromLatin1(it.key()).trimmed();
        const QString value = QString::fromLatin1(it.value()).trimmed();
        if (!name.isEmpty() && !value.isEmpty()) {
            captured.append(qMakePair(name, value));
        }
    }
    return captured;
}

QString matchEmbeddedMedia(const QString &text) {
    if (text.isEmpty()) {
        return QString();
    }
    static const QRegularExpression expression(
        QStringLiteral("https?://[^\\s\"'<>]+\\.(?:m3u8|mp4|webm|mkv|flv)(?:\\?[^\\s\"'<>]*)?"),
        QRegularExpression::CaseInsensitiveOption);
    QRegularExpressionMatchIterator iterator = expression.globalMatch(text);
    while (iterator.hasNext()) {
        const QRegularExpressionMatch match = iterator.next();
        const QString candidate = match.captured(0).trimmed();
        if (candidate.isEmpty() || candidate.size() > kMaxUrlLength || isJunkUrl(candidate)) {
            continue;
        }
        const QUrl url(candidate);
        if (isHttpUrl(url)) {
            return url.toString();
        }
    }
    return QString();
}

QString extractNestedMediaUrl(const QString &raw) {
    const QUrl outer(raw);
    if (outer.isValid()) {
        QUrlQuery query(outer);
        const QList<QPair<QString, QString>> items = query.queryItems(QUrl::FullyDecoded);
        for (const auto &item : items) {
            QString value = item.second.trimmed();
            if (value.isEmpty()) {
                continue;
            }
            if (value.startsWith(QLatin1String("//"))) {
                value = outer.scheme() + QStringLiteral(":") + value;
            } else if (value.startsWith(QLatin1Char('/'))) {
                value = outer.scheme() + QLatin1String("://") + outer.authority() + value;
            }
            const QString matched = matchEmbeddedMedia(value);
            if (!matched.isEmpty()) {
                return matched;
            }
        }
    }
    QString decoded = raw;
    for (int i = 0; i < 2; ++i) {
        decoded = QUrl::fromPercentEncoding(decoded.toUtf8());
        const QString matched = matchEmbeddedMedia(decoded);
        if (!matched.isEmpty()) {
            return matched;
        }
    }
    return QString();
}

char *outcomeJson(const SniffOutcome &outcome) {
    QJsonObject object;
    object.insert(QStringLiteral("ok"), outcome.ok);
    if (outcome.ok) {
        object.insert(QStringLiteral("url"), QString::fromStdString(outcome.url));
        QJsonArray headers;
        for (const auto &header : outcome.headers) {
            QJsonArray pair;
            pair.append(QString::fromStdString(header.first));
            pair.append(QString::fromStdString(header.second));
            headers.append(pair);
        }
        object.insert(QStringLiteral("headers"), headers);
    } else {
        object.insert(QStringLiteral("unavailable"), outcome.unavailable);
        object.insert(QStringLiteral("error"), QString::fromStdString(outcome.error));
    }
    const QByteArray bytes = QJsonDocument(object).toJson(QJsonDocument::Compact);
    char *buffer = static_cast<char *>(std::malloc(static_cast<size_t>(bytes.size()) + 1));
    if (buffer == nullptr) {
        return nullptr;
    }
    std::memcpy(buffer, bytes.constData(), static_cast<size_t>(bytes.size()));
    buffer[bytes.size()] = '\0';
    return buffer;
}

class StreamWebSniffer;

class SniffInterceptor : public QWebEngineUrlRequestInterceptor {
public:
    SniffInterceptor(StreamWebSniffer *owner,
                     quint64 generation,
                     QList<QPair<QString, QString>> headers)
        : m_owner(owner), m_generation(generation), m_headers(std::move(headers)) {}
    void interceptRequest(QWebEngineUrlRequestInfo &info) override;

private:
    StreamWebSniffer *m_owner;
    quint64 m_generation;
    QList<QPair<QString, QString>> m_headers;
};

class AniStreamWebPage : public QWebEnginePage {
public:
    AniStreamWebPage(QWebEngineProfile *profile, StreamWebSniffer *owner)
        : QWebEnginePage(profile), m_owner(owner) {}

protected:
    void javaScriptConsoleMessage(JavaScriptConsoleMessageLevel level,
                                  const QString &message,
                                  int lineNumber,
                                  const QString &sourceID) override;
    QWebEnginePage *createWindow(WebWindowType type) override;
    bool acceptNavigationRequest(const QUrl &url, NavigationType type, bool isMainFrame) override;

private:
    StreamWebSniffer *m_owner;
};

class StreamWebSniffer : public QObject {
public:
    explicit StreamWebSniffer(QObject *parent = nullptr) : QObject(parent) {}

    ~StreamWebSniffer() override
    {
        cleanupEngine();
        if (m_active_job) {
            std::shared_ptr<SniffJob> job = m_active_job;
            m_active_job.reset();
            SniffOutcome outcome;
            outcome.unavailable = true;
            outcome.error = "应用正在退出，WebView 嗅探已取消";
            job->finish(std::move(outcome));
        }
        while (!m_queue.empty()) {
            std::shared_ptr<SniffJob> job = m_queue.front();
            m_queue.pop_front();
            SniffOutcome outcome;
            outcome.unavailable = true;
            outcome.error = "应用正在退出，WebView 嗅探已取消";
            job->finish(std::move(outcome));
        }
    }

    void enqueue(const std::shared_ptr<SniffJob> &job)
    {
        if (!job) {
            return;
        }
        m_queue.push_back(job);
        startNext();
    }

    void postInterceptedCandidate(quint64 generation,
                                  const QString &url,
                                  const QList<QPair<QString, QString>> &headers)
    {
        QMetaObject::invokeMethod(
            this,
            [this, generation, url, headers]() {
                handleInterceptedCandidate(generation, url, headers);
            },
            Qt::QueuedConnection);
    }

    bool isBridgeMessage(const QString &message) const
    {
        return !m_token.isEmpty() && message.startsWith(m_token);
    }

    void postConsoleMessage(const QString &message)
    {
        QMetaObject::invokeMethod(this, [this, message]() { handleConsoleMessage(message); }, Qt::QueuedConnection);
    }

private:
    void startNext()
    {
        if (m_page != nullptr) {
            return;
        }
        while (!m_queue.empty()) {
            std::shared_ptr<SniffJob> job = m_queue.front();
            m_queue.pop_front();
            if (job->abandoned.load(std::memory_order_relaxed)) {
                continue;
            }
            startJob(job);
            return;
        }
    }

    void startJob(const std::shared_ptr<SniffJob> &job)
    {
        m_active_job = job;
        m_load_failed = false;
        ++m_generation;
        m_token = QStringLiteral("__ANISNIFF_")
            + QString::number(QRandomGenerator::global()->generate64(), 16)
            + QStringLiteral("__");

        if (m_deadline == nullptr) {
            m_deadline = new QTimer(this);
            m_deadline->setSingleShot(true);
            QObject::connect(m_deadline, &QTimer::timeout, this, [this]() {
                finishActive(false,
                             false,
                             QString(),
                             m_load_failed ? QStringLiteral("WebView 播放页加载失败，未找到视频地址")
                                           : QStringLiteral("WebView 嗅探超时，未找到视频地址"));
            });
        }
        if (m_poll == nullptr) {
            m_poll = new QTimer(this);
            m_poll->setInterval(kPollIntervalMs);
            QObject::connect(m_poll, &QTimer::timeout, this, [this]() {
                if (m_active_job == nullptr) {
                    return;
                }
                if (m_active_job->abandoned.load(std::memory_order_relaxed)) {
                    finishActive(false, false, QString(), QStringLiteral("WebView 嗅探已取消"));
                    return;
                }
                if (m_page != nullptr) {
                    m_page->runJavaScript(QStringLiteral("window.__aniStreamSniffScan && window.__aniStreamSniffScan();"));
                }
            });
        }

        const QString user_agent = job->user_agent.trimmed().isEmpty()
            ? QString::fromLatin1(kDefaultUserAgent)
            : job->user_agent.trimmed();

        m_profile = new QWebEngineProfile();
        m_profile->setHttpUserAgent(user_agent);
        m_profile->setHttpCacheType(QWebEngineProfile::MemoryHttpCache);
        m_profile->setPersistentCookiesPolicy(QWebEngineProfile::NoPersistentCookies);
        m_interceptor = new SniffInterceptor(this, m_generation, job->headers);
        m_profile->setUrlRequestInterceptor(m_interceptor);
        m_page = new AniStreamWebPage(m_profile, this);
        m_page->setAudioMuted(true);
        if (QWebEngineSettings *settings = m_page->settings()) {
            settings->setAttribute(QWebEngineSettings::JavascriptEnabled, true);
            settings->setAttribute(QWebEngineSettings::JavascriptCanOpenWindows, false);
            settings->setAttribute(QWebEngineSettings::AllowRunningInsecureContent, true);
            settings->setAttribute(QWebEngineSettings::PlaybackRequiresUserGesture, false);
        }
        m_page->setLifecycleState(QWebEnginePage::LifecycleState::Active);

        const QString hook_script = QString::fromLatin1(kHookScriptSource)
            .replace(QStringLiteral("__ANISNIFF_TOKEN__"), m_token);
        const QString scan_script = QString::fromLatin1(kScanScriptSource)
            .replace(QStringLiteral("__ANISNIFF_TOKEN__"), m_token);
        insertScript(m_page,
                     QStringLiteral("ani_stream_sniff_hook"),
                     hook_script,
                     QWebEngineScript::DocumentCreation);
        insertScript(m_page,
                     QStringLiteral("ani_stream_sniff_scan"),
                     scan_script,
                     QWebEngineScript::DocumentReady);

        QObject::connect(m_page, &QWebEnginePage::loadFinished, this, [this](bool ok) {
            if (!ok) {
                m_load_failed = true;
            }
        });
        QObject::connect(m_page,
                         &QWebEnginePage::renderProcessTerminated,
                         this,
                         [this, generation = m_generation](QWebEnginePage::RenderProcessTerminationStatus,
                                                            int) {
                             QMetaObject::invokeMethod(this,
                                                       [this, generation]() {
                                                           if (m_active_job == nullptr
                                                               || m_generation != generation) {
                                                               return;
                                                           }
                                                           finishActive(false,
                                                                        false,
                                                                        QString(),
                                                                        QStringLiteral("WebView 渲染进程异常退出"));
                                                       },
                                                       Qt::QueuedConnection);
                         });

        m_deadline->start(job->timeout_ms);
        m_poll->start();
        m_page->setUrl(QUrl(job->page_url));
    }

    static void insertScript(QWebEnginePage *page,
                             const QString &name,
                             const QString &source,
                             QWebEngineScript::InjectionPoint point)
    {
        QWebEngineScript script;
        script.setName(name);
        script.setSourceCode(source);
        script.setInjectionPoint(point);
        script.setWorldId(QWebEngineScript::MainWorld);
        script.setRunsOnSubFrames(true);
        page->scripts().insert(script);
    }

    void handleInterceptedCandidate(quint64 generation,
                                    const QString &url,
                                    const QList<QPair<QString, QString>> &headers)
    {
        if (m_active_job == nullptr || generation != m_generation) {
            return;
        }
        considerDirectCandidate(url, headers);
    }

    void handleConsoleMessage(const QString &message)
    {
        if (m_active_job == nullptr || !isBridgeMessage(message)) {
            return;
        }
        const QByteArray payload = message.mid(m_token.size()).toUtf8();
        QJsonParseError error{};
        const QJsonDocument document = QJsonDocument::fromJson(payload, &error);
        if (error.error != QJsonParseError::NoError || !document.isObject()) {
            return;
        }
        const QJsonObject object = document.object();
        const QString kind = object.value(QStringLiteral("kind")).toString();
        const QString url = object.value(QStringLiteral("url")).toString();
        if (kind == QLatin1String("iframe")) {
            considerNestedCandidate(url);
        } else if (kind == QLatin1String("media") || kind == QLatin1String("playlist")) {
            considerDirectCandidate(url, QList<QPair<QString, QString>>());
        }
    }

    void considerDirectCandidate(const QString &raw,
                                 const QList<QPair<QString, QString>> &headers)
    {
        if (m_active_job == nullptr) {
            return;
        }
        const QString trimmed = raw.trimmed();
        if (trimmed.isEmpty() || trimmed.size() > kMaxUrlLength || isJunkUrl(trimmed)) {
            return;
        }
        const QUrl url(trimmed);
        if (!isHttpUrl(url)) {
            return;
        }
        finishActive(true, false, url.toString(), QString(), headers);
    }

    void considerNestedCandidate(const QString &raw)
    {
        if (m_active_job == nullptr) {
            return;
        }
        const QString trimmed = raw.trimmed();
        if (trimmed.isEmpty() || trimmed.size() > kMaxUrlLength) {
            return;
        }
        const QUrl direct(trimmed);
        if (isHttpUrl(direct) && hasMediaExtension(direct.path())) {
            considerDirectCandidate(trimmed, QList<QPair<QString, QString>>());
            return;
        }
        const QString found = extractNestedMediaUrl(trimmed);
        if (!found.isEmpty()) {
            considerDirectCandidate(found, QList<QPair<QString, QString>>());
        }
    }

    void finishActive(bool ok,
                      bool unavailable,
                      const QString &url,
                      const QString &error,
                      const QList<QPair<QString, QString>> &headers = QList<QPair<QString, QString>>())
    {
        if (m_active_job == nullptr) {
            return;
        }
        std::shared_ptr<SniffJob> job = m_active_job;
        m_active_job.reset();
        cleanupEngine();
        SniffOutcome outcome;
        outcome.ok = ok;
        outcome.unavailable = unavailable;
        outcome.url = url.toStdString();
        for (const auto &header : headers) {
            outcome.headers.emplace_back(header.first.toStdString(), header.second.toStdString());
        }
        outcome.error = error.toStdString();
        job->finish(std::move(outcome));
        QTimer::singleShot(0, this, [this]() { startNext(); });
    }

    void cleanupEngine()
    {
        if (m_deadline != nullptr) {
            m_deadline->stop();
        }
        if (m_poll != nullptr) {
            m_poll->stop();
        }
        if (m_page != nullptr) {
            QObject::disconnect(m_page, nullptr, this, nullptr);
            delete m_page;
            m_page = nullptr;
        }
        if (m_profile != nullptr) {
            m_profile->setUrlRequestInterceptor(nullptr);
            delete m_profile;
            m_profile = nullptr;
        }
        if (m_interceptor != nullptr) {
            delete m_interceptor;
            m_interceptor = nullptr;
        }
        m_token.clear();
        m_load_failed = false;
    }

    std::deque<std::shared_ptr<SniffJob>> m_queue;
    std::shared_ptr<SniffJob> m_active_job;
    QWebEngineProfile *m_profile = nullptr;
    SniffInterceptor *m_interceptor = nullptr;
    AniStreamWebPage *m_page = nullptr;
    QTimer *m_deadline = nullptr;
    QTimer *m_poll = nullptr;
    QString m_token;
    bool m_load_failed = false;
    quint64 m_generation = 0;
};

void SniffInterceptor::interceptRequest(QWebEngineUrlRequestInfo &info)
{
    if (m_owner == nullptr) {
        return;
    }
    const QUrl url = info.requestUrl();
    if (!isHttpUrl(url)) {
        return;
    }
    const QString text = url.toString();
    if (text.size() > kMaxUrlLength || isJunkUrl(text)) {
        return;
    }

    const QList<QPair<QString, QString>> captured = capturedRequestHeaders(info);
    for (const auto &header : m_headers) {
        const QString name = header.first.trimmed();
        const QString value = header.second.trimmed();
        if (name.isEmpty() || value.isEmpty()) {
            continue;
        }
        if (name.compare(QLatin1String("user-agent"), Qt::CaseInsensitive) == 0
            || name.compare(QLatin1String("host"), Qt::CaseInsensitive) == 0
            || name.compare(QLatin1String("content-length"), Qt::CaseInsensitive) == 0
            || name.compare(QLatin1String("range"), Qt::CaseInsensitive) == 0) {
            continue;
        }
        info.setHttpHeader(name.toLatin1(), value.toUtf8());
    }

    bool candidate = hasMediaExtension(url.path());
    if (!candidate && !isStaticAssetPath(url.path())) {
        const QHash<QByteArray, QByteArray> headers = info.httpHeaders();
        for (auto it = headers.cbegin(); it != headers.cend(); ++it) {
            if (it.key().toLower() == QByteArrayLiteral("range")) {
                const QByteArray range = it.value().trimmed().toLower();
                if (range.left(6) == QByteArrayLiteral("bytes=")) {
                    candidate = true;
                    break;
                }
            }
        }
    }
    if (candidate) {
        m_owner->postInterceptedCandidate(m_generation, text, captured);
    }
}

void AniStreamWebPage::javaScriptConsoleMessage(JavaScriptConsoleMessageLevel,
                                                const QString &message,
                                                int,
                                                const QString &)
{
    if (m_owner != nullptr && m_owner->isBridgeMessage(message)) {
        m_owner->postConsoleMessage(message);
    }
}

QWebEnginePage *AniStreamWebPage::createWindow(WebWindowType)
{
    return nullptr;
}

bool AniStreamWebPage::acceptNavigationRequest(const QUrl &url, NavigationType type, bool isMainFrame)
{
    const QString scheme = url.scheme().toLower();
    if (scheme != QLatin1String("http") && scheme != QLatin1String("https")
        && scheme != QLatin1String("about") && scheme != QLatin1String("blob")
        && scheme != QLatin1String("data")) {
        return false;
    }
    return QWebEnginePage::acceptNavigationRequest(url, type, isMainFrame);
}

StreamWebSniffer *g_sniffer = nullptr;

} // namespace

extern "C" void ani_stream_webview_initialize()
{
#if QT_VERSION < QT_VERSION_CHECK(6, 12, 0)
    static bool initialized = false;
    if (!initialized) {
        QtWebEngineQuick::initialize();
        initialized = true;
    }
#endif
}

extern "C" char *ani_stream_webview_sniff(const char *page_url,
                                          const char *headers_json,
                                          int timeout_ms)
{
    SniffOutcome failure;
    QCoreApplication *application = QCoreApplication::instance();
    if (application == nullptr) {
        failure.unavailable = true;
        failure.error = "WebView 缺少 Qt 事件循环";
        return outcomeJson(failure);
    }
    if (QThread::currentThread() == application->thread()) {
        failure.unavailable = true;
        failure.error = "不能在主线程同步等待 WebView 嗅探";
        return outcomeJson(failure);
    }

    const QUrl page(QString::fromUtf8(page_url != nullptr ? page_url : ""));
    if (!isHttpUrl(page)) {
        failure.unavailable = true;
        failure.error = "播放页地址无效";
        return outcomeJson(failure);
    }

    QString user_agent;
    QList<QPair<QString, QString>> request_headers;
    QJsonParseError parse_error{};
    const QJsonDocument headers_document =
        QJsonDocument::fromJson(QByteArray(headers_json != nullptr ? headers_json : ""), &parse_error);
    if (parse_error.error == QJsonParseError::NoError && headers_document.isArray()) {
        const QJsonArray headers = headers_document.array();
        for (qsizetype index = 0; index < headers.size(); ++index) {
            const QJsonArray pair = headers.at(index).toArray();
            if (pair.size() < 2) {
                continue;
            }
            const QString name = pair.at(0).toString().trimmed();
            const QString value = pair.at(1).toString().trimmed();
            if (name.isEmpty() || value.isEmpty()) {
                continue;
            }
            request_headers.append(qMakePair(name, value));
            if (name.compare(QLatin1String("user-agent"), Qt::CaseInsensitive) == 0) {
                user_agent = value;
            }
        }
    }

    auto job = std::make_shared<SniffJob>();
    job->page_url = page.toString();
    job->user_agent = user_agent;
    job->headers = request_headers;
    job->timeout_ms = timeout_ms > 0 ? timeout_ms : kDefaultTimeoutMs;
    const int effective_timeout = job->timeout_ms;

    const bool posted = QMetaObject::invokeMethod(
        application,
        [job]() {
            if (g_sniffer == nullptr) {
                g_sniffer = new StreamWebSniffer();
            }
            g_sniffer->enqueue(job);
        },
        Qt::QueuedConnection);
    if (!posted) {
        failure.unavailable = true;
        failure.error = "WebView 事件循环不可用";
        return outcomeJson(failure);
    }

    SniffOutcome outcome;
    {
        std::unique_lock<std::mutex> lock(job->mutex);
        const bool completed = job->cv.wait_for(
            lock,
            std::chrono::milliseconds(effective_timeout + kWaitMarginMs),
            [&job]() { return job->finished; });
        if (!completed) {
            job->abandoned.store(true, std::memory_order_relaxed);
            lock.unlock();
            SniffOutcome timeout_outcome;
            timeout_outcome.error = "WebView 嗅探没有响应";
            return outcomeJson(timeout_outcome);
        }
        outcome = job->outcome;
    }
    return outcomeJson(outcome);
}

extern "C" void ani_stream_webview_free(char *text)
{
    std::free(text);
}

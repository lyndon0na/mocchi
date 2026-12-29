#include "source_icon_provider.h"

#include <QBuffer>
#include <QImage>
#include <QImageReader>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QQuickAsyncImageProvider>
#include <QQuickImageResponse>
#include <QQuickTextureFactory>
#include <QQmlEngine>
#include <QRegularExpression>
#include <QStringList>
#include <QTimer>
#include <QUrl>

namespace {

constexpr qint64 MAX_SOURCE_ICON_BYTES = 2LL * 1024 * 1024;
constexpr int SOURCE_ICON_TIMEOUT_MS = 15000;

QImage placeholder_icon()
{
    QImage image(1, 1, QImage::Format_ARGB32);
    image.fill(Qt::transparent);
    return image;
}

bool is_http_url(const QUrl &url)
{
    const QString scheme = url.scheme();
    return url.isValid() && !url.host().isEmpty()
        && (scheme.compare(QStringLiteral("http"), Qt::CaseInsensitive) == 0
            || scheme.compare(QStringLiteral("https"), Qt::CaseInsensitive) == 0);
}

QSize bounded_icon_size(const QSize &source, const QSize &requested)
{
    if (!source.isValid() || source.isEmpty())
        return source;
    // 菜单图标没有显式 sourceSize 时也要有上限，避免把站点大图整张解码进显存。
    constexpr int kFallbackExtent = 64;
    const QSize limit = requested.isValid() && !requested.isEmpty()
        ? requested
        : QSize(kFallbackExtent, kFallbackExtent);
    if (source.width() <= limit.width() && source.height() <= limit.height())
        return source;
    return source.scaled(limit, Qt::KeepAspectRatio);
}

bool looks_like_html(const QByteArray &body)
{
    const QByteArray head = body.left(512).trimmed().toLower();
    return head.startsWith("<!doctype html") || head.startsWith("<html")
        || head.startsWith("<head") || head.contains("<link");
}

QString icon_href_from_html(const QByteArray &body)
{
    static const QRegularExpression linkTag(
        QStringLiteral("<link\\b[^>]*>"),
        QRegularExpression::CaseInsensitiveOption);
    static const QRegularExpression relAttr(
        QStringLiteral("\\srel\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s>]+))"),
        QRegularExpression::CaseInsensitiveOption);
    static const QRegularExpression hrefAttr(
        QStringLiteral("\\shref\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s>]+))"),
        QRegularExpression::CaseInsensitiveOption);

    const QString html = QString::fromUtf8(body);
    auto matches = linkTag.globalMatch(html);
    while (matches.hasNext()) {
        const QRegularExpressionMatch link = matches.next();
        const QRegularExpressionMatch rel = relAttr.match(link.captured(0));
        if (!rel.hasMatch())
            continue;
        const QString relValue =
            rel.captured(1) + rel.captured(2) + rel.captured(3);
        const QStringList tokens = relValue.toLower().simplified().split(
            QLatin1Char(' '), Qt::SkipEmptyParts);
        if (!tokens.contains(QStringLiteral("icon"))
            && !tokens.contains(QStringLiteral("apple-touch-icon")))
            continue;
        const QRegularExpressionMatch href = hrefAttr.match(link.captured(0));
        if (!href.hasMatch())
            continue;
        QString value =
            (href.captured(1) + href.captured(2) + href.captured(3)).trimmed();
        value.replace(QStringLiteral("&amp;"), QStringLiteral("&"));
        if (!value.isEmpty())
            return value;
    }
    return {};
}

class SourceIconResponse final : public QQuickImageResponse
{
public:
    SourceIconResponse()
        : m_image(placeholder_icon())
    {
        QTimer::singleShot(0, this, [this] { emit finished(); });
    }

    SourceIconResponse(const QUrl &url, const QSize &requestedSize)
        : m_requestedSize(requestedSize)
    {
        start_request(url);
    }

    ~SourceIconResponse() override
    {
        cancel();
    }

    QQuickTextureFactory *textureFactory() const override
    {
        return QQuickTextureFactory::textureFactoryForImage(m_image);
    }

    QString errorString() const override
    {
        return {};
    }

    void cancel() override
    {
        if (!m_reply)
            return;
        m_reply->disconnect(this);
        m_reply->abort();
        m_reply->deleteLater();
        m_reply = nullptr;
    }

private:
    void start_request(const QUrl &url)
    {
        QNetworkRequest request(url);
        request.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                             QNetworkRequest::NoLessSafeRedirectPolicy);
        request.setTransferTimeout(SOURCE_ICON_TIMEOUT_MS);
        request.setRawHeader("Accept", "image/*,*/*;q=0.8");

        m_reply = m_manager.get(request);
        connect(m_reply, &QNetworkReply::finished, this, &SourceIconResponse::finish);
        connect(m_reply, &QNetworkReply::downloadProgress, this,
                [this](qint64 received, qint64 total) {
                    if (m_reply
                        && (received > MAX_SOURCE_ICON_BYTES
                            || total > MAX_SOURCE_ICON_BYTES)) {
                        m_reply->abort();
                    }
                });
    }

    bool try_discover_icon(const QByteArray &body, const QUrl &base_url)
    {
        if (!m_allow_html_discovery)
            return false;
        const QString href = icon_href_from_html(body);
        if (href.isEmpty())
            return false;
        const QUrl resolved = base_url.resolved(QUrl(href));
        if (!is_http_url(resolved))
            return false;
        m_allow_html_discovery = false;
        start_request(resolved);
        return true;
    }

    void finish()
    {
        QNetworkReply *reply = m_reply;
        if (!reply)
            return;
        m_reply = nullptr;

        QImage image;
        const QVariant statusCode =
            reply->attribute(QNetworkRequest::HttpStatusCodeAttribute);
        const bool httpOk = !statusCode.isValid()
            || (statusCode.toInt() >= 200 && statusCode.toInt() < 300);
        const bool success = reply->error() == QNetworkReply::NoError && httpOk;
        const QUrl baseUrl = reply->url();
        const QString mediaType =
            reply->header(QNetworkRequest::ContentTypeHeader)
                .toString().section(QLatin1Char(';'), 0, 0).trimmed();
        const QByteArray body = success ? reply->readAll() : QByteArray();
        reply->deleteLater();

        if (!body.isEmpty()) {
            const bool html =
                mediaType.compare(QStringLiteral("text/html"),
                                  Qt::CaseInsensitive) == 0
                || mediaType.compare(QStringLiteral("application/xhtml+xml"),
                                     Qt::CaseInsensitive) == 0;
            if ((html || (m_allow_html_discovery && looks_like_html(body)))
                && try_discover_icon(body, baseUrl)) {
                return;
            }
            if (!html
                && !mediaType.startsWith(QStringLiteral("text/"),
                                         Qt::CaseInsensitive)) {
                QBuffer buffer;
                buffer.setData(body);
                buffer.open(QIODevice::ReadOnly);
                QImageReader reader(&buffer);
                reader.setAutoTransform(true);
                const QSize sourceSize = reader.size();
                const QSize scaledSize = bounded_icon_size(sourceSize, m_requestedSize);
                if (scaledSize != sourceSize)
                    reader.setScaledSize(scaledSize);
                image = reader.read();
                if (!image.isNull()) {
                    const QSize targetSize = bounded_icon_size(image.size(), m_requestedSize);
                    if (targetSize != image.size()) {
                        image = image.scaled(
                            targetSize, Qt::KeepAspectRatio, Qt::SmoothTransformation);
                    }
                }
            }
        }
        m_image = image.isNull() ? placeholder_icon() : image;
        emit finished();
    }

    QNetworkAccessManager m_manager;
    QNetworkReply *m_reply = nullptr;
    QImage m_image;
    QSize m_requestedSize;
    bool m_allow_html_discovery = true;
};

class SourceIconProvider final : public QQuickAsyncImageProvider
{
public:
    QQuickImageResponse *requestImageResponse(
        const QString &id, const QSize &requestedSize) override
    {
        const QString address =
            QUrl::fromPercentEncoding(id.toUtf8()).trimmed();
        const QUrl url(address);
        if (!is_http_url(url))
            return new SourceIconResponse;
        return new SourceIconResponse(url, requestedSize);
    }
};

} // namespace

extern "C" void mocchi_install_source_icon_provider(void *engine)
{
    if (!engine)
        return;
    auto *qml_engine = static_cast<QQmlEngine *>(engine);
    qml_engine->addImageProvider(QStringLiteral("sourceicon"),
                                 new SourceIconProvider);
}

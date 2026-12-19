#include "cover_palette.h"

#include <algorithm>
#include <cmath>
#include <vector>

#include <QBuffer>
#include <QImage>
#include <QImageReader>
#include <QMetaObject>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QPointer>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QThread>
#include <QUrl>

extern "C" void ani_install_cover_palette(void *engine)
{
    auto *qmlEngine = static_cast<QQmlApplicationEngine *>(engine);
    if (!qmlEngine)
        return;
    auto *sampler = new CoverPaletteSampler(qmlEngine->networkAccessManager(), qmlEngine);
    qmlEngine->rootContext()->setContextProperty(QStringLiteral("CoverPalette"), sampler);
}

CoverPaletteSampler::CoverPaletteSampler(QNetworkAccessManager *manager, QObject *parent)
    : QObject(parent), m_manager(manager)
{
}

void CoverPaletteSampler::sample(const QString &url)
{
    const QString trimmed = url.trimmed();
    if (trimmed.isEmpty()) {
        m_currentUrl.clear();
        emit sampled(QString(), QColor(), QColor(), false);
        return;
    }
    m_currentUrl = trimmed;
    const auto cached = m_cache.constFind(trimmed);
    if (cached != m_cache.constEnd() && cached->ok) {
        emit sampled(trimmed, cached->primary, cached->secondary, true);
        return;
    }
    if (m_pending.contains(trimmed))
        return;
    if (!m_manager) {
        emit sampled(trimmed, QColor(), QColor(), false);
        return;
    }

    m_pending.insert(trimmed);
    QNetworkRequest request{QUrl(trimmed)};
    request.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                         QNetworkRequest::NoLessSafeRedirectPolicy);
    request.setAttribute(QNetworkRequest::CacheLoadControlAttribute,
                         QNetworkRequest::PreferCache);
    QNetworkReply *reply = m_manager->get(request);
    connect(reply, &QNetworkReply::finished, this, [this, reply, trimmed]() {
        handleReply(trimmed, reply);
    });
}

void CoverPaletteSampler::handleReply(const QString &url, QNetworkReply *reply)
{
    reply->deleteLater();
    m_pending.remove(url);
    const int status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
    const QByteArray bytes = reply->readAll();
    if (reply->error() != QNetworkReply::NoError || (status != 0 && status != 200)
        || bytes.isEmpty()) {
        deliver(url, Palette());
        return;
    }

    QPointer<CoverPaletteSampler> self(this);
    QThread *thread = QThread::create([self, url, bytes]() {
        const Palette palette = computePalette(bytes);
        if (!self)
            return;
        QMetaObject::invokeMethod(
            self,
            [self, url, palette]() {
                if (!self)
                    return;
                if (palette.ok)
                    self->m_cache.insert(url, palette);
                self->deliver(url, palette);
            },
            Qt::QueuedConnection);
    });
    connect(thread, &QThread::finished, thread, &QObject::deleteLater);
    thread->start();
}

void CoverPaletteSampler::deliver(const QString &url, const Palette &palette)
{
    if (url != m_currentUrl)
        return;
    emit sampled(url, palette.primary, palette.secondary, palette.ok);
}

CoverPaletteSampler::Palette CoverPaletteSampler::computePalette(const QByteArray &bytes)
{
    Palette result;
    QByteArray data = bytes;
    QBuffer buffer(&data);
    buffer.open(QIODevice::ReadOnly);
    QImageReader reader(&buffer);
    reader.setDecideFormatFromContent(true);
    const QSize size = reader.size();
    if (size.isValid()) {
        QSize scaled = size;
        if (scaled.width() > 48 || scaled.height() > 48)
            scaled.scale(48, 48, Qt::KeepAspectRatio);
        reader.setScaledSize(scaled);
    }
    QImage image = reader.read();
    if (image.isNull())
        image = QImage::fromData(bytes);
    if (image.isNull())
        return result;
    if (image.width() > 48 || image.height() > 48) {
        image = image.scaled(48, 48, Qt::KeepAspectRatio, Qt::SmoothTransformation);
    }
    image = image.convertToFormat(QImage::Format_RGBA8888);

    struct Bucket {
        double weight = 0;
        double r = 0;
        double g = 0;
        double b = 0;
    };
    QHash<int, Bucket> buckets;
    for (int y = 0; y < image.height(); ++y) {
        const uchar *line = image.constScanLine(y);
        for (int x = 0; x < image.width(); ++x) {
            const int r = line[x * 4];
            const int g = line[x * 4 + 1];
            const int b = line[x * 4 + 2];
            const int a = line[x * 4 + 3];
            if (a < 128)
                continue;
            const int mx = std::max({r, g, b});
            const int mn = std::min({r, g, b});
            const double saturation = mx == 0 ? 0.0 : double(mx - mn) / mx;
            double weight = 0.35 + saturation;
            if (mx < 28)
                weight *= 0.25;
            if (mn > 232)
                weight *= 0.15;
            const int key = ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4);
            Bucket &bucket = buckets[key];
            bucket.weight += weight;
            bucket.r += r * weight;
            bucket.g += g * weight;
            bucket.b += b * weight;
        }
    }
    if (buckets.isEmpty())
        return result;

    std::vector<Bucket> list;
    list.reserve(static_cast<size_t>(buckets.size()));
    for (const Bucket &bucket : buckets)
        list.push_back(bucket);
    std::sort(list.begin(), list.end(), [](const Bucket &left, const Bucket &right) {
        return left.weight > right.weight;
    });

    const auto colorOf = [](const Bucket &bucket) {
        const auto channel = [&](double sum) {
            return std::clamp(sum / bucket.weight / 255.0, 0.0, 1.0);
        };
        return QColor::fromRgbF(channel(bucket.r), channel(bucket.g), channel(bucket.b));
    };

    const QColor primary = colorOf(list.front());
    QColor secondary;
    bool found = false;
    for (size_t index = 1; index < list.size(); ++index) {
        const QColor candidate = colorOf(list[index]);
        const double dr = candidate.redF() - primary.redF();
        const double dg = candidate.greenF() - primary.greenF();
        const double db = candidate.blueF() - primary.blueF();
        if (std::sqrt(dr * dr + dg * dg + db * db) > 0.30) {
            secondary = candidate;
            found = true;
            break;
        }
    }
    if (!found) {
        float hue = 0;
        float saturation = 0;
        float value = 0;
        float alpha = 0;
        primary.getHsvF(&hue, &saturation, &value, &alpha);
        if (hue < 0 || saturation < 0.05f) {
            secondary = primary;
        } else {
            secondary = QColor::fromHsvF(
                std::fmod(hue + 0.35f, 1.0f),
                std::clamp(saturation, 0.25f, 0.75f),
                std::clamp(value * 0.85f, 0.25f, 0.85f));
        }
    }
    result.primary = primary;
    result.secondary = secondary;
    result.ok = true;
    return result;
}

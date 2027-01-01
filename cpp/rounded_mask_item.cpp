#include "rounded_mask_item.h"

#include <QCache>
#include <QHash>
#include <QMutex>
#include <QMutexLocker>
#include <QPainter>
#include <QQuickWindow>
#include <QRunnable>
#include <QSGTexture>
#include <QSGTextureProvider>
#include <qqml.h>

#include <memory>

namespace {

constexpr int kMaxMaskExtent = 8192;

QString maskKey(int width, int height, int radius)
{
    return QStringLiteral("%1x%2/%3").arg(width).arg(height).arg(radius);
}

QMutex maskImageCacheMutex;
QCache<QString, QImage> maskImageCache;
bool maskImageCacheInitialized = false;

struct SharedMaskTexture;

QMutex maskTextureCacheMutex;
QHash<QString, std::weak_ptr<SharedMaskTexture>> maskTextureCache;

QImage sharedMaskImage(int width, int height, int radius)
{
    const QString key = maskKey(width, height, radius);
    QMutexLocker locker(&maskImageCacheMutex);
    if (!maskImageCacheInitialized) {
        // 遮罩可能因为窗口布局前的临时尺寸而很大（例如卡片初始宽度等于整页），
        // 预算过小会导致 QCache 拒绝插入并让每张卡片各持有一份大 QImage。
        maskImageCache.setMaxCost(64 * 1024);
        maskImageCacheInitialized = true;
    }
    if (const QImage *cached = maskImageCache.object(key))
        return *cached;

    QImage image(width, height, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::transparent);
    QPainter painter(&image);
    painter.setRenderHint(QPainter::Antialiasing, true);
    painter.setPen(Qt::NoPen);
    painter.setBrush(Qt::white);
    const int r = qBound(0, radius, qMin(width, height) / 2);
    if (r > 0)
        painter.drawRoundedRect(QRectF(0, 0, width, height), r, r);
    else
        painter.fillRect(image.rect(), Qt::white);
    painter.end();

    const int cost = qMax(1, image.sizeInBytes() / 1024);
    maskImageCache.insert(key, new QImage(image), cost);
    return image;
}

struct SharedMaskTexture {
    QPointer<QQuickWindow> window;
    QSGTexture *texture = nullptr;

    ~SharedMaskTexture()
    {
        if (!texture)
            return;
        QSGTexture *old = texture;
        texture = nullptr;
        if (window) {
            window->scheduleRenderJob(
                QRunnable::create([old]() { delete old; }),
                QQuickWindow::BeforeSynchronizingStage);
        } else {
            delete old;
        }
    }
};

std::shared_ptr<SharedMaskTexture> acquireMaskTexture(
    QQuickWindow *window,
    int width,
    int height,
    int radius,
    const QImage &image)
{
    const QString baseKey = maskKey(width, height, radius);
    const QString key = QStringLiteral("%1:%2").arg(
        reinterpret_cast<quintptr>(window), 0, 16).arg(baseKey);

    QMutexLocker locker(&maskTextureCacheMutex);
    if (auto existing = maskTextureCache.value(key).lock()) {
        if (existing->window == window && existing->texture)
            return existing;
    }
    auto shared = std::make_shared<SharedMaskTexture>();
    shared->window = window;
    shared->texture = window->createTextureFromImage(image);
    if (!shared->texture)
        return nullptr;
    shared->texture->setFiltering(QSGTexture::Linear);
    shared->texture->setMipmapFiltering(QSGTexture::None);
    shared->texture->setHorizontalWrapMode(QSGTexture::ClampToEdge);
    shared->texture->setVerticalWrapMode(QSGTexture::ClampToEdge);
    maskTextureCache.insert(key, shared);
    return shared;
}

} // namespace

extern "C" void mocchi_clear_rounded_mask_cache()
{
    {
        QMutexLocker locker(&maskImageCacheMutex);
        maskImageCache.clear();
    }
    {
        QMutexLocker locker(&maskTextureCacheMutex);
        for (auto it = maskTextureCache.begin(); it != maskTextureCache.end();) {
            if (it.value().expired())
                it = maskTextureCache.erase(it);
            else
                ++it;
        }
    }
}

class RoundedMaskTextureProvider final : public QSGTextureProvider
{
public:
    explicit RoundedMaskTextureProvider(RoundedMaskItem *item)
        : m_item(item)
    {
    }

    QSGTexture *texture() const override
    {
        return const_cast<RoundedMaskTextureProvider *>(this)->ensureTexture();
    }

    void invalidate()
    {
        m_dirty = true;
        emit textureChanged();
    }

private:
    QSGTexture *ensureTexture()
    {
        if (!m_item)
            return nullptr;
        if (!m_dirty && m_shared && m_shared->texture)
            return m_shared->texture;
        QQuickWindow *window = m_item->window();
        if (!window)
            return nullptr;
        int width = qBound(1, m_item->m_pixelWidth, kMaxMaskExtent);
        int height = qBound(1, m_item->m_pixelHeight, kMaxMaskExtent);
        int radius = qBound(0, m_item->m_radius, qMin(width, height) / 2);
        const QString key = maskKey(width, height, radius);
        if (!m_shared || m_key != key || m_shared->window != window) {
            // 只在真正渲染时按最终尺寸生成遮罩；属性变化时不再为每个 QML
            // 实例预先分配 QImage（尤其是布局稳定前的整页宽度尺寸）。
            const QImage image = sharedMaskImage(width, height, radius);
            m_shared = acquireMaskTexture(window, width, height, radius, image);
            m_key = key;
        }
        m_dirty = false;
        return m_shared ? m_shared->texture : nullptr;
    }

    RoundedMaskItem *m_item = nullptr;
    std::shared_ptr<SharedMaskTexture> m_shared;
    QString m_key;
    bool m_dirty = true;
};

extern "C" void mocchi_install_rounded_mask_item(void *engine)
{
    Q_UNUSED(engine);
    qmlRegisterType<RoundedMaskItem>("io.mocchi.mask", 1, 0, "RoundedMask");
}

RoundedMaskItem::RoundedMaskItem(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents, false);
    m_provider = new RoundedMaskTextureProvider(this);
    connect(this, &QQuickItem::windowChanged, this, [this](QQuickWindow *) {
        if (m_provider)
            m_provider->invalidate();
    });
    connect(this, &RoundedMaskItem::maskChanged, this, [this]() {
        if (m_provider)
            m_provider->invalidate();
    });
}

RoundedMaskItem::~RoundedMaskItem()
{
    delete m_provider;
}

QSGTextureProvider *RoundedMaskItem::textureProvider() const
{
    return m_provider;
}

void RoundedMaskItem::setPixelWidth(int value)
{
    value = qBound(1, value, kMaxMaskExtent);
    if (m_pixelWidth == value)
        return;
    m_pixelWidth = value;
    emit maskChanged();
}

void RoundedMaskItem::setPixelHeight(int value)
{
    value = qBound(1, value, kMaxMaskExtent);
    if (m_pixelHeight == value)
        return;
    m_pixelHeight = value;
    emit maskChanged();
}

void RoundedMaskItem::setRadius(int value)
{
    value = qMax(0, value);
    if (m_radius == value)
        return;
    m_radius = value;
    emit maskChanged();
}

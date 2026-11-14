#include "image_cache.h"

#include <QDir>
#include <QNetworkAccessManager>
#include <QNetworkDiskCache>
#include <QQmlApplicationEngine>
#include <QQmlEngine>
#include <QQmlNetworkAccessManagerFactory>
#include <QStandardPaths>

namespace {

constexpr qint64 MAX_CACHE_BYTES = 256LL * 1024 * 1024;

QString cache_directory()
{
    QString root = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation);
    if (root.isEmpty())
        root = QDir::homePath() + QStringLiteral("/.cache");
    const QString path = root + QStringLiteral("/ani-qt/qml-network");
    QDir().mkpath(path);
    return path;
}

class ImageCacheAccessManagerFactory final : public QQmlNetworkAccessManagerFactory
{
public:
    QNetworkAccessManager *create(QObject *parent) override
    {
        auto *manager = new QNetworkAccessManager(parent);
        auto *cache = new QNetworkDiskCache(manager);
        cache->setCacheDirectory(cache_directory());
        cache->setMaximumCacheSize(MAX_CACHE_BYTES);
        manager->setCache(cache);
        return manager;
    }
};

} // namespace

extern "C" void ani_install_image_cache(void *engine)
{
    if (!engine)
        return;
    static ImageCacheAccessManagerFactory factory;
    static_cast<QQmlEngine *>(static_cast<QQmlApplicationEngine *>(engine))
        ->setNetworkAccessManagerFactory(&factory);
}

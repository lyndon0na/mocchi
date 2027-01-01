#include "image_cache.h"
#include "rounded_mask_item.h"
#include "xdg.h"

#include <QDir>
#include <QNetworkAccessManager>
#include <QNetworkDiskCache>
#include <QQmlApplicationEngine>
#include <QQmlEngine>
#include <QPointer>
#include <QQmlNetworkAccessManagerFactory>

#include <dlfcn.h>

#ifdef __GLIBC__
#include <malloc.h>
#endif

namespace {

constexpr qint64 MAX_CACHE_BYTES = 256LL * 1024 * 1024;

QString cache_directory()
{
    const QString path = QDir(MocchiXdg::cacheHome()).filePath(QStringLiteral("mocchi/qml-network"));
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

namespace {
QPointer<QQmlEngine> g_qmlEngine;
}

extern "C" void mocchi_install_image_cache(void *engine)
{
    if (!engine)
        return;
    static ImageCacheAccessManagerFactory factory;
    auto *qml_engine =
        static_cast<QQmlEngine *>(static_cast<QQmlApplicationEngine *>(engine));
    g_qmlEngine = qml_engine;
    qml_engine->setNetworkAccessManagerFactory(&factory);
}

// 页面卸载后 Qt Quick 仍会无条件保留解码过的图片/纹理；路由切换稳定后
// 清掉不再被引用的条目。这里只做较轻的图片与遮罩缓存清理，避免在点击或
// 转场期间打断渲染。
extern "C" void mocchi_purge_image_cache()
{
    // QQuickPixmap::purgeCache 是 Qt Quick 导出的私有符号；不直接包含私有头，
    // 避免构建依赖 Qt 私有开发头路径。符号缺失时保持原有缓存行为。
    using PurgeFn = void (*)();
    static const PurgeFn purge = reinterpret_cast<PurgeFn>(
        dlsym(RTLD_DEFAULT, "_ZN12QQuickPixmap10purgeCacheEv"));
    if (purge)
        purge();
    mocchi_clear_rounded_mask_cache();
}

// 较重的 QML 垃圾回收与堆裁剪，只适合在页面稳定空闲或窗口失焦后执行。
extern "C" void mocchi_trim_memory()
{
    if (g_qmlEngine)
        g_qmlEngine->collectGarbage();
#ifdef __GLIBC__
    malloc_trim(0);
#endif
}

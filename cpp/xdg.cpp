#include "xdg.h"

#include <QByteArray>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QtGlobal>

#ifdef Q_OS_UNIX
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace {

QString absoluteEnv(const char *name)
{
    const QByteArray value = qgetenv(name);
    if (value.isEmpty())
        return QString();
    const QString path = QFile::decodeName(value);
    if (path.isEmpty() || !QDir::isAbsolutePath(path))
        return QString();
    return QDir::cleanPath(path);
}

QString fallbackRoot()
{
    QString root = QDir::tempPath();
    if (!QDir::isAbsolutePath(root))
        root = QStringLiteral("/tmp");
#ifdef Q_OS_UNIX
    return QDir(root).filePath(
        QStringLiteral("mocchi-%1").arg(static_cast<qulonglong>(::geteuid())));
#else
    return QDir(root).filePath(QStringLiteral("mocchi"));
#endif
}

QString resolveHome(const char *envName, const QString &defaultSuffix)
{
    const QString xdg = absoluteEnv(envName);
    if (!xdg.isEmpty())
        return xdg;
    const QString home = absoluteEnv("HOME");
    if (!home.isEmpty())
        return QDir(home).filePath(defaultSuffix);
    return QDir(fallbackRoot()).filePath(defaultSuffix);
}

} // namespace

QString MocchiXdg::configHome()
{
    return resolveHome("XDG_CONFIG_HOME", QStringLiteral(".config"));
}

QString MocchiXdg::cacheHome()
{
    return resolveHome("XDG_CACHE_HOME", QStringLiteral(".cache"));
}

QString MocchiXdg::runtimeDir()
{
    const QString path = absoluteEnv("XDG_RUNTIME_DIR");
    if (path.isEmpty())
        return QString();
#ifdef Q_OS_UNIX
    struct stat info {};
    const QByteArray encoded = QFile::encodeName(path);
    if (::lstat(encoded.constData(), &info) != 0)
        return QString();
    if (!S_ISDIR(info.st_mode) || info.st_uid != ::geteuid()
        || (info.st_mode & 0777) != 0700) {
        return QString();
    }
#else
    if (!QFileInfo(path).isDir())
        return QString();
#endif
    return path;
}

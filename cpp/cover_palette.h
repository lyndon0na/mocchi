#pragma once

#include <QByteArray>
#include <QColor>
#include <QHash>
#include <QObject>
#include <QSet>
#include <QString>

class QNetworkAccessManager;
class QNetworkReply;

extern "C" void mocchi_install_cover_palette(void *engine);

// 异步下载封面并采样主色 / 辅色，结果通过信号交回 QML。
// 与 QML 图片共用引擎的 QNetworkAccessManager 与磁盘缓存。
class CoverPaletteSampler : public QObject
{
    Q_OBJECT

public:
    explicit CoverPaletteSampler(QNetworkAccessManager *manager, QObject *parent = nullptr);

    Q_INVOKABLE void sample(const QString &url);

signals:
    void sampled(const QString &url, const QColor &primary, const QColor &secondary, bool ok);

private:
    struct Palette {
        QColor primary;
        QColor secondary;
        bool ok = false;
    };

    static Palette computePalette(const QByteArray &bytes);
    void handleReply(const QString &url, QNetworkReply *reply);
    void deliver(const QString &url, const Palette &palette);
    void loadCache();
    void scheduleSaveCache();
    void saveCache();

    QNetworkAccessManager *m_manager;
    QString m_currentUrl;
    QHash<QString, Palette> m_cache;
    QSet<QString> m_pending;
    bool m_saveScheduled = false;
};

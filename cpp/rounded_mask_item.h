#pragma once

#include <QImage>
#include <QPointer>
#include <QQuickItem>
#include <QString>

class RoundedMaskTextureProvider;

// 供 MultiEffect.maskSource 使用的圆角/圆形遮罩纹理提供者。
// 不再为每张图片创建带 4x MSAA 的离屏 layer，而是按物理尺寸生成并共享
// 同一张遮罩纹理；填充形状仍由 radius 决定，圆形头像传入 width / 2 即可。
class RoundedMaskItem : public QQuickItem
{
    Q_OBJECT
    Q_PROPERTY(int pixelWidth READ pixelWidth WRITE setPixelWidth NOTIFY maskChanged)
    Q_PROPERTY(int pixelHeight READ pixelHeight WRITE setPixelHeight NOTIFY maskChanged)
    Q_PROPERTY(int radius READ radius WRITE setRadius NOTIFY maskChanged)

public:
    explicit RoundedMaskItem(QQuickItem *parent = nullptr);
    ~RoundedMaskItem() override;

    int pixelWidth() const { return m_pixelWidth; }
    int pixelHeight() const { return m_pixelHeight; }
    int radius() const { return m_radius; }
    void setPixelWidth(int value);
    void setPixelHeight(int value);
    void setRadius(int value);

    bool isTextureProvider() const override { return true; }
    QSGTextureProvider *textureProvider() const override;

signals:
    void maskChanged();

private:
    void rebuildImage();
    const QImage &maskImage() const { return m_image; }
    void clearMaskImage() { m_image = QImage(); }

    QPointer<RoundedMaskTextureProvider> m_provider;
    QImage m_image;
    int m_pixelWidth = 1;
    int m_pixelHeight = 1;
    int m_radius = 0;

    friend class RoundedMaskTextureProvider;
};

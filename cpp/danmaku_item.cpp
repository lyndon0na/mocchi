#include "danmaku_item.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cfloat>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

#include <QtCore/QHash>
#include <QtCore/QHashFunctions>
#include <QtCore/QRunnable>
#include <QtCore/QThreadPool>
#include <QtCore/QTimer>
#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtCore/QJsonObject>
#include <QtGui/QColor>
#include <QtGui/QFont>
#include <QtGui/QFontDatabase>
#include <QtGui/QFontMetricsF>
#include <QtGui/QGlyphRun>
#include <QtGui/QGuiApplication>
#include <QtGui/QImage>
#include <QtGui/QMatrix4x4>
#include <QtGui/QRawFont>
#include <QtGui/QTextLayout>
#include <QtGui/QTextLine>
#include <QtGui/QTextOption>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGGeometry>
#include <QtQuick/QSGGeometryNode>
#include <QtQuick/QSGMaterial>
#include <QtQuick/QSGMaterialShader>
#include <QtQuick/QSGNode>
#include <QtQuick/QSGTextNode>
#include <QtQuick/QSGTexture>

namespace {

using SteadyClock = std::chrono::steady_clock;

qint64 steadyNowNs()
{
    return std::chrono::duration_cast<std::chrono::nanoseconds>(
               SteadyClock::now().time_since_epoch())
        .count();
}

constexpr double kPositionResyncThresholdSeconds = 0.5;

quint32 readU32(const uchar *bytes)
{
    return static_cast<quint32>(bytes[0])
        | (static_cast<quint32>(bytes[1]) << 8)
        | (static_cast<quint32>(bytes[2]) << 16)
        | (static_cast<quint32>(bytes[3]) << 24);
}

float readF32(const uchar *bytes)
{
    const quint32 bits = readU32(bytes);
    float value = 0.0f;
    std::memcpy(&value, &bits, sizeof(value));
    return value;
}

struct LayoutItem {
    quint32 startMs = 0;
    quint32 endMs = 0;
    float x = 0.0f;
    float y = 0.0f;
    float width = 0.0f;
    float fontPx = 0.0f;
    float speed = 0.0f;
    quint32 textOffset = 0;
    quint32 textLength = 0;
    quint32 colorRgb = 0xFFFFFF;
    quint8 mode = 0;
};

struct TextSlot {
    QSGTextNode *node = nullptr;
    int itemIndex = -1;
    QString text;
    float fontPx = 0.0f;
    QColor color;
    double lastX = std::numeric_limits<double>::quiet_NaN();
    double lastY = std::numeric_limits<double>::quiet_NaN();
    std::unique_ptr<QTextLayout> layout;
};

class DanmakuRootNode : public QSGNode
{
public:
    DanmakuRootNode() = default;

    ~DanmakuRootNode() override
    {
        for (const auto &slot : textSlots) {
            if (!slot || !slot->node)
                continue;
            if (slot->node->parent())
                removeChildNode(slot->node);
            delete slot->node;
        }
    }

    void setLayout(const QByteArray &data)
    {
        releaseAllSlots();
        items.clear();
        textBlob.clear();
        revision = 0;
        slotByItem.clear();
        itemGeneration.clear();
        active.clear();
        cursor = 0;
        lastTime = -1.0;
        generation = 0;

        if (data.size() < 32)
            return;
        const auto *bytes = reinterpret_cast<const uchar *>(data.constData());
        if (std::memcmp(bytes, "DMK1", 4) != 0)
            return;
        const quint16 version = static_cast<quint16>(bytes[4])
            | (static_cast<quint16>(bytes[5]) << 8);
        if (version != 1)
            return;
        revision = readU32(bytes + 8);
        const quint32 itemCount = readU32(bytes + 24);
        const quint32 textBytes = readU32(bytes + 28);
        const quint64 expected = 32ULL + static_cast<quint64>(itemCount) * 44ULL + textBytes;
        if (expected > static_cast<quint64>(data.size()))
            return;

        items.reserve(itemCount);
        const uchar *itemBytes = bytes + 32;
        for (quint32 index = 0; index < itemCount; ++index) {
            const uchar *entry = itemBytes + static_cast<size_t>(index) * 44;
            LayoutItem item;
            item.startMs = readU32(entry + 0);
            item.endMs = readU32(entry + 4);
            item.x = readF32(entry + 8);
            item.y = readF32(entry + 12);
            item.width = readF32(entry + 16);
            item.fontPx = readF32(entry + 20);
            item.speed = readF32(entry + 24);
            item.textOffset = readU32(entry + 28);
            item.textLength = readU32(entry + 32);
            item.colorRgb = readU32(entry + 36);
            item.mode = entry[40];
            if (static_cast<quint64>(item.textOffset) + item.textLength > textBytes) {
                items.clear();
                return;
            }
            items.push_back(item);
        }
        const char *textStart = reinterpret_cast<const char *>(itemBytes + static_cast<size_t>(itemCount) * 44);
        textBlob = QByteArray(textStart, static_cast<int>(textBytes));
        slotByItem.assign(items.size(), -1);
        itemGeneration.assign(items.size(), 0);
    }

    void releaseSlot(int slotIndex)
    {
        if (slotIndex < 0 || slotIndex >= static_cast<int>(textSlots.size()))
            return;
        TextSlot &slot = *textSlots[static_cast<size_t>(slotIndex)];
        if (slot.itemIndex >= 0 && slot.itemIndex < static_cast<int>(slotByItem.size()))
            slotByItem[static_cast<size_t>(slot.itemIndex)] = -1;
        slot.itemIndex = -1;
        slot.text.clear();
        slot.layout.reset();
        slot.lastX = std::numeric_limits<double>::quiet_NaN();
        slot.lastY = std::numeric_limits<double>::quiet_NaN();
        if (slot.node && slot.node->parent())
            removeChildNode(slot.node);
        freeSlots.push_back(slotIndex);
    }

    void releaseAllSlots()
    {
        freeSlots.clear();
        for (int index = 0; index < static_cast<int>(textSlots.size()); ++index) {
            TextSlot &slot = *textSlots[static_cast<size_t>(index)];
            slot.itemIndex = -1;
            slot.text.clear();
            slot.layout.reset();
            slot.lastX = std::numeric_limits<double>::quiet_NaN();
            slot.lastY = std::numeric_limits<double>::quiet_NaN();
            if (slot.node && slot.node->parent())
                removeChildNode(slot.node);
            freeSlots.push_back(index);
        }
    }

    int acquireSlot(QQuickWindow *window, qreal viewportWidth, qreal viewportHeight)
    {
        int slotIndex = -1;
        if (!freeSlots.empty()) {
            slotIndex = freeSlots.back();
            freeSlots.pop_back();
        } else {
            auto slot = std::make_unique<TextSlot>();
            slot->node = window->createTextNode();
            if (!slot->node)
                return -1;
            slot->node->setRenderType(QSGTextNode::QtRendering);
            slot->node->setTextStyle(QSGTextNode::Outline);
            slot->node->setStyleColor(QColor(0, 0, 0, 204));
            slot->node->setFiltering(QSGTexture::Linear);
            slot->node->setViewport(QRectF(0.0, 0.0, viewportWidth, viewportHeight));
            slotIndex = static_cast<int>(textSlots.size());
            textSlots.push_back(std::move(slot));
        }
        TextSlot &slot = *textSlots[static_cast<size_t>(slotIndex)];
        if (slot.node) {
            slot.node->setViewport(QRectF(0.0, 0.0, viewportWidth, viewportHeight));
            if (!slot.node->parent())
                appendChildNode(slot.node);
        }
        return slotIndex;
    }

    void assignSlot(int slotIndex, int itemIndex)
    {
        TextSlot &slot = *textSlots[static_cast<size_t>(slotIndex)];
        const LayoutItem &item = items[static_cast<size_t>(itemIndex)];
        const QString text = QString::fromUtf8(
            textBlob.constData() + item.textOffset,
            static_cast<int>(item.textLength));
        const int pixelSize = std::max(1, qRound(item.fontPx));
        const QColor color = QColor::fromRgb(item.colorRgb & 0x00FFFFFF);

        if (slot.text != text || qRound(slot.fontPx) != pixelSize || slot.color != color) {
            QFont font = QGuiApplication::font();
            font.setPixelSize(pixelSize);
            font.setWeight(QFont::Medium);
            auto layout = std::make_unique<QTextLayout>(text, font);
            QTextOption option;
            option.setWrapMode(QTextOption::NoWrap);
            layout->setTextOption(option);
            layout->beginLayout();
            QTextLine line = layout->createLine();
            if (line.isValid())
                line.setLineWidth(1.0e9);
            layout->endLayout();

            if (slot.node) {
                slot.node->setColor(color);
                slot.node->setTextStyle(QSGTextNode::Outline);
                slot.node->setStyleColor(QColor(0, 0, 0, 204));
                slot.node->setRenderType(QSGTextNode::QtRendering);
                slot.node->clear();
                slot.node->addTextLayout(QPointF(0.0, 0.0), layout.get());
            }
            slot.text = text;
            slot.fontPx = static_cast<float>(pixelSize);
            slot.color = color;
            slot.layout = std::move(layout);
            slot.lastX = std::numeric_limits<double>::quiet_NaN();
            slot.lastY = std::numeric_limits<double>::quiet_NaN();
        }
        slot.itemIndex = itemIndex;
        slotByItem[static_cast<size_t>(itemIndex)] = slotIndex;
    }

    void updateActive(double time, double width, double height)
    {
        if (viewportWidth != width || viewportHeight != height) {
            viewportWidth = width;
            viewportHeight = height;
            for (const auto &slot : textSlots) {
                if (slot && slot->node)
                    slot->node->setViewport(QRectF(0.0, 0.0, width, height));
            }
        }
        const double timeMs = time * 1000.0;
        if (lastTime < 0.0 || time < lastTime - 0.6 || time > lastTime + 2.0) {
            active.clear();
            const auto upper = std::upper_bound(
                items.begin(), items.end(), timeMs + 1.0e-6,
                [](double value, const LayoutItem &item) {
                    return value < static_cast<double>(item.startMs);
                });
            cursor = static_cast<int>(upper - items.begin());
            for (int index = 0; index < cursor; ++index) {
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active.push_back(index);
            }
        } else {
            while (cursor < static_cast<int>(items.size())
                   && static_cast<double>(items[static_cast<size_t>(cursor)].startMs) <= timeMs) {
                const int index = cursor++;
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active.push_back(index);
            }
            size_t kept = 0;
            for (int index : active) {
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active[kept++] = index;
            }
            active.resize(kept);
        }
        lastTime = time;

        ++generation;
        if (generation == 0) {
            std::fill(itemGeneration.begin(), itemGeneration.end(), 0);
            generation = 1;
        }
        for (int index : active) {
            if (index >= 0 && index < static_cast<int>(itemGeneration.size()))
                itemGeneration[static_cast<size_t>(index)] = generation;
        }
        for (int index = 0; index < static_cast<int>(textSlots.size()); ++index) {
            TextSlot &slot = *textSlots[static_cast<size_t>(index)];
            if (slot.itemIndex < 0)
                continue;
            if (slot.itemIndex >= static_cast<int>(itemGeneration.size())
                || itemGeneration[static_cast<size_t>(slot.itemIndex)] != generation) {
                releaseSlot(index);
            }
        }

        for (int index : active) {
            const LayoutItem &item = items[static_cast<size_t>(index)];
            int slotIndex = index < static_cast<int>(slotByItem.size())
                ? slotByItem[static_cast<size_t>(index)]
                : -1;
            if (slotIndex < 0) {
                slotIndex = acquireSlot(window, width, height);
                if (slotIndex < 0)
                    continue;
                assignSlot(slotIndex, index);
            }
            TextSlot &slot = *textSlots[static_cast<size_t>(slotIndex)];
            const bool scrolling = item.mode == 0;
            const double x = scrolling
                ? static_cast<double>(width)
                    - static_cast<double>(item.speed) * (time - static_cast<double>(item.startMs) / 1000.0)
                : static_cast<double>(item.x);
            const double y = static_cast<double>(item.y);
            if (slot.lastX != x || slot.lastY != y) {
                QMatrix4x4 matrix;
                matrix.translate(static_cast<float>(x), static_cast<float>(y));
                slot.node->setMatrix(matrix);
                slot.lastX = x;
                slot.lastY = y;
            }
        }
    }

    QQuickWindow *window = nullptr;
    std::vector<LayoutItem> items;
    QByteArray textBlob;
    quint32 revision = 0;
    std::vector<std::unique_ptr<TextSlot>> textSlots;
    std::vector<int> freeSlots;
    std::vector<int> slotByItem;
    std::vector<quint32> itemGeneration;
    std::vector<int> active;
    int cursor = 0;
    double lastTime = -1.0;
    quint32 generation = 0;
    quint64 seenResetSequence = 0;
    double viewportWidth = 0.0;
    double viewportHeight = 0.0;
};

struct BatchGlyphKey {
    QRawFont font;
    quint32 glyph = 0;

    bool operator==(const BatchGlyphKey &other) const
    {
        return glyph == other.glyph && font == other.font;
    }
};

size_t qHash(const BatchGlyphKey &key, size_t seed = 0) noexcept
{
    return qHashMulti(seed, key.font, key.glyph);
}

struct BatchGlyphInfo {
    int cellWidth = 0;
    int cellHeight = 0;
    int page = -1;
    int atlasX = 0;
    int atlasY = 0;
    float width = 0.0f;
    float height = 0.0f;
    float offsetX = 0.0f;
    float offsetY = 0.0f;
    std::vector<quint8> coverage;
};

struct BatchPlacement {
    int glyph = -1;
    float x = 0.0f;
    float y = 0.0f;
    float r = 1.0f;
    float g = 1.0f;
    float b = 1.0f;
    float start = 0.0f;
    float end = 0.0f;
    float speed = 0.0f;
};

struct BatchVertex {
    float x;
    float y;
    float u;
    float v;
    float r;
    float g;
    float b;
    float a;
    float start;
    float end;
    float speed;
    float padding;
};

static_assert(sizeof(BatchVertex) == 48);

void distanceTransform1d(const float *source, float *dest, int count, int *locations, float *bounds)
{
    int envelope = 0;
    locations[0] = 0;
    bounds[0] = -FLT_MAX;
    bounds[1] = FLT_MAX;
    for (int position = 1; position < count; ++position) {
        float intersection = 0.0f;
        for (;;) {
            const int previous = locations[envelope];
            const float numerator = (source[position] + float(position * position))
                - (source[previous] + float(previous * previous));
            intersection = numerator / (2.0f * float(position - previous));
            if (intersection > bounds[envelope] || envelope == 0)
                break;
            --envelope;
        }
        if (envelope == 0 && intersection <= bounds[0]) {
            locations[0] = position;
            bounds[0] = -FLT_MAX;
            bounds[1] = FLT_MAX;
            continue;
        }
        ++envelope;
        locations[envelope] = position;
        bounds[envelope] = intersection;
        bounds[envelope + 1] = FLT_MAX;
    }
    envelope = 0;
    for (int position = 0; position < count; ++position) {
        while (bounds[envelope + 1] < float(position))
            ++envelope;
        const int previous = locations[envelope];
        const float delta = float(position - previous);
        dest[position] = delta * delta + source[previous];
    }
}

void applySquaredDistanceTransform(const std::vector<quint8> &inside,
                                   int width,
                                   int height,
                                   bool distanceToInside,
                                   std::vector<float> &result)
{
    constexpr float INF = 1.0e9f;
    result.resize(static_cast<size_t>(width) * height);
    for (int index = 0; index < width * height; ++index) {
        const bool isZero = distanceToInside ? inside[static_cast<size_t>(index)]
                                             : !inside[static_cast<size_t>(index)];
        result[static_cast<size_t>(index)] = isZero ? 0.0f : INF;
    }

    const int maxDimension = std::max(width, height);
    std::vector<float> line(static_cast<size_t>(maxDimension));
    std::vector<float> transformed(static_cast<size_t>(maxDimension));
    std::vector<float> bounds(static_cast<size_t>(maxDimension) + 1);
    std::vector<int> locations(static_cast<size_t>(maxDimension));

    for (int y = 0; y < height; ++y) {
        float *row = result.data() + static_cast<size_t>(y) * width;
        distanceTransform1d(row, transformed.data(), width, locations.data(), bounds.data());
        std::copy_n(transformed.data(), width, row);
    }
    for (int x = 0; x < width; ++x) {
        for (int y = 0; y < height; ++y)
            line[static_cast<size_t>(y)] = result[static_cast<size_t>(y) * width + x];
        distanceTransform1d(line.data(), transformed.data(), height,
                            locations.data(), bounds.data());
        for (int y = 0; y < height; ++y)
            result[static_cast<size_t>(y) * width + x] = transformed[static_cast<size_t>(y)];
    }
}

bool buildGlyphAtlasEntry(const QRawFont &font,
                          quint32 glyphIndex,
                          float devicePixelRatio,
                          float outlinePx,
                          int paddingPx,
                          BatchGlyphInfo &glyph)
{
    QImage alpha = font.alphaMapForGlyph(glyphIndex, QRawFont::PixelAntialiasing);
    if (alpha.isNull() || alpha.width() <= 0 || alpha.height() <= 0)
        return false;
    if (alpha.format() != QImage::Format_Alpha8)
        alpha = alpha.convertToFormat(QImage::Format_Alpha8);
    if (alpha.isNull())
        return false;

    const QRectF bounds = font.boundingRect(glyphIndex);
    const int contentWidth = alpha.width();
    const int contentHeight = alpha.height();
    const int cellWidth = contentWidth + paddingPx * 2 + 1;
    const int cellHeight = contentHeight + paddingPx * 2 + 1;
    const size_t cellPixels = static_cast<size_t>(cellWidth) * cellHeight;

    glyph.cellWidth = cellWidth;
    glyph.cellHeight = cellHeight;
    glyph.width = float(cellWidth) / devicePixelRatio;
    glyph.height = float(cellHeight) / devicePixelRatio;
    glyph.offsetX = float(bounds.left()) / devicePixelRatio
        - float(paddingPx) / devicePixelRatio;
    glyph.offsetY = float(bounds.top()) / devicePixelRatio
        - float(paddingPx) / devicePixelRatio;
    glyph.coverage.assign(cellPixels * 2, 0);

    std::vector<quint8> inside(cellPixels, 0);
    int insideCount = 0;
    for (int y = 0; y < contentHeight; ++y) {
        const uchar *source = alpha.constScanLine(y);
        for (int x = 0; x < contentWidth; ++x) {
            const size_t index = static_cast<size_t>(y + paddingPx) * cellWidth
                + static_cast<size_t>(x + paddingPx);
            const quint8 value = source[x];
            glyph.coverage[index * 2] = value;
            if (value >= 128) {
                inside[index] = 1;
                ++insideCount;
            }
        }
    }
    if (insideCount == 0) {
        for (size_t index = 0; index < cellPixels; ++index) {
            if (glyph.coverage[index * 2] != 0) {
                inside[index] = 1;
                ++insideCount;
            }
        }
    }
    if (insideCount == 0)
        return false;

    std::vector<float> distanceToInside;
    applySquaredDistanceTransform(inside, cellWidth, cellHeight, true, distanceToInside);
    for (size_t index = 0; index < cellPixels; ++index) {
        float outline = 1.0f;
        if (!inside[index]) {
            const float distance = std::max(
                0.0f, std::sqrt(distanceToInside[index]) - 0.5f);
            outline = std::clamp(outlinePx - distance + 0.5f, 0.0f, 1.0f);
        }
        glyph.coverage[index * 2 + 1] =
            static_cast<quint8>(std::lround(outline * 255.0f));
    }
    return true;
}

class DanmakuAtlasMaterial;

class DanmakuAtlasShader : public QSGMaterialShader
{
public:
    DanmakuAtlasShader()
    {
        setShaderFileName(
            VertexStage, QStringLiteral(":/shaders/danmaku_atlas.vert.qsb"));
        setShaderFileName(
            FragmentStage, QStringLiteral(":/shaders/danmaku_atlas.frag.qsb"));
    }

    bool updateUniformData(RenderState &state,
                           QSGMaterial *newMaterial,
                           QSGMaterial *oldMaterial) override;

    void updateSampledImage(RenderState &state,
                            int binding,
                            QSGTexture **texture,
                            QSGMaterial *newMaterial,
                            QSGMaterial *oldMaterial) override;
};

class DanmakuAtlasMaterial : public QSGMaterial
{
public:
    DanmakuAtlasMaterial(QSGTexture *fillTexture,
                         QSGTexture *outlineTexture,
                         float time,
                         float layoutWidth,
                         float viewportWidth)
        : m_fillTexture(fillTexture)
        , m_outlineTexture(outlineTexture)
        , m_time(time)
        , m_layoutWidth(layoutWidth)
        , m_viewportWidth(viewportWidth)
    {
        setFlag(Blending, true);
    }

    ~DanmakuAtlasMaterial() override
    {
        delete m_fillTexture;
        delete m_outlineTexture;
    }

    QSGMaterialType *type() const override
    {
        static QSGMaterialType materialType;
        return &materialType;
    }

    QSGMaterialShader *createShader(QSGRendererInterface::RenderMode) const override
    {
        return new DanmakuAtlasShader;
    }

    int compare(const QSGMaterial *other) const override
    {
        if (this == other)
            return 0;
        return this < other ? -1 : 1;
    }

    QSGTexture *fillTexture() const { return m_fillTexture; }
    QSGTexture *outlineTexture() const { return m_outlineTexture; }
    float time() const { return m_time; }
    float layoutWidth() const { return m_layoutWidth; }
    float viewportWidth() const { return m_viewportWidth; }
    void setTime(float time) { m_time = time; }
    void setViewportWidth(float width) { m_viewportWidth = width; }

private:
    QSGTexture *m_fillTexture = nullptr;
    QSGTexture *m_outlineTexture = nullptr;
    float m_time = 0.0f;
    float m_layoutWidth = 1.0f;
    float m_viewportWidth = 1.0f;
};

bool DanmakuAtlasShader::updateUniformData(RenderState &state,
                                           QSGMaterial *newMaterial,
                                           QSGMaterial *oldMaterial)
{
    Q_UNUSED(oldMaterial);
    QByteArray *data = state.uniformData();
    if (!data || data->size() < 80)
        return false;
    const auto *material = static_cast<const DanmakuAtlasMaterial *>(newMaterial);
    const QMatrix4x4 matrix = state.combinedMatrix();
    std::memcpy(data->data(), matrix.constData(), sizeof(float) * 16);
    const float parameters[4] = {
        state.opacity(),
        material->time(),
        material->layoutWidth(),
        material->viewportWidth(),
    };
    std::memcpy(data->data() + 64, parameters, sizeof(parameters));
    return true;
}

void DanmakuAtlasShader::updateSampledImage(RenderState &state,
                                            int binding,
                                            QSGTexture **texture,
                                            QSGMaterial *newMaterial,
                                            QSGMaterial *oldMaterial)
{
    Q_UNUSED(oldMaterial);
    auto *material = static_cast<DanmakuAtlasMaterial *>(newMaterial);
    QSGTexture *atlas = nullptr;
    if (binding == 1)
        atlas = material->fillTexture();
    else if (binding == 2)
        atlas = material->outlineTexture();
    if (atlas)
        atlas->commitTextureOperations(state.rhi(), state.resourceUpdateBatch());
    *texture = atlas;
}

int nextPowerOfTwo(int value)
{
    int result = 1;
    while (result < value && result < 16384)
        result <<= 1;
    return result;
}

struct BatchLayoutHeader {
    quint32 revision = 0;
    float width = 0.0f;
    float height = 0.0f;
    float fontPx = 0.0f;
    quint32 itemCount = 0;
    quint32 textBytes = 0;
};

struct PreparedBatchPage {
    QImage fillImage;
    QImage outlineImage;
    std::vector<BatchVertex> vertices;
    std::vector<quint32> indices;
};

struct PreparedBatchLayout {
    std::vector<LayoutItem> items;
    QByteArray textBlob;
    quint32 revision = 0;
    float layoutWidth = 0.0f;
    float layoutHeight = 0.0f;
    float layoutFontPx = 0.0f;
    std::vector<PreparedBatchPage> pages;
};

bool readBatchLayoutHeader(const QByteArray &data, BatchLayoutHeader &header)
{
    if (data.size() < 32)
        return false;
    const auto *bytes = reinterpret_cast<const uchar *>(data.constData());
    if (std::memcmp(bytes, "DMK1", 4) != 0)
        return false;
    const quint16 version = static_cast<quint16>(bytes[4])
        | (static_cast<quint16>(bytes[5]) << 8);
    if (version != 1)
        return false;
    header.revision = readU32(bytes + 8);
    header.width = readF32(bytes + 12);
    header.height = readF32(bytes + 16);
    header.fontPx = readF32(bytes + 20);
    header.itemCount = readU32(bytes + 24);
    header.textBytes = readU32(bytes + 28);
    const quint64 expected = 32ULL
        + static_cast<quint64>(header.itemCount) * 44ULL
        + header.textBytes;
    return expected <= static_cast<quint64>(data.size());
}

bool batchLayoutHasItems(const QByteArray &data)
{
    BatchLayoutHeader header;
    return readBatchLayoutHeader(data, header) && header.itemCount > 0;
}

bool decodeBatchLayout(const QByteArray &data, PreparedBatchLayout &result)
{
    BatchLayoutHeader header;
    if (!readBatchLayoutHeader(data, header))
        return false;
    result.revision = header.revision;
    result.layoutWidth = header.width;
    result.layoutHeight = header.height;
    result.layoutFontPx = header.fontPx;

    const auto *bytes = reinterpret_cast<const uchar *>(data.constData());
    const uchar *itemBytes = bytes + 32;
    result.items.reserve(header.itemCount);
    for (quint32 index = 0; index < header.itemCount; ++index) {
        const uchar *entry = itemBytes + static_cast<size_t>(index) * 44;
        LayoutItem item;
        item.startMs = readU32(entry + 0);
        item.endMs = readU32(entry + 4);
        item.x = readF32(entry + 8);
        item.y = readF32(entry + 12);
        item.width = readF32(entry + 16);
        item.fontPx = readF32(entry + 20);
        item.speed = readF32(entry + 24);
        item.textOffset = readU32(entry + 28);
        item.textLength = readU32(entry + 32);
        item.colorRgb = readU32(entry + 36);
        item.mode = entry[40];
        if (static_cast<quint64>(item.textOffset) + item.textLength > header.textBytes) {
            result.items.clear();
            return false;
        }
        result.items.push_back(item);
    }
    const char *textStart = reinterpret_cast<const char *>(
        itemBytes + static_cast<size_t>(header.itemCount) * 44);
    result.textBlob = QByteArray(textStart, static_cast<int>(header.textBytes));
    return true;
}

std::shared_ptr<PreparedBatchLayout> prepareBatchLayout(
    const QByteArray &data,
    const QFont &baseFont,
    float dpr,
    const std::atomic_bool &cancelled)
{
    auto result = std::make_shared<PreparedBatchLayout>();
    if (!decodeBatchLayout(data, *result) || result->items.empty())
        return result;
    if (cancelled.load(std::memory_order_relaxed))
        return nullptr;

    dpr = std::max(0.5f, dpr);
    const float fontPx = std::max(1.0f, result->layoutFontPx);
    const int pixelSize = std::max(1, qRound(fontPx));
    const float outlinePx = std::max(1.0f, fontPx * 0.06f) * dpr;
    const int paddingPx = int(std::ceil(outlinePx)) + 1;

    QHash<BatchGlyphKey, int> glyphIds;
    std::vector<BatchGlyphInfo> glyphs;
    std::vector<BatchPlacement> placements;
    placements.reserve(result->items.size() * 8);

    for (const LayoutItem &item : result->items) {
        if (cancelled.load(std::memory_order_relaxed))
            return nullptr;
        const QString text = QString::fromUtf8(
            result->textBlob.constData() + item.textOffset,
            static_cast<int>(item.textLength));
        if (text.isEmpty())
            continue;
        QFont font = baseFont;
        font.setPixelSize(pixelSize);
        font.setWeight(QFont::Medium);
        QTextLayout layout(text, font);
        QTextOption option;
        option.setWrapMode(QTextOption::NoWrap);
        layout.setTextOption(option);
        layout.beginLayout();
        QTextLine line = layout.createLine();
        if (line.isValid())
            line.setLineWidth(1.0e9);
        layout.endLayout();

        const float start = static_cast<float>(item.startMs) * 0.001f;
        const float end = static_cast<float>(item.endMs) * 0.001f;
        const bool scrolling = item.mode == 0;
        const float speed = scrolling ? item.speed : 0.0f;
        const float baseX = scrolling
            ? 0.0f
            : item.x - result->layoutWidth * 0.5f;
        const float red = float((item.colorRgb >> 16) & 0xFF) / 255.0f;
        const float green = float((item.colorRgb >> 8) & 0xFF) / 255.0f;
        const float blue = float(item.colorRgb & 0xFF) / 255.0f;

        const QList<QGlyphRun> runs = layout.glyphRuns();
        for (const QGlyphRun &run : runs) {
            const QRawFont rawFont = run.rawFont();
            if (!rawFont.isValid())
                continue;
            QRawFont deviceFont = rawFont;
            const qreal devicePixelSize = rawFont.pixelSize() * dpr;
            if (rawFont.pixelSize() > 0.0
                && !qFuzzyCompare(deviceFont.pixelSize(), devicePixelSize)) {
                deviceFont.setPixelSize(devicePixelSize);
            }
            const QList<quint32> glyphIndexes = run.glyphIndexes();
            const QList<QPointF> positions = run.positions();
            const int count = std::min(glyphIndexes.size(), positions.size());
            for (int index = 0; index < count; ++index) {
                const BatchGlyphKey key{rawFont, glyphIndexes.at(index)};
                auto found = glyphIds.find(key);
                int glyphId = found != glyphIds.end() ? found.value() : -2;
                if (glyphId == -2) {
                    BatchGlyphInfo glyph;
                    if (buildGlyphAtlasEntry(
                            deviceFont, key.glyph, dpr, outlinePx, paddingPx, glyph)) {
                        glyphId = static_cast<int>(glyphs.size());
                        glyphs.push_back(std::move(glyph));
                    } else {
                        glyphId = -1;
                    }
                    glyphIds.insert(key, glyphId);
                }
                if (glyphId < 0)
                    continue;
                const BatchGlyphInfo &glyph = glyphs[static_cast<size_t>(glyphId)];
                const QPointF position = positions.at(index);
                BatchPlacement placement;
                placement.glyph = glyphId;
                placement.x = baseX + float(position.x()) + glyph.offsetX;
                placement.y = item.y + float(position.y()) + glyph.offsetY;
                placement.r = red;
                placement.g = green;
                placement.b = blue;
                placement.start = start;
                placement.end = end;
                placement.speed = speed;
                placements.push_back(placement);
            }
        }
    }

    if (cancelled.load(std::memory_order_relaxed))
        return nullptr;
    if (glyphs.empty() || placements.empty())
        return result;

    struct PackedPage {
        int width = 0;
        int height = 0;
        int usedWidth = 0;
        int usedHeight = 0;
        int cursorX = 1;
        int rowY = 1;
        int rowHeight = 0;
        QImage fillImage;
        QImage outlineImage;
    };

    double totalArea = 0.0;
    int maxCellWidth = 0;
    for (const BatchGlyphInfo &glyph : glyphs) {
        totalArea += double(glyph.cellWidth + 1) * double(glyph.cellHeight + 1);
        maxCellWidth = std::max(maxCellWidth, glyph.cellWidth);
    }
    int targetWidth = nextPowerOfTwo(
        std::max(64, int(std::ceil(std::sqrt(totalArea)))));
    targetWidth = std::clamp(targetWidth, 64, 2048);
    if (targetWidth < maxCellWidth + 2)
        targetWidth = nextPowerOfTwo(maxCellWidth + 2);
    const int targetHeight = std::max(64, targetWidth);

    std::vector<int> order(glyphs.size());
    for (int index = 0; index < static_cast<int>(glyphs.size()); ++index)
        order[static_cast<size_t>(index)] = index;
    std::sort(order.begin(), order.end(), [&](int left, int right) {
        const BatchGlyphInfo &a = glyphs[static_cast<size_t>(left)];
        const BatchGlyphInfo &b = glyphs[static_cast<size_t>(right)];
        if (a.cellHeight != b.cellHeight)
            return a.cellHeight > b.cellHeight;
        return a.cellWidth > b.cellWidth;
    });

    std::vector<PackedPage> packedPages;
    for (int glyphIndex : order) {
        if (cancelled.load(std::memory_order_relaxed))
            return nullptr;
        BatchGlyphInfo &glyph = glyphs[static_cast<size_t>(glyphIndex)];
        if (packedPages.empty()) {
            PackedPage page;
            page.width = targetWidth;
            packedPages.push_back(page);
        }
        PackedPage *page = &packedPages.back();
        if (page->cursorX + glyph.cellWidth + 1 > page->width) {
            page->cursorX = 1;
            page->rowY += page->rowHeight + 1;
            page->rowHeight = 0;
        }
        if (page->rowY + glyph.cellHeight + 1 > targetHeight) {
            PackedPage fresh;
            fresh.width = targetWidth;
            packedPages.push_back(fresh);
            page = &packedPages.back();
        }
        glyph.page = static_cast<int>(packedPages.size()) - 1;
        glyph.atlasX = page->cursorX;
        glyph.atlasY = page->rowY;
        page->cursorX += glyph.cellWidth + 1;
        page->rowHeight = std::max(page->rowHeight, glyph.cellHeight);
        page->usedWidth = std::max(page->usedWidth, page->cursorX);
        page->usedHeight = std::max(page->usedHeight, page->rowY + glyph.cellHeight + 1);
    }

    for (PackedPage &page : packedPages) {
        page.width = nextPowerOfTwo(std::max(page.width, page.usedWidth));
        page.height = nextPowerOfTwo(std::max(64, page.usedHeight));
        page.fillImage = QImage(page.width, page.height, QImage::Format_Grayscale8);
        page.outlineImage = QImage(page.width, page.height, QImage::Format_Grayscale8);
        page.fillImage.fill(0);
        page.outlineImage.fill(0);
    }
    for (const BatchGlyphInfo &glyph : glyphs) {
        PackedPage &page = packedPages[static_cast<size_t>(glyph.page)];
        for (int y = 0; y < glyph.cellHeight; ++y) {
            const quint8 *source = glyph.coverage.data()
                + static_cast<size_t>(y) * glyph.cellWidth * 2;
            uchar *fillDestination = page.fillImage.scanLine(glyph.atlasY + y)
                + static_cast<size_t>(glyph.atlasX);
            uchar *outlineDestination = page.outlineImage.scanLine(glyph.atlasY + y)
                + static_cast<size_t>(glyph.atlasX);
            for (int x = 0; x < glyph.cellWidth; ++x) {
                fillDestination[x] = source[x * 2 + 0];
                outlineDestination[x] = source[x * 2 + 1];
            }
        }
    }

    std::vector<int> placementCounts(packedPages.size(), 0);
    for (const BatchPlacement &placement : placements) {
        const BatchGlyphInfo &glyph = glyphs[static_cast<size_t>(placement.glyph)];
        ++placementCounts[static_cast<size_t>(glyph.page)];
    }
    std::vector<std::vector<BatchVertex>> pageVertices(packedPages.size());
    std::vector<std::vector<quint32>> pageIndices(packedPages.size());
    for (size_t pageIndex = 0; pageIndex < packedPages.size(); ++pageIndex) {
        pageVertices[pageIndex].reserve(
            static_cast<size_t>(placementCounts[pageIndex]) * 4);
        pageIndices[pageIndex].reserve(
            static_cast<size_t>(placementCounts[pageIndex]) * 6);
    }

    for (const BatchPlacement &placement : placements) {
        if (cancelled.load(std::memory_order_relaxed))
            return nullptr;
        const BatchGlyphInfo &glyph = glyphs[static_cast<size_t>(placement.glyph)];
        const PackedPage &page = packedPages[static_cast<size_t>(glyph.page)];
        const float u0 = float(glyph.atlasX) / float(page.width);
        const float v0 = float(glyph.atlasY) / float(page.height);
        const float u1 = float(glyph.atlasX + glyph.cellWidth) / float(page.width);
        const float v1 = float(glyph.atlasY + glyph.cellHeight) / float(page.height);
        const float x0 = placement.x;
        const float y0 = placement.y;
        const float x1 = x0 + glyph.width;
        const float y1 = y0 + glyph.height;
        auto &vertices = pageVertices[static_cast<size_t>(glyph.page)];
        auto &indices = pageIndices[static_cast<size_t>(glyph.page)];
        const quint32 base = static_cast<quint32>(vertices.size());
        const auto vertex = [&](float x, float y, float u, float v) {
            BatchVertex output{};
            output.x = x;
            output.y = y;
            output.u = u;
            output.v = v;
            output.r = placement.r;
            output.g = placement.g;
            output.b = placement.b;
            output.a = 1.0f;
            output.start = placement.start;
            output.end = placement.end;
            output.speed = placement.speed;
            return output;
        };
        vertices.push_back(vertex(x0, y0, u0, v0));
        vertices.push_back(vertex(x1, y0, u1, v0));
        vertices.push_back(vertex(x0, y1, u0, v1));
        vertices.push_back(vertex(x1, y1, u1, v1));
        indices.push_back(base + 0);
        indices.push_back(base + 1);
        indices.push_back(base + 2);
        indices.push_back(base + 2);
        indices.push_back(base + 1);
        indices.push_back(base + 3);
    }

    result->pages.reserve(packedPages.size());
    for (size_t pageIndex = 0; pageIndex < packedPages.size(); ++pageIndex) {
        if (pageVertices[pageIndex].empty())
            continue;
        PreparedBatchPage page;
        page.fillImage = std::move(packedPages[pageIndex].fillImage);
        page.outlineImage = std::move(packedPages[pageIndex].outlineImage);
        page.vertices = std::move(pageVertices[pageIndex]);
        page.indices = std::move(pageIndices[pageIndex]);
        result->pages.push_back(std::move(page));
    }
    return result;
}

class DanmakuBatchRootNode : public QSGNode
{
public:
    struct Page {
        QSGGeometryNode *node = nullptr;
        DanmakuAtlasMaterial *material = nullptr;
    };

    DanmakuBatchRootNode() = default;

    ~DanmakuBatchRootNode() override
    {
        clearPages();
    }

    void clearPages()
    {
        for (Page &page : pages) {
            if (page.node) {
                if (page.node->parent())
                    removeChildNode(page.node);
                delete page.node;
            }
        }
        pages.clear();
        lastAppliedTime = -1.0;
        lastViewportWidth = -1.0f;
    }

    void clearLayout()
    {
        clearPages();
        items.clear();
        textBlob.clear();
        revision = 0;
        layoutWidth = 0.0f;
        layoutHeight = 0.0f;
        layoutFontPx = 0.0f;
        active.clear();
        itemGeneration.clear();
        cursor = 0;
        lastTime = -1.0;
        generation = 0;
    }

    void setPreparedLayout(PreparedBatchLayout &prepared,
                           QQuickWindow *window,
                           double time,
                           float viewportWidth)
    {
        clearLayout();
        items = std::move(prepared.items);
        textBlob = std::move(prepared.textBlob);
        revision = prepared.revision;
        layoutWidth = prepared.layoutWidth;
        layoutHeight = prepared.layoutHeight;
        layoutFontPx = prepared.layoutFontPx;
        itemGeneration.assign(items.size(), 0);
        if (!items.empty() && window)
            applyPages(prepared.pages, window, time, viewportWidth);
    }

    void updateFrame(double time, float viewportWidth)
    {
        viewportWidth = std::max(1.0f, viewportWidth);
        if (pages.empty()
            || (time == lastAppliedTime && viewportWidth == lastViewportWidth)) {
            return;
        }
        const float floatTime = static_cast<float>(time);
        for (Page &page : pages) {
            page.material->setTime(floatTime);
            page.material->setViewportWidth(viewportWidth);
            page.node->markDirty(QSGNode::DirtyMaterial);
        }
        lastAppliedTime = time;
        lastViewportWidth = viewportWidth;
    }

    void updateActive(double time)
    {
        const double timeMs = time * 1000.0;
        if (lastTime < 0.0 || time < lastTime - 0.6 || time > lastTime + 2.0) {
            active.clear();
            const auto upper = std::upper_bound(
                items.begin(), items.end(), timeMs + 1.0e-6,
                [](double value, const LayoutItem &item) {
                    return value < static_cast<double>(item.startMs);
                });
            cursor = static_cast<int>(upper - items.begin());
            for (int index = 0; index < cursor; ++index) {
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active.push_back(index);
            }
        } else {
            while (cursor < static_cast<int>(items.size())
                   && static_cast<double>(items[static_cast<size_t>(cursor)].startMs) <= timeMs) {
                const int index = cursor++;
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active.push_back(index);
            }
            size_t kept = 0;
            for (int index : active) {
                if (static_cast<double>(items[static_cast<size_t>(index)].endMs) > timeMs)
                    active[kept++] = index;
            }
            active.resize(kept);
        }
        lastTime = time;
    }

private:
    void applyPages(std::vector<PreparedBatchPage> &preparedPages,
                    QQuickWindow *window,
                    double time,
                    float viewportWidth)
    {
        static const QSGGeometry::Attribute attributes[] = {
            QSGGeometry::Attribute::createWithAttributeType(
                0, 2, QSGGeometry::FloatType, QSGGeometry::PositionAttribute),
            QSGGeometry::Attribute::createWithAttributeType(
                1, 2, QSGGeometry::FloatType, QSGGeometry::TexCoordAttribute),
            QSGGeometry::Attribute::createWithAttributeType(
                2, 4, QSGGeometry::FloatType, QSGGeometry::ColorAttribute),
            QSGGeometry::Attribute::createWithAttributeType(
                3, 4, QSGGeometry::FloatType, QSGGeometry::UnknownAttribute),
        };
        static const QSGGeometry::AttributeSet attributeSet = {
            4, sizeof(BatchVertex), attributes
        };

        const float initialTime = static_cast<float>(time);
        for (PreparedBatchPage &prepared : preparedPages) {
            if (prepared.vertices.empty())
                continue;
            QSGTexture *fillTexture =
                window->createTextureFromImage(prepared.fillImage);
            if (!fillTexture)
                continue;
            QSGTexture *outlineTexture =
                window->createTextureFromImage(prepared.outlineImage);
            if (!outlineTexture) {
                delete fillTexture;
                continue;
            }
            for (QSGTexture *texture : {fillTexture, outlineTexture}) {
                texture->setFiltering(QSGTexture::Linear);
                texture->setMipmapFiltering(QSGTexture::None);
                texture->setHorizontalWrapMode(QSGTexture::ClampToEdge);
                texture->setVerticalWrapMode(QSGTexture::ClampToEdge);
            }

            auto *geometry = new QSGGeometry(
                attributeSet,
                static_cast<int>(prepared.vertices.size()),
                static_cast<int>(prepared.indices.size()),
                QSGGeometry::UnsignedIntType);
            geometry->setDrawingMode(QSGGeometry::DrawTriangles);
            geometry->setVertexDataPattern(QSGGeometry::StaticPattern);
            geometry->setIndexDataPattern(QSGGeometry::StaticPattern);
            std::memcpy(
                geometry->vertexData(),
                prepared.vertices.data(),
                prepared.vertices.size() * sizeof(BatchVertex));
            std::memcpy(
                geometry->indexData(),
                prepared.indices.data(),
                prepared.indices.size() * sizeof(quint32));
            geometry->markVertexDataDirty();
            geometry->markIndexDataDirty();

            auto *material = new DanmakuAtlasMaterial(
                fillTexture, outlineTexture, initialTime, layoutWidth, viewportWidth);
            auto *node = new QSGGeometryNode;
            node->setGeometry(geometry);
            node->setMaterial(material);
            node->setFlag(QSGNode::OwnsGeometry);
            node->setFlag(QSGNode::OwnsMaterial);
            appendChildNode(node);
            pages.push_back(Page{node, material});
        }
        lastAppliedTime = time;
        lastViewportWidth = std::max(1.0f, viewportWidth);
    }

public:
    std::vector<LayoutItem> items;
    QByteArray textBlob;
    quint32 revision = 0;
    float layoutWidth = 0.0f;
    float layoutHeight = 0.0f;
    float layoutFontPx = 0.0f;
    std::vector<Page> pages;
    std::vector<quint32> itemGeneration;
    std::vector<int> active;
    int cursor = 0;
    double lastTime = -1.0;
    quint32 generation = 0;
    quint64 seenResetSequence = 0;
    double lastAppliedTime = -1.0;
    float lastViewportWidth = -1.0f;
};

} // namespace

struct DanmakuBatchPrepareState {
    std::atomic_bool cancelled{false};
    std::atomic_bool ready{false};
    std::shared_ptr<PreparedBatchLayout> prepared;
};

DanmakuItem::DanmakuItem(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents, true);
    setAcceptedMouseButtons(Qt::NoButton);
    setFiltersChildMouseEvents(false);
    setFlag(ItemAcceptsInputMethod, false);
    m_batchPreparePollTimer = new QTimer(this);
    m_batchPreparePollTimer->setInterval(8);
    connect(
        m_batchPreparePollTimer, &QTimer::timeout,
        this, &DanmakuItem::onBatchPreparePoll);
    m_anchorNs = steadyNowNs();
    connect(this, &QQuickItem::windowChanged, this, [this](QQuickWindow *window) {
        attachWindow(window);
    });
}

DanmakuItem::~DanmakuItem()
{
    cancelBatchPreparation();
    detachWindow();
    if (m_sourceConnection)
        disconnect(m_sourceConnection);
}

void DanmakuItem::attachWindow(QQuickWindow *window)
{
    if (m_window == window)
        return;
    detachWindow();
    m_window = window;
    if (!m_window)
        return;
    m_frameSwappedConnection = connect(
        m_window, &QQuickWindow::frameSwapped, this,
        [this] {
            if (!m_active.load(std::memory_order_relaxed)
                || !m_playing.load(std::memory_order_relaxed))
                return;
            if (m_updateQueued.exchange(true, std::memory_order_acq_rel))
                return;
            QMetaObject::invokeMethod(this, [this] {
                m_updateQueued.store(false, std::memory_order_release);
                if (m_active.load(std::memory_order_relaxed)
                    && m_playing.load(std::memory_order_relaxed))
                    QQuickItem::update();
            }, Qt::QueuedConnection);
        },
        Qt::DirectConnection);
    if (m_active.load(std::memory_order_relaxed)
        && m_renderer.load(std::memory_order_relaxed) == 1
        && m_layoutDirty
        && !m_batchPrepare) {
        startBatchPreparation();
    }
}

void DanmakuItem::detachWindow()
{
    if (m_frameSwappedConnection)
        disconnect(m_frameSwappedConnection);
    m_frameSwappedConnection = {};
    m_updateQueued.store(false, std::memory_order_release);
    m_window = nullptr;
}

void DanmakuItem::setSource(QObject *source)
{
    if (m_source == source)
        return;
    if (m_sourceConnection)
        disconnect(m_sourceConnection);
    m_sourceConnection = {};
    m_source = source;
    if (m_source) {
        m_sourceConnection = connect(
            m_source, SIGNAL(layoutDataChanged()), this, SLOT(onSourceLayoutChanged()));
    }
    refreshLayoutFromSource();
    emit sourceChanged();
}

void DanmakuItem::refreshLayoutFromSource()
{
    m_layoutData = m_source
        ? m_source->property("layoutData").toByteArray()
        : QByteArray();
    startBatchPreparation();
}

void DanmakuItem::onSourceLayoutChanged()
{
    refreshLayoutFromSource();
}

void DanmakuItem::cancelBatchPreparation()
{
    if (m_batchPrepare) {
        m_batchPrepare->cancelled.store(true, std::memory_order_relaxed);
        m_batchPrepare.reset();
    }
    if (m_batchPreparePollTimer)
        m_batchPreparePollTimer->stop();
}

void DanmakuItem::startBatchPreparation()
{
    cancelBatchPreparation();
    m_layoutDirty = true;
    if (m_renderer.load(std::memory_order_relaxed) != 1
        || !m_active.load(std::memory_order_relaxed)
        || !m_window
        || width() <= 1.0
        || height() <= 1.0
        || !batchLayoutHasItems(m_layoutData)) {
        requestFrameUpdate();
        return;
    }

    auto state = std::make_shared<DanmakuBatchPrepareState>();
    const QByteArray data = m_layoutData;
    const QFont baseFont = QGuiApplication::font();
    const float dpr = std::max(
        0.5f, static_cast<float>(m_window->devicePixelRatio()));
    m_batchPrepare = state;
    QThreadPool::globalInstance()->start(
        QRunnable::create([state, data, baseFont, dpr] {
            auto prepared = prepareBatchLayout(
                data, baseFont, dpr, state->cancelled);
            if (!prepared
                || state->cancelled.load(std::memory_order_relaxed)) {
                return;
            }
            state->prepared = std::move(prepared);
            state->ready.store(true, std::memory_order_release);
        }));
    m_batchPreparePollTimer->start();
    requestFrameUpdate();
}

void DanmakuItem::onBatchPreparePoll()
{
    if (!m_batchPrepare) {
        m_batchPreparePollTimer->stop();
        return;
    }
    if (!m_batchPrepare->ready.load(std::memory_order_acquire))
        return;
    m_batchPreparePollTimer->stop();
    if (m_window)
        update();
}

void DanmakuItem::markClockAnchor()
{
    const qint64 nowNs = steadyNowNs();
    std::lock_guard<std::mutex> lock(m_clockMutex);
    m_clockPosition = clockTimeLocked(nowNs);
    m_anchorNs = nowNs;
}

double DanmakuItem::clockTimeLocked(qint64 nowNs) const
{
    double time = m_clockPosition;
    if (m_playing.load(std::memory_order_relaxed)) {
        const double elapsedSeconds =
            static_cast<double>(nowNs - m_anchorNs) / 1.0e9;
        time += elapsedSeconds
            * std::max(0.1, static_cast<double>(m_playbackRate));
    }
    return time;
}

void DanmakuItem::requestFrameUpdate()
{
    if (m_window)
        update();
}

void DanmakuItem::setPosition(qreal position)
{
    if (!std::isfinite(static_cast<double>(position)))
        return;
    const qint64 nowNs = steadyNowNs();
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        if (qFuzzyCompare(m_position, position))
            return;
        m_position = position;
        if (!m_playing.load(std::memory_order_relaxed)) {
            m_clockPosition = position;
            m_anchorNs = nowNs;
        } else {
            const double predicted = clockTimeLocked(nowNs);
            const double delta = static_cast<double>(position) - predicted;
            // 周期回写的 time-pos 会因轮询滞后于单调时钟；普通小偏差
            // 保持时间轴连续，只有明显跳变才按 seek 重新对齐。
            if (std::abs(delta) > kPositionResyncThresholdSeconds) {
                m_clockPosition = position;
                m_anchorNs = nowNs;
            }
        }
    }
    emit positionChanged();
    requestFrameUpdate();
}

void DanmakuItem::setPlaying(bool playing)
{
    const bool wasPlaying = m_playing.load(std::memory_order_relaxed);
    if (wasPlaying == playing)
        return;
    const qint64 nowNs = steadyNowNs();
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        if (wasPlaying && !playing)
            m_clockPosition = clockTimeLocked(nowNs);
        m_anchorNs = nowNs;
        m_playing.store(playing, std::memory_order_relaxed);
    }
    emit playingChanged();
    requestFrameUpdate();
}

void DanmakuItem::setPlaybackRate(qreal rate)
{
    rate = rate > 0.0 && std::isfinite(rate) ? rate : 1.0;
    const qint64 nowNs = steadyNowNs();
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        if (qFuzzyCompare(m_playbackRate, rate))
            return;
        if (m_playing.load(std::memory_order_relaxed))
            m_clockPosition = clockTimeLocked(nowNs);
        m_anchorNs = nowNs;
        m_playbackRate = rate;
    }
    emit playbackRateChanged();
    requestFrameUpdate();
}

void DanmakuItem::setOffsetMs(int offsetMs)
{
    if (m_offsetMs == offsetMs)
        return;
    m_offsetMs = offsetMs;
    ++m_resetSequence;
    emit offsetMsChanged();
    requestFrameUpdate();
}

void DanmakuItem::setActive(bool active)
{
    if (m_active.load(std::memory_order_relaxed) == active)
        return;
    m_active.store(active, std::memory_order_relaxed);
    markClockAnchor();
    emit activeChanged();
    if (active) {
        startBatchPreparation();
    } else {
        cancelBatchPreparation();
        requestFrameUpdate();
    }
}

void DanmakuItem::setDebugTracking(bool enabled)
{
    if (m_debugTracking == enabled)
        return;
    m_debugTracking = enabled;
    if (!enabled) {
        std::lock_guard<std::mutex> lock(m_debugMutex);
        m_debugItems.clear();
        m_debugTime = -1.0;
    }
    emit debugTrackingChanged();
    requestFrameUpdate();
}

void DanmakuItem::setRenderer(int renderer)
{
    renderer = renderer == 0 ? 0 : 1;
    if (m_renderer.load(std::memory_order_relaxed) == renderer)
        return;
    m_renderer.store(renderer, std::memory_order_relaxed);
    emit rendererChanged();
    startBatchPreparation();
}

int DanmakuItem::renderedActiveCount() const
{
    return m_activeCount.load(std::memory_order_relaxed);
}

QString DanmakuItem::debugStateJson() const
{
    QJsonObject object;
    std::lock_guard<std::mutex> lock(m_debugMutex);
    object.insert(QStringLiteral("time"), m_debugTime);
    object.insert(QStringLiteral("activeCount"), m_activeCount.load(std::memory_order_relaxed));
    object.insert(QStringLiteral("layoutRevision"), static_cast<double>(m_debugLayoutRevision));
    QJsonArray items;
    for (int itemIndex : m_debugItems)
        items.append(itemIndex);
    object.insert(QStringLiteral("items"), items);
    QJsonArray entries;
    for (const DebugEntry &entry : m_debugEntries) {
        QJsonObject item;
        item.insert(QStringLiteral("index"), entry.index);
        item.insert(QStringLiteral("x"), entry.x);
        item.insert(QStringLiteral("y"), entry.y);
        item.insert(QStringLiteral("text"), entry.text);
        entries.append(item);
    }
    object.insert(QStringLiteral("entries"), entries);
    return QString::fromUtf8(QJsonDocument(object).toJson(QJsonDocument::Compact));
}

void DanmakuItem::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickItem::geometryChange(newGeometry, oldGeometry);
    if (!m_active.load(std::memory_order_relaxed))
        return;
    if (m_renderer.load(std::memory_order_relaxed) == 1
        && m_layoutDirty
        && !m_batchPrepare
        && width() > 1.0
        && height() > 1.0) {
        startBatchPreparation();
        return;
    }
    update();
}

void DanmakuItem::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemSceneChange)
        attachWindow(value.window);
}

QSGNode *DanmakuItem::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *)
{
    if (!m_active.load(std::memory_order_relaxed) || width() <= 1.0 || height() <= 1.0) {
        if (oldNode)
            delete oldNode;
        m_nodeRenderer = -1;
        m_layoutDirty = true;
        m_activeCount.store(0, std::memory_order_relaxed);
        if (m_debugTracking) {
            std::lock_guard<std::mutex> lock(m_debugMutex);
            m_debugItems.clear();
            m_debugEntries.clear();
        }
        return nullptr;
    }

    double time;
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        time = clockTimeLocked(steadyNowNs());
    }
    time -= static_cast<double>(m_offsetMs) / 1000.0;

    const int renderer = m_renderer.load(std::memory_order_relaxed) == 0 ? 0 : 1;
    if (oldNode && m_nodeRenderer != renderer) {
        delete oldNode;
        oldNode = nullptr;
        m_layoutDirty = true;
    }

    const auto recordDebug = [&](const std::vector<LayoutItem> &items,
                                 const QByteArray &textBlob,
                                 const std::vector<int> &active,
                                 quint32 revision) {
        if (!m_debugTracking)
            return;
        std::lock_guard<std::mutex> lock(m_debugMutex);
        m_debugTime = time;
        m_debugLayoutRevision = revision;
        m_debugItems.assign(active.begin(), active.begin()
            + std::min<size_t>(active.size(), 8));
        m_debugEntries.clear();
        const size_t maxDebugEntries = 1024;
        for (size_t position = 0;
             position < active.size() && position < maxDebugEntries;
             ++position) {
            const int index = active[position];
            if (index < 0 || index >= static_cast<int>(items.size()))
                continue;
            const LayoutItem &item = items[static_cast<size_t>(index)];
            DebugEntry entry;
            entry.index = index;
            entry.x = item.mode == 0
                ? static_cast<double>(width())
                    - static_cast<double>(item.speed)
                        * (time - static_cast<double>(item.startMs) / 1000.0)
                : static_cast<double>(item.x);
            entry.y = static_cast<double>(item.y);
            entry.text = QString::fromUtf8(
                textBlob.constData() + item.textOffset,
                static_cast<int>(item.textLength));
            m_debugEntries.push_back(std::move(entry));
        }
    };

    if (renderer == 0) {
        auto *root = static_cast<DanmakuRootNode *>(oldNode);
        if (!root)
            root = new DanmakuRootNode;
        root->window = window();
        if (m_layoutDirty) {
            root->setLayout(m_layoutData);
            m_layoutDirty = false;
        }
        if (root->seenResetSequence != m_resetSequence) {
            root->lastTime = -1.0;
            root->seenResetSequence = m_resetSequence;
        }
        if (!root->items.empty())
            root->updateActive(time, width(), height());
        else
            root->active.clear();
        m_activeCount.store(static_cast<int>(root->active.size()), std::memory_order_relaxed);
        recordDebug(root->items, root->textBlob, root->active, root->revision);
        m_nodeRenderer = 0;
        return root;
    }

    auto *root = static_cast<DanmakuBatchRootNode *>(oldNode);
    if (!root)
        root = new DanmakuBatchRootNode;
    if (m_layoutDirty) {
        if (!batchLayoutHasItems(m_layoutData)) {
            root->clearLayout();
            m_layoutDirty = false;
            if (m_batchPrepare) {
                m_batchPrepare->cancelled.store(true, std::memory_order_relaxed);
                m_batchPrepare->prepared.reset();
                m_batchPrepare.reset();
            }
        } else if (m_batchPrepare
                   && m_batchPrepare->ready.load(std::memory_order_acquire)) {
            auto prepared = std::move(m_batchPrepare->prepared);
            if (prepared)
                root->setPreparedLayout(*prepared, window(), time, width());
            else
                root->clearLayout();
            m_layoutDirty = false;
            m_batchPrepare.reset();
        }
    }
    root->updateFrame(time, width());
    if (root->seenResetSequence != m_resetSequence) {
        root->lastTime = -1.0;
        root->seenResetSequence = m_resetSequence;
    }
    if (!root->items.empty())
        root->updateActive(time);
    else
        root->active.clear();
    m_activeCount.store(static_cast<int>(root->active.size()), std::memory_order_relaxed);
    recordDebug(root->items, root->textBlob, root->active, root->revision);
    m_nodeRenderer = 1;
    return root;
}

extern "C" double mocchi_danmaku_measure_text(const char *text, size_t len, double pixelSize)
{
    const int px = std::max(1, qRound(pixelSize));
    struct MetricsCache {
        std::unordered_map<int, std::unique_ptr<QFontMetricsF>> metrics;
        std::unordered_map<std::string, double> widths;
    };
    thread_local MetricsCache cache;
    std::string key;
    key.resize(sizeof(px) + len);
    std::memcpy(key.data(), &px, sizeof(px));
    if (len > 0)
        std::memcpy(key.data() + sizeof(px), text, len);
    const auto cached = cache.widths.find(key);
    if (cached != cache.widths.end())
        return cached->second;

    auto it = cache.metrics.find(px);
    if (it == cache.metrics.end()) {
        QFont font = QGuiApplication::font();
        font.setPixelSize(px);
        font.setWeight(QFont::Medium);
        auto metrics = std::make_unique<QFontMetricsF>(font);
        it = cache.metrics.emplace(px, std::move(metrics)).first;
    }
    const QString qtext = QString::fromUtf8(text, static_cast<int>(len));
    const double advance = it->second->horizontalAdvance(qtext);
    if (cache.widths.size() >= 65536)
        cache.widths.clear();
    cache.widths.emplace(std::move(key), advance);
    return advance;
}

// Images shown in terminals (Sixel and the kitty graphics protocol): a store shared by all
// terminals, filled from the PTY reader threads, and an image provider so QML can show them
// ("image://terminal/<id>").
#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QHash>
#include <QtCore/QMutex>
#include <QtGui/QImage>
#include <QtQuick/QQuickImageProvider>

#include "rust/cxx.h"

#include <cstdint>
#include <list>

class TerminalImages
{
public:
    static constexpr qsizetype MaxBytes = 256 * 1024 * 1024;

    static TerminalImages &instance()
    {
        static TerminalImages images;
        return images;
    }

    void insert(uint32_t id, const QImage &image)
    {
        if (image.isNull() || image.sizeInBytes() > MaxBytes)
            return;
        QMutexLocker lock(&m_mutex);
        remove(id, lock);
        // Keep memory in check: drop the oldest images (they're usually long scrolled away).
        const qsizetype bytes = image.sizeInBytes();
        while (m_bytes + bytes > MaxBytes && !m_order.empty())
            remove(m_order.front(), lock);
        m_order.push_back(id);
        m_images.insert(id, Entry{ image, std::prev(m_order.end()) });
        m_bytes += bytes;
    }

    QImage get(uint32_t id)
    {
        QMutexLocker lock(&m_mutex);
        const auto it = m_images.find(id);
        if (it == m_images.end())
            return QImage{};
        // LRU: touch accessed images so scrolled-away images in another tab don't evict visible ones.
        m_order.splice(m_order.end(), m_order, it->order);
        return it->image;
    }

    QSize size(uint32_t id)
    {
        QMutexLocker lock(&m_mutex);
        const auto it = m_images.constFind(id);
        return it == m_images.cend() ? QSize{} : it->image.size();
    }

    bool contains(uint32_t id)
    {
        QMutexLocker lock(&m_mutex);
        return m_images.contains(id);
    }

    void remove(uint32_t id)
    {
        QMutexLocker lock(&m_mutex);
        remove(id, lock);
    }

private:
    struct Entry
    {
        QImage image;
        std::list<uint32_t>::iterator order;
    };

    void remove(uint32_t id, QMutexLocker<QMutex> &)
    {
        const auto it = m_images.find(id);
        if (it == m_images.end())
            return;
        m_bytes -= it->image.sizeInBytes();
        m_order.erase(it->order);
        m_images.erase(it);
    }

    QMutex m_mutex;
    QHash<uint32_t, Entry> m_images;
    std::list<uint32_t> m_order;
    qsizetype m_bytes = 0;
};

// Store an image: `format` 32 (RGBA), 24 (RGB) or 100 (PNG, or any format Qt reads), optionally
// zlib-compressed. Returns (width << 32 | height), or 0 if the data isn't a usable image.
inline uint64_t storeImage(uint32_t id, uint32_t format, uint32_t width, uint32_t height, bool zlib,
                           rust::Slice<const uint8_t> data)
{
    constexpr uint32_t MaxSide = 16384;
    constexpr uint64_t MaxPixels = 50'000'000;
    constexpr qsizetype MaxBytes = TerminalImages::MaxBytes;

    if (format != 32 && format != 24 && format != 100)
        return 0;
    if (data.empty() || data.size() > static_cast<size_t>(MaxBytes))
        return 0;

    uint64_t rawRequired = 0;
    if (format == 32 || format == 24) {
        if (width == 0 || height == 0 || width > MaxSide || height > MaxSide)
            return 0;
        const uint64_t pixels = uint64_t(width) * uint64_t(height);
        if (pixels > MaxPixels)
            return 0;
        rawRequired = pixels * (format / 8);
        if (rawRequired > static_cast<uint64_t>(MaxBytes))
            return 0;
    }

    QByteArray decompressed;
    const uint8_t *payload = data.data();
    qsizetype payloadSize = qsizetype(data.size());

    if (zlib) {
        // qUncompress wants the expected size first (big-endian); it grows the buffer if needed.
        const quint64 expected64 =
            format == 100 ? qMin<quint64>(quint64(data.size()) * 4, quint64(MaxBytes)) : rawRequired;
        const quint32 expected = quint32(qMin<quint64>(expected64, quint64(MaxBytes)));
        QByteArray framed;
        framed.reserve(4 + payloadSize);
        framed.append(char(expected >> 24));
        framed.append(char(expected >> 16));
        framed.append(char(expected >> 8));
        framed.append(char(expected));
        framed.append(reinterpret_cast<const char *>(payload), payloadSize);
        decompressed = qUncompress(framed);
        framed.clear();
        framed.squeeze();
        if (decompressed.isEmpty() || decompressed.size() > MaxBytes)
            return 0;
        payload = reinterpret_cast<const uint8_t *>(decompressed.constData());
        payloadSize = decompressed.size();
    }

    QImage image;
    if (format == 32 || format == 24) {
        if (uint64_t(payloadSize) < rawRequired)
            return 0;
        const qsizetype stride = qsizetype(width) * (format / 8);
        image = QImage(reinterpret_cast<const uchar *>(payload), int(width), int(height), stride,
                       format == 32 ? QImage::Format_RGBA8888 : QImage::Format_RGB888)
                    .copy();
    } else {
        const QByteArray view = QByteArray::fromRawData(reinterpret_cast<const char *>(payload), payloadSize);
        image = QImage::fromData(view);
    }
    decompressed.clear();
    decompressed.squeeze();

    if (image.isNull() || uint32_t(image.width()) > MaxSide || uint32_t(image.height()) > MaxSide
        || uint64_t(image.width()) * uint64_t(image.height()) > MaxPixels || image.sizeInBytes() > MaxBytes)
        return 0;

    TerminalImages::instance().insert(id, image);
    return (uint64_t(image.width()) << 32) | uint32_t(image.height());
}

// The size of a stored image as (width << 32 | height), or 0 if it's gone.
inline uint64_t imageSize(uint32_t id)
{
    const QSize sz = TerminalImages::instance().size(id);
    return sz.isEmpty() ? 0 : (uint64_t(sz.width()) << 32) | uint32_t(sz.height());
}

inline void removeImage(uint32_t id)
{
    TerminalImages::instance().remove(id);
}

class TerminalImageProvider : public QQuickImageProvider
{
public:
    TerminalImageProvider()
        : QQuickImageProvider(QQuickImageProvider::Image,
                              QQmlImageProviderBase::ForceAsynchronousImageLoading)
    {
    }

    QImage requestImage(const QString &id, QSize *size, const QSize &requestedSize) override
    {
        bool ok = false;
        const uint32_t imageId = id.toUInt(&ok);
        QImage image = ok ? TerminalImages::instance().get(imageId) : QImage{};
        if (size)
            *size = image.size();
        if (!image.isNull() && requestedSize.width() > 0 && requestedSize.height() > 0 && requestedSize != image.size())
            image = image.scaled(requestedSize, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        return image;
    }
};

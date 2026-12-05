// Images shown in terminals (Sixel and the kitty graphics protocol): a store shared by all
// terminals, filled from the PTY reader threads, and an image provider so QML can show them
// ("image://terminal/<id>").
#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QHash>
#include <QtCore/QList>
#include <QtCore/QMutex>
#include <QtGui/QImage>
#include <QtQuick/QQuickImageProvider>

#include "rust/cxx.h"

#include <cstdint>

class TerminalImages
{
public:
    static TerminalImages &instance()
    {
        static TerminalImages images;
        return images;
    }

    void insert(uint32_t id, const QImage &image)
    {
        QMutexLocker lock(&m_mutex);
        remove(id, lock);
        m_images.insert(id, image);
        m_order.append(id);
        m_bytes += image.sizeInBytes();
        // Keep memory in check: drop the oldest images (they're usually long scrolled away).
        while (m_bytes > MaxBytes && m_order.size() > 1)
            remove(m_order.first(), lock);
    }

    QImage get(uint32_t id)
    {
        QMutexLocker lock(&m_mutex);
        return m_images.value(id);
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
    static constexpr qsizetype MaxBytes = 256 * 1024 * 1024;

    void remove(uint32_t id, QMutexLocker<QMutex> &)
    {
        const auto it = m_images.find(id);
        if (it == m_images.end())
            return;
        m_bytes -= it->sizeInBytes();
        m_images.erase(it);
        m_order.removeOne(id);
    }

    QMutex m_mutex;
    QHash<uint32_t, QImage> m_images;
    QList<uint32_t> m_order;
    qsizetype m_bytes = 0;
};

// Store an image: `format` 32 (RGBA), 24 (RGB) or 100 (PNG, or any format Qt reads), optionally
// zlib-compressed. Returns (width << 32 | height), or 0 if the data isn't a usable image.
inline uint64_t storeImage(uint32_t id, uint32_t format, uint32_t width, uint32_t height, bool zlib,
                           rust::Slice<const uint8_t> data)
{
    constexpr uint32_t MaxSide = 16384;
    QByteArray bytes(reinterpret_cast<const char *>(data.data()), qsizetype(data.size()));
    if (zlib) {
        // qUncompress wants the expected size first (big-endian); it grows the buffer if needed.
        const quint32 expected = format == 100 ? quint32(bytes.size() * 4)
                                               : quint32(qMin<quint64>(quint64(width) * height * (format / 8), 1u << 30));
        QByteArray framed(4, Qt::Uninitialized);
        framed[0] = char(expected >> 24);
        framed[1] = char(expected >> 16);
        framed[2] = char(expected >> 8);
        framed[3] = char(expected);
        bytes = qUncompress(framed + bytes);
        if (bytes.isEmpty())
            return 0;
    }
    QImage image;
    if (format == 32 || format == 24) {
        const qsizetype pixel = format / 8;
        if (width == 0 || height == 0 || width > MaxSide || height > MaxSide
            || bytes.size() < qsizetype(width) * height * pixel)
            return 0;
        image = QImage(reinterpret_cast<const uchar *>(bytes.constData()), int(width), int(height),
                       int(width * pixel), format == 32 ? QImage::Format_RGBA8888 : QImage::Format_RGB888)
                    .copy();
    } else {
        image = QImage::fromData(bytes);
    }
    if (image.isNull() || uint32_t(image.width()) > MaxSide || uint32_t(image.height()) > MaxSide)
        return 0;
    TerminalImages::instance().insert(id, image);
    return (uint64_t(image.width()) << 32) | uint32_t(image.height());
}

// The size of a stored image as (width << 32 | height), or 0 if it's gone.
inline uint64_t imageSize(uint32_t id)
{
    const QImage image = TerminalImages::instance().get(id);
    return image.isNull() ? 0 : (uint64_t(image.width()) << 32) | uint32_t(image.height());
}

inline void removeImage(uint32_t id)
{
    TerminalImages::instance().remove(id);
}

class TerminalImageProvider : public QQuickImageProvider
{
public:
    TerminalImageProvider()
        : QQuickImageProvider(QQuickImageProvider::Image)
    {
    }

    QImage requestImage(const QString &id, QSize *size, const QSize &requestedSize) override
    {
        QImage image = TerminalImages::instance().get(id.toUInt());
        if (size)
            *size = image.size();
        if (!image.isNull() && requestedSize.isValid() && requestedSize != image.size())
            image = image.scaled(requestedSize, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        return image;
    }
};

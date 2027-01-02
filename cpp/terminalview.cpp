#include "terminalview.h"

#include <QtCore/QFile>
#include <QtGui/QGuiApplication>
#include <QtGui/QInputMethod>
#include <QtGui/QKeyEvent>
#include <QtGui/QKeySequence>
#include <QtGui/QMatrix4x4>
#include <QtGui/QScreen>
#include <QtGui/QStyleHints>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>
#include <rhi/qrhi.h>

#include <cstring>
#include <memory>
#include <vector>

namespace {

// Must match `frame::Instance`: pos(2f) size(2f) uv_rect(4 half) color(4 u8) kind(1 u8) pad(3 u8) = 32 bytes.
constexpr quint32 kInstanceStride = 32;
// std140 Globals: mat4(16f) + screen(2f) + maskAtlas(2f) + colorAtlas(2f) + pad(2f) = 96 bytes.
constexpr quint32 kUniformSize = 24 * sizeof(float);

const QShader &cachedVertexShader()
{
    static const QShader shader = [] {
        auto data = terminalVertexShader();
        return QShader::fromSerialized(
            QByteArray(reinterpret_cast<const char *>(data.data()), qsizetype(data.size())));
    }();
    return shader;
}

const QShader &cachedFragmentShader()
{
    static const QShader shader = [] {
        auto data = terminalFragmentShader();
        return QShader::fromSerialized(
            QByteArray(reinterpret_cast<const char *>(data.data()), qsizetype(data.size())));
    }();
    return shader;
}

quint32 modifiers(Qt::KeyboardModifiers mods)
{
    return quint32(mods.toInt());
}

void shrinkStagingBuffer(std::vector<uint8_t> &buf)
{
    if (buf.capacity() > 64 * 1024)
        std::vector<uint8_t>().swap(buf);
    else
        buf.clear();
}

void shrinkUploadIndexBuffer(std::vector<quint32> &buf)
{
    if (buf.capacity() > 16 * 1024)
        std::vector<quint32>().swap(buf);
    else
        buf.clear();
}

template <typename SliceU32, typename SliceU8>
void mergeUploads(std::vector<quint32> &dstUploads, std::vector<uint8_t> &dstData,
                  const SliceU32 &srcUploads, const SliceU8 &srcData, bool replace)
{
    if (replace || dstUploads.empty()) {
        dstUploads.assign(srcUploads.begin(), srcUploads.end());
        dstData.assign(srcData.begin(), srcData.end());
        return;
    }
    if (srcUploads.empty())
        return;
    const quint32 base = quint32(dstData.size());
    dstData.insert(dstData.end(), srcData.begin(), srcData.end());
    dstUploads.reserve(dstUploads.size() + srcUploads.size());
    for (size_t i = 0; i + 5 <= srcUploads.size(); i += 5) {
        dstUploads.push_back(srcUploads[i]);
        dstUploads.push_back(srcUploads[i + 1]);
        dstUploads.push_back(srcUploads[i + 2]);
        dstUploads.push_back(srcUploads[i + 3]);
        dstUploads.push_back(srcUploads[i + 4] + base);
    }
}

class TerminalRenderer : public QQuickRhiItemRenderer
{
public:
    void initialize(QRhiCommandBuffer *) override
    {
        const bool rhiChanged = (m_rhi != nullptr && m_rhi != rhi());
        if (m_rhi != rhi()) {
            // Release all resources owned by the previous QRhi before switching (e.g. D3D11
            // device loss / TDR, adapter change, or RDP reconnect).
            resetRhiResources();
            m_rhi = rhi();
            m_framesInFlight = m_rhi ? qMax(1, m_rhi->resourceLimit(QRhi::FramesInFlight)) : 2;
            if (rhiChanged) {
                m_atlasLost = true;
                shrinkUploadIndexBuffer(m_maskUploads);
                shrinkUploadIndexBuffer(m_colorUploads);
                shrinkStagingBuffer(m_maskUploadData);
                shrinkStagingBuffer(m_colorUploadData);
            }
        }

        const int sampleCount = renderTarget()->sampleCount();
        QRhiRenderPassDescriptor *rpDesc = renderTarget()->renderPassDescriptor();

        if (!m_corners) {
            auto failInit = [this](const char *what) {
                qWarning("tenebraetermy: failed to create %s", what);
                resetRhiResources();
            };

            m_corners.reset(m_rhi->newBuffer(QRhiBuffer::Immutable, QRhiBuffer::VertexBuffer, 8 * sizeof(float)));
            if (!m_corners->create()) { failInit("corner vertex buffer"); return; }
            m_cornersUploaded = false;

            m_instances.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::VertexBuffer, 4096 * kInstanceStride));
            if (!m_instances->create()) { failInit("instance vertex buffer"); return; }
            m_instanceUploadFrames = m_framesInFlight;

            m_uniforms.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::UniformBuffer, kUniformSize));
            if (!m_uniforms->create()) { failInit("uniform buffer"); return; }

            m_maskAtlasSize = m_wantedMaskAtlasSize;
            m_maskAtlas.reset(m_rhi->newTexture(QRhiTexture::R8, QSize(m_maskAtlasSize, m_maskAtlasSize)));
            if (!m_maskAtlas->create()) { failInit("mask atlas texture"); return; }

            m_colorAtlasSize = m_wantedColorAtlasSize;
            m_colorAtlas.reset(m_rhi->newTexture(QRhiTexture::RGBA8, QSize(m_colorAtlasSize, m_colorAtlasSize)));
            if (!m_colorAtlas->create()) { failInit("color atlas texture"); return; }

            m_maskSampler.reset(m_rhi->newSampler(QRhiSampler::Nearest, QRhiSampler::Nearest, QRhiSampler::None,
                                                  QRhiSampler::ClampToEdge, QRhiSampler::ClampToEdge));
            if (!m_maskSampler->create()) { failInit("mask sampler"); return; }

            m_colorSampler.reset(m_rhi->newSampler(QRhiSampler::Linear, QRhiSampler::Linear, QRhiSampler::None,
                                                   QRhiSampler::ClampToEdge, QRhiSampler::ClampToEdge));
            if (!m_colorSampler->create()) { failInit("color sampler"); return; }

            m_srb.reset(m_rhi->newShaderResourceBindings());
            m_srb->setBindings({
                QRhiShaderResourceBinding::uniformBuffer(0, QRhiShaderResourceBinding::VertexStage, m_uniforms.get()),
                QRhiShaderResourceBinding::sampledTexture(1, QRhiShaderResourceBinding::FragmentStage,
                                                          m_maskAtlas.get(), m_maskSampler.get()),
                QRhiShaderResourceBinding::sampledTexture(2, QRhiShaderResourceBinding::FragmentStage,
                                                          m_colorAtlas.get(), m_colorSampler.get()),
            });
            if (!m_srb->create()) { failInit("shader resource bindings"); return; }
        }

        if (m_pipeline && m_sampleCount == sampleCount && m_renderPassDescriptor == rpDesc)
            return;

        m_pipeline.reset(m_rhi->newGraphicsPipeline());
        QRhiGraphicsPipeline::TargetBlend blend;
        blend.enable = true; // premultiplied alpha
        blend.srcColor = QRhiGraphicsPipeline::One;
        blend.dstColor = QRhiGraphicsPipeline::OneMinusSrcAlpha;
        blend.srcAlpha = QRhiGraphicsPipeline::One;
        blend.dstAlpha = QRhiGraphicsPipeline::OneMinusSrcAlpha;
        m_pipeline->setTargetBlends({blend});
        m_pipeline->setTopology(QRhiGraphicsPipeline::TriangleStrip);
        m_pipeline->setShaderStages({
            {QRhiShaderStage::Vertex, cachedVertexShader()},
            {QRhiShaderStage::Fragment, cachedFragmentShader()},
        });

        QRhiVertexInputLayout layout;
        layout.setBindings({
            {2 * sizeof(float)},                                       // quad corners
            {kInstanceStride, QRhiVertexInputBinding::PerInstance},    // one instance per quad
        });
        layout.setAttributes({
            {0, 0, QRhiVertexInputAttribute::Float2, 0},
            {1, 1, QRhiVertexInputAttribute::Float2, 0},
            {1, 2, QRhiVertexInputAttribute::Float2, 8},
            {1, 3, QRhiVertexInputAttribute::Half4, 16},
            {1, 4, QRhiVertexInputAttribute::UNormByte4, 24},
            {1, 5, QRhiVertexInputAttribute::UNormByte, 28},
        });
        m_pipeline->setVertexInputLayout(layout);
        m_pipeline->setShaderResourceBindings(m_srb.get());
        m_pipeline->setRenderPassDescriptor(rpDesc);
        m_pipeline->setSampleCount(sampleCount);
        if (!m_pipeline->create()) {
            qWarning("tenebraetermy: failed to create graphics pipeline");
            m_pipeline.reset();
            return;
        }
        m_sampleCount = sampleCount;
        m_renderPassDescriptor = rpDesc;
    }

    // Runs on the render thread while the GUI thread is blocked, so the session is safe to use.
    void synchronize(QQuickRhiItem *item) override
    {
        TerminalSession *session = static_cast<TerminalView *>(item)->session();
        const bool resetUploads = (m_atlasLost || session != m_lastSession);
        if (resetUploads) {
            session->resetAtlas();
            m_atlasLost = false;
            m_lastSession = session;
        }
        const int prevMaskSize = m_wantedMaskAtlasSize;
        const int prevColorSize = m_wantedColorAtlasSize;

        session->prepareFrame();
        m_wantedMaskAtlasSize = int(session->frameMaskAtlasSize());
        m_wantedColorAtlasSize = int(session->frameColorAtlasSize());
        const quint64 maskGen = session->frameMaskAtlasGeneration();
        const quint64 colorGen = session->frameColorAtlasGeneration();
        const bool maskReset =
            resetUploads || m_wantedMaskAtlasSize != prevMaskSize || maskGen != m_maskAtlasGen;
        const bool colorReset =
            resetUploads || m_wantedColorAtlasSize != prevColorSize || colorGen != m_colorAtlasGen;
        m_maskAtlasGen = maskGen;
        m_colorAtlasGen = colorGen;

        const quint64 frameGen = session->frameGeneration();
        if (resetUploads || frameGen == 0 || frameGen != m_lastFrameGen) {
            auto instances = session->frameInstances();
            m_instanceData.assign(instances.begin(), instances.end());
            m_instanceCount = session->frameInstanceCount();
            m_lastFrameGen = frameGen;
            m_instanceUploadFrames = m_framesInFlight;
        }

        // Append rather than overwrite if an earlier synchronize() wasn't followed by render(),
        // so glyph uploads queued by Rust are never silently dropped.
        auto maskUploads = session->frameMaskUploads();
        auto maskData = session->frameMaskUploadData();
        mergeUploads(m_maskUploads, m_maskUploadData, maskUploads, maskData, maskReset);

        auto colorUploads = session->frameColorUploads();
        auto colorData = session->frameColorUploadData();
        mergeUploads(m_colorUploads, m_colorUploadData, colorUploads, colorData, colorReset);

        // The render target holds premultiplied alpha (see the fragment shader), so the clear
        // color must be premultiplied too.
        const quint32 c = session->frameClearColor();
        const float alpha = float((c >> 24) & 0xff) / 255.0f;
        m_clearColor = QColor::fromRgbF(float((c >> 16) & 0xff) / 255.0f * alpha,
                                        float((c >> 8) & 0xff) / 255.0f * alpha,
                                        float(c & 0xff) / 255.0f * alpha, alpha);
    }

    void render(QRhiCommandBuffer *cb) override
    {
        if (!m_rhi || !m_corners || !m_instances || !m_uniforms || !m_maskAtlas || !m_colorAtlas || !m_srb) {
            cb->beginPass(renderTarget(), m_clearColor, {1.0f, 0});
            cb->endPass();
            return;
        }

        QRhiResourceUpdateBatch *batch = m_rhi->nextResourceUpdateBatch();

        if (!m_cornersUploaded) {
            static const float corners[] = {0, 0, 1, 0, 0, 1, 1, 1};
            batch->uploadStaticBuffer(m_corners.get(), corners);
            m_cornersUploaded = true;
        }

        // Recreate textures when an atlas grows or shrinks, and refresh SRB bindings so Vulkan
        // descriptor sets point to the new image views.
        bool srbDirty = false;
        bool resourcesOk = true;
        if (m_maskAtlasSize != m_wantedMaskAtlasSize) {
            m_maskAtlasSize = m_wantedMaskAtlasSize;
            m_maskAtlas->setPixelSize(QSize(m_maskAtlasSize, m_maskAtlasSize));
            if (!m_maskAtlas->create()) {
                qWarning("tenebraetermy: failed to resize mask atlas texture");
                resourcesOk = false;
            }
            srbDirty = true;
        }
        if (m_colorAtlasSize != m_wantedColorAtlasSize) {
            m_colorAtlasSize = m_wantedColorAtlasSize;
            m_colorAtlas->setPixelSize(QSize(m_colorAtlasSize, m_colorAtlasSize));
            if (!m_colorAtlas->create()) {
                qWarning("tenebraetermy: failed to resize color atlas texture");
                resourcesOk = false;
            }
            srbDirty = true;
        }
        if (srbDirty && resourcesOk && !m_srb->create()) {
            qWarning("tenebraetermy: failed to update shader resource bindings");
            resourcesOk = false;
        }

        if (resourcesOk) {
            uploadAtlas(batch, m_maskAtlas.get(), m_maskUploads, m_maskUploadData, 1);
            uploadAtlas(batch, m_colorAtlas.get(), m_colorUploads, m_colorUploadData, 4);
        }

        const quint32 bytes = m_instanceCount * kInstanceStride;
        constexpr quint32 kMinInstanceBufferBytes = 4096 * kInstanceStride;
        if (bytes > m_instances->size()) {
            m_instances->setSize(qNextPowerOfTwo(bytes));
            if (!m_instances->create()) {
                qWarning("tenebraetermy: failed to grow instance buffer");
                resourcesOk = false;
            }
            m_instanceUploadFrames = m_framesInFlight;
            m_smallInstanceFrames = 0;
        } else if (m_instances->size() > kMinInstanceBufferBytes && bytes * 4 < m_instances->size()) {
            if (++m_smallInstanceFrames >= 60) {
                const quint32 targetSize = qMax(kMinInstanceBufferBytes, qNextPowerOfTwo(qMax(bytes, quint32(1))));
                m_instances->setSize(targetSize);
                if (!m_instances->create()) {
                    qWarning("tenebraetermy: failed to shrink instance buffer");
                    resourcesOk = false;
                }
                if (m_instanceData.capacity() > targetSize * 2) {
                    std::vector<uint8_t> compact(m_instanceData.begin(), m_instanceData.end());
                    m_instanceData.swap(compact);
                }
                m_instanceUploadFrames = m_framesInFlight;
                m_smallInstanceFrames = 0;
            }
        } else {
            m_smallInstanceFrames = 0;
        }
        if (resourcesOk && bytes && m_instanceUploadFrames > 0) {
            batch->updateDynamicBuffer(m_instances.get(), 0, bytes, m_instanceData.data());
            --m_instanceUploadFrames;
        }

        const QSize size = renderTarget()->pixelSize();
        const bool canDraw = resourcesOk && m_pipeline && !m_atlasLost && m_instanceCount > 0 && !size.isEmpty();
        if (canDraw) {
            float uniforms[24] = {};
            const QMatrix4x4 clip = m_rhi->clipSpaceCorrMatrix();
            std::memcpy(uniforms, clip.constData(), 16 * sizeof(float));
            uniforms[16] = float(size.width());
            uniforms[17] = float(size.height());
            uniforms[18] = uniforms[19] = float(m_maskAtlasSize);
            uniforms[20] = uniforms[21] = float(m_colorAtlasSize);
            batch->updateDynamicBuffer(m_uniforms.get(), 0, kUniformSize, uniforms);
        }

        cb->beginPass(renderTarget(), m_clearColor, {1.0f, 0}, batch);
        if (canDraw) {
            cb->setGraphicsPipeline(m_pipeline.get());
            cb->setViewport(QRhiViewport(0, 0, float(size.width()), float(size.height())));
            cb->setShaderResources();
            const QRhiCommandBuffer::VertexInput inputs[] = {{m_corners.get(), 0}, {m_instances.get(), 0}};
            cb->setVertexInput(0, 2, inputs);
            cb->draw(4, m_instanceCount);
        }
        cb->endPass();

        // The atlas was lost during a mid-stream RHI swap: render again with a full glyph upload.
        if (m_atlasLost)
            update();
    }

private:
    void resetRhiResources()
    {
        m_pipeline.reset();
        m_srb.reset();
        m_corners.reset();
        m_instances.reset();
        m_uniforms.reset();
        m_maskAtlas.reset();
        m_colorAtlas.reset();
        m_maskSampler.reset();
        m_colorSampler.reset();
        m_cornersUploaded = false;
        m_maskAtlasSize = 0;
        m_colorAtlasSize = 0;
        m_maskAtlasGen = 0;
        m_colorAtlasGen = 0;
        m_sampleCount = 0;
        m_renderPassDescriptor = nullptr;
        m_smallInstanceFrames = 0;
        m_lastFrameGen = 0;
        m_instanceUploadFrames = m_framesInFlight;
    }

    static void uploadAtlas(QRhiResourceUpdateBatch *batch, QRhiTexture *tex,
                            std::vector<quint32> &uploads, std::vector<uint8_t> &uploadData,
                            quint32 bytesPerPixel)
    {
        if (uploads.empty())
            return;
        std::vector<QRhiTextureUploadEntry> entries;
        entries.reserve(uploads.size() / 5);
        for (size_t i = 0; i + 5 <= uploads.size(); i += 5) {
            const quint32 x = uploads[i], y = uploads[i + 1];
            const quint32 w = uploads[i + 2], h = uploads[i + 3], offset = uploads[i + 4];
            QRhiTextureSubresourceUploadDescription desc(uploadData.data() + offset,
                                                         w * h * bytesPerPixel);
            desc.setSourceSize(QSize(int(w), int(h)));
            desc.setDestinationTopLeft(QPoint(int(x), int(y)));
            entries.emplace_back(0, 0, desc);
        }
        QRhiTextureUploadDescription upload;
        upload.setEntries(entries.cbegin(), entries.cend());
        batch->uploadTexture(tex, upload);
        shrinkUploadIndexBuffer(uploads);
        shrinkStagingBuffer(uploadData);
    }

    QRhi *m_rhi = nullptr;
    int m_sampleCount = 0;
    QRhiRenderPassDescriptor *m_renderPassDescriptor = nullptr;
    TerminalSession *m_lastSession = nullptr;
    std::unique_ptr<QRhiBuffer> m_corners;
    std::unique_ptr<QRhiBuffer> m_instances;
    std::unique_ptr<QRhiBuffer> m_uniforms;
    std::unique_ptr<QRhiTexture> m_maskAtlas;
    std::unique_ptr<QRhiTexture> m_colorAtlas;
    std::unique_ptr<QRhiSampler> m_maskSampler;
    std::unique_ptr<QRhiSampler> m_colorSampler;
    std::unique_ptr<QRhiShaderResourceBindings> m_srb;
    std::unique_ptr<QRhiGraphicsPipeline> m_pipeline;
    bool m_cornersUploaded = false;
    bool m_atlasLost = true;
    int m_maskAtlasSize = 0;
    int m_wantedMaskAtlasSize = 1024;
    quint64 m_maskAtlasGen = 0;
    int m_colorAtlasSize = 0;
    int m_wantedColorAtlasSize = 16;
    quint64 m_colorAtlasGen = 0;
    int m_smallInstanceFrames = 0;
    int m_framesInFlight = 2;
    int m_instanceUploadFrames = 2;
    quint64 m_lastFrameGen = 0;

    std::vector<uint8_t> m_instanceData;
    quint32 m_instanceCount = 0;
    std::vector<quint32> m_maskUploads;
    std::vector<uint8_t> m_maskUploadData;
    std::vector<quint32> m_colorUploads;
    std::vector<uint8_t> m_colorUploadData;
    QColor m_clearColor = Qt::black;
};

} // namespace

TerminalView::TerminalView(QQuickItem *parent)
    : QQuickRhiItem(parent)
    , m_session(nullptr)
{
    attach(new TerminalSession);
    setFlag(ItemAcceptsInputMethod, true);
    setAcceptedMouseButtons(Qt::AllButtons);
    setAcceptHoverEvents(true);
    // Blend the rendered texture (premultiplied alpha) so a translucent background shows through.
    setAlphaBlending(true);
    setCursor(Qt::IBeamCursor);
    m_selectionScrollTimer.setInterval(35);
    connect(&m_selectionScrollTimer, &QTimer::timeout, this, [this] {
        if (!m_session || !m_session->selectionAutoScroll(m_dragPosPx.x(), m_dragPosPx.y(), true))
            m_selectionScrollTimer.stop();
    });
}

void TerminalView::attach(TerminalSession *session)
{
    m_session = session;
    session->setParent(this);
    QQmlEngine::setObjectOwnership(session, QQmlEngine::CppOwnership);
    connect(session, &TerminalSession::redrawRequested, this, [this] {
        if (m_resourcesActive)
            update();
        if (hasActiveFocus())
            updateInputMethodCursor();
    });
    // Count double/triple clicks with the desktop's double-click speed, like the rest of Qt.
    session->setDoubleClickInterval(QGuiApplication::styleHints()->mouseDoubleClickInterval());
}

TerminalSession *TerminalView::releaseSession()
{
    m_selectionScrollTimer.stop();
    TerminalSession *session = m_session;
    disconnect(session, nullptr, this, nullptr);
    session->setFocused(false);
    session->setParent(nullptr);
    // An idle session (no shell starts without setStartup) until this view goes away.
    attach(new TerminalSession);
    Q_EMIT sessionChanged();
    update();
    return session;
}

void TerminalView::adoptSession(TerminalSession *session)
{
    if (!session || session == m_session)
        return;
    TerminalSession *idle = m_session;
    disconnect(idle, nullptr, this, nullptr);
    idle->deleteLater();
    attach(session);
    // TerminalRenderer::synchronize detects the session change and resets the atlas automatically.
    updateSessionSize();
    session->setFocused(hasActiveFocus());
    Q_EMIT sessionChanged();
    update();
}

QQuickRhiItemRenderer *TerminalView::createRenderer()
{
    return new TerminalRenderer;
}

qreal TerminalView::devicePixelRatio() const
{
    return window() ? window()->effectiveDevicePixelRatio() : 1.0;
}

void TerminalView::updateSessionSize()
{
    const qreal dpr = devicePixelRatio();
    // The same logical DPI Qt uses to turn point sizes into pixels for its own text.
    const qreal dpi = window() && window()->screen() ? window()->screen()->logicalDotsPerInchY() : 96.0;
    m_session->resize(qRound(width() * dpr), qRound(height() * dpr), dpr, dpi);
}

bool TerminalView::event(QEvent *event)
{
    // The terminal wants every key (Ctrl+W, Tab, ...): don't let shortcuts or focus chains steal them.
    if (event->type() == QEvent::ShortcutOverride) {
        event->accept();
        return true;
    }
    return QQuickRhiItem::event(event);
}

void TerminalView::updateLinkPointer(Qt::KeyboardModifiers modifiers)
{
    if (m_pointerHidden)
        return;
    setCursor(m_overLink && (modifiers & Qt::ControlModifier) ? Qt::PointingHandCursor : Qt::IBeamCursor);
}

void TerminalView::keyReleaseEvent(QKeyEvent *event)
{
    if (event->key() == Qt::Key_Control)
        updateLinkPointer(event->modifiers() & ~Qt::ControlModifier);
    QQuickRhiItem::keyReleaseEvent(event);
}

void TerminalView::hoverLeaveEvent(QHoverEvent *event)
{
    m_overLink = false;
    if (!m_pointerHidden)
        setCursor(Qt::IBeamCursor);
    m_session->mouseLeave();
    QQuickRhiItem::hoverLeaveEvent(event);
}

void TerminalView::keyPressEvent(QKeyEvent *event)
{
    if (event->key() == Qt::Key_Control)
        updateLinkPointer(event->modifiers() | Qt::ControlModifier);
    // On Windows, AltGr reports Ctrl+Alt and produces printable text (e.g. Polish ś on AltGr+S).
    // Don't let Ctrl+Alt+* shortcuts (like RenameTab = Ctrl+Alt+S) hijack AltGr character input.
    const QString text = event->text();
    const bool altGrPrintable =
        (event->modifiers() & (Qt::ControlModifier | Qt::AltModifier)) == (Qt::ControlModifier | Qt::AltModifier)
        && !text.isEmpty() && text.at(0).unicode() >= 0x20 && text.at(0).unicode() != 0x7f;
    // The key press as a portable key sequence ("Ctrl+Shift+T"), matched against the shortcuts.
    QString sequence;
    if (!altGrPrintable) {
        const Qt::KeyboardModifiers seqMods = event->modifiers() & ~(Qt::KeypadModifier | Qt::GroupSwitchModifier);
        sequence = QKeySequence(QKeyCombination(seqMods, Qt::Key(event->key()))).toString(QKeySequence::PortableText);
    }
    // Shortcuts for interface actions (tabs, panes, search) arrive as the session's
    // actionRequested signal; here we only learn whether the key was used.
    if (m_session->keyPress(event->key(), modifiers(event->modifiers()), text, sequence) == 0) {
        event->ignore();
        return;
    }
    if (m_hidePointerWhileTyping && !m_pointerHidden) {
        setCursor(Qt::BlankCursor);
        m_pointerHidden = true;
    }
    event->accept();
}

void TerminalView::inputMethodEvent(QInputMethodEvent *event)
{
    const QString preedit = event->preeditString();
    if (m_preeditText != preedit) {
        m_preeditText = preedit;
        Q_EMIT preeditTextChanged();
    }
    if (!event->commitString().isEmpty()) {
        m_session->commitText(event->commitString());
        if (!m_preeditText.isEmpty()) {
            m_preeditText.clear();
            Q_EMIT preeditTextChanged();
        }
    }
    updateInputMethodCursor();
    event->accept();
}

QVariant TerminalView::inputMethodQuery(Qt::InputMethodQuery query) const
{
    switch (query) {
    case Qt::ImEnabled:
        return true;
    case Qt::ImCursorRectangle:
        return m_session->cursorRect();
    case Qt::ImHints:
        return int(Qt::ImhNoPredictiveText | Qt::ImhNoAutoUppercase | Qt::ImhPreferLatin);
    default:
        return QQuickRhiItem::inputMethodQuery(query);
    }
}

void TerminalView::showPointer()
{
    if (m_pointerHidden) {
        setCursor(Qt::IBeamCursor);
        m_pointerHidden = false;
    }
}

void TerminalView::mousePressEvent(QMouseEvent *event)
{
    m_lastPressTimestamp = event->timestamp();
    showPointer();
    forceActiveFocus(Qt::MouseFocusReason);
    const QPointF p = event->position() * devicePixelRatio();
    if (m_session->mousePress(p.x(), p.y(), int(event->button()), modifiers(event->modifiers())) == 1)
        Q_EMIT contextMenuRequested(event->position());
    event->accept();
}

void TerminalView::mouseDoubleClickEvent(QMouseEvent *event)
{
    // The session counts clicks itself. Qt delivers the second click of a double-click as a press
    // *and* a double-click with the same timestamp; counting both would turn every double-click
    // (select word) into a triple-click (select line). Only count it if no press came with it.
    if (event->timestamp() != m_lastPressTimestamp)
        mousePressEvent(event);
    else
        event->accept();
}

void TerminalView::mouseReleaseEvent(QMouseEvent *event)
{
    m_selectionScrollTimer.stop();
    const QPointF p = event->position() * devicePixelRatio();
    m_session->mouseRelease(p.x(), p.y(), int(event->button()), modifiers(event->modifiers()));
    event->accept();
}

void TerminalView::mouseUngrabEvent()
{
    m_selectionScrollTimer.stop();
    QQuickRhiItem::mouseUngrabEvent();
}

void TerminalView::mouseMoveEvent(QMouseEvent *event)
{
    showPointer();
    const QPointF p = event->position() * devicePixelRatio();
    m_dragPosPx = p;
    m_overLink = m_session->mouseMove(p.x(), p.y(), int(event->buttons().toInt()),
                                      modifiers(event->modifiers())) == 1;
    updateLinkPointer(event->modifiers());
    if ((event->buttons() & Qt::LeftButton) && m_session->selectionAutoScroll(p.x(), p.y(), false)) {
        if (!m_selectionScrollTimer.isActive())
            m_selectionScrollTimer.start();
    } else if (m_selectionScrollTimer.isActive()) {
        m_selectionScrollTimer.stop();
    }
    event->accept();
}

void TerminalView::hoverMoveEvent(QHoverEvent *event)
{
    // Hover events can arrive without the mouse moving (e.g. when content changes); only real
    // movement shows the pointer again.
    if (event->position() != event->oldPosF())
        showPointer();
    const QPointF p = event->position() * devicePixelRatio();
    m_overLink = m_session->mouseMove(p.x(), p.y(), 0, modifiers(event->modifiers())) == 1;
    updateLinkPointer(event->modifiers());
    event->accept();
}

void TerminalView::wheelEvent(QWheelEvent *event)
{
    showPointer();
    const QPointF p = event->position() * devicePixelRatio();
    // Pixel-precise scrolling only for touchpads and other devices that scroll in phases
    // (begin/update/end). Mouse wheels scroll by notches times the "lines per step" setting: on
    // Wayland they report a pixel distance too (about 15 px per notch) and may even be labelled
    // as a touchpad, so neither the pixel distance nor the device type tells them apart.
    const bool precise = event->phase() != Qt::NoScrollPhase;
    m_session->wheel(p.x(), p.y(), event->angleDelta().y(), precise ? event->pixelDelta().y() : 0,
                     modifiers(event->modifiers()));
    event->accept();
}

void TerminalView::updateInputMethodCursor()
{
    const QRectF rect = m_session ? m_session->cursorRect() : QRectF();
    if (rect != m_lastCursorRect) {
        m_lastCursorRect = rect;
        Q_EMIT cursorRectChanged();
        if (QInputMethod *im = QGuiApplication::inputMethod())
            im->update(Qt::ImCursorRectangle);
    }
}

void TerminalView::focusInEvent(QFocusEvent *event)
{
    QQuickRhiItem::focusInEvent(event);
    m_session->setFocused(true);
    updateInputMethodCursor();
}

void TerminalView::focusOutEvent(QFocusEvent *event)
{
    m_selectionScrollTimer.stop();
    QQuickRhiItem::focusOutEvent(event);
    if (!m_preeditText.isEmpty()) {
        m_preeditText.clear();
        Q_EMIT preeditTextChanged();
    }
    m_session->setFocused(false);
}

void TerminalView::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickRhiItem::geometryChange(newGeometry, oldGeometry);
    updateSessionSize();
}

void TerminalView::updateVisibilityResources()
{
    QQuickWindow *win = window();
    const bool windowInactive = win && (!win->isVisible() || win->visibility() == QWindow::Minimized);
    const bool shouldRender = isVisible() && !windowInactive;
    if (shouldRender) {
        m_hasBeenVisible = true;
        if (!m_resourcesActive) {
            m_resourcesActive = true;
            setFlag(ItemHasContents, true);
            update();
        }
    } else if (m_resourcesActive && (m_hasBeenVisible || !isVisible())) {
        // Hidden tab, minimized window, or hidden drop-down window: give back GPU render targets,
        // glyph atlases, and Rust frame caches (tens of MB on large screens).
        m_selectionScrollTimer.stop();
        m_resourcesActive = false;
        QQuickRhiItem::releaseResources();
        update();
        setFlag(ItemHasContents, false);
        m_session->releaseFrameMemory();
    }
}

void TerminalView::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickRhiItem::itemChange(change, value);
    if (change == ItemSceneChange) {
        disconnect(m_screenConn);
        disconnect(m_visibilityConn);
        if (QQuickWindow *win = value.window) {
            m_screenConn = connect(win, &QWindow::screenChanged, this, &TerminalView::updateSessionSize);
            m_visibilityConn = connect(win, &QWindow::visibilityChanged, this, &TerminalView::updateVisibilityResources);
        }
        updateSessionSize();
        updateVisibilityResources();
    } else if (change == ItemDevicePixelRatioHasChanged) {
        updateSessionSize();
    } else if (change == ItemVisibleHasChanged) {
        updateVisibilityResources();
    }
}

#include "terminalview.h"

#include <QtCore/QFile>
#include <QtGui/QKeyEvent>
#include <QtGui/QKeySequence>
#include <QtGui/QMatrix4x4>
#include <QtGui/QGuiApplication>
#include <QtGui/QScreen>
#include <QtGui/QStyleHints>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>
#include <rhi/qrhi.h>

#include <cstring>
#include <memory>
#include <vector>

namespace {

// Must match `frame::Instance`: pos(2) size(2) uv_pos(2) uv_size(2) color(4) kind(1) floats.
constexpr quint32 kInstanceStride = 13 * sizeof(float);
constexpr quint32 kUniformSize = 20 * sizeof(float);

QShader loadShader(rust::Slice<const uint8_t> data)
{
    return QShader::fromSerialized(
        QByteArray(reinterpret_cast<const char *>(data.data()), qsizetype(data.size())));
}

quint32 modifiers(Qt::KeyboardModifiers mods)
{
    return quint32(mods.toInt());
}

class TerminalRenderer : public QQuickRhiItemRenderer
{
public:
    void initialize(QRhiCommandBuffer *) override
    {
        if (m_rhi != rhi()) {
            m_pipeline.reset();
            m_rhi = rhi();
        }
        if (m_pipeline)
            return;

        m_corners.reset(m_rhi->newBuffer(QRhiBuffer::Immutable, QRhiBuffer::VertexBuffer, 8 * sizeof(float)));
        m_corners->create();
        m_cornersUploaded = false;

        m_instances.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::VertexBuffer, 4096 * kInstanceStride));
        m_instances->create();

        m_uniforms.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::UniformBuffer, kUniformSize));
        m_uniforms->create();

        m_atlasSize = m_wantedAtlasSize;
        m_atlas.reset(m_rhi->newTexture(QRhiTexture::RGBA8, QSize(m_atlasSize, m_atlasSize)));
        m_atlas->create();
        // The new texture is empty: drop queued uploads and have the session re-send every glyph.
        m_atlasLost = true;
        m_uploads.clear();

        m_sampler.reset(m_rhi->newSampler(QRhiSampler::Linear, QRhiSampler::Linear, QRhiSampler::None,
                                          QRhiSampler::ClampToEdge, QRhiSampler::ClampToEdge));
        m_sampler->create();

        m_srb.reset(m_rhi->newShaderResourceBindings());
        m_srb->setBindings({
            QRhiShaderResourceBinding::uniformBuffer(0, QRhiShaderResourceBinding::VertexStage, m_uniforms.get()),
            QRhiShaderResourceBinding::sampledTexture(1, QRhiShaderResourceBinding::FragmentStage, m_atlas.get(),
                                                      m_sampler.get()),
        });
        m_srb->create();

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
            {QRhiShaderStage::Vertex, loadShader(terminalVertexShader())},
            {QRhiShaderStage::Fragment, loadShader(terminalFragmentShader())},
        });

        QRhiVertexInputLayout layout;
        layout.setBindings({
            {2 * sizeof(float)},                                       // quad corners
            {kInstanceStride, QRhiVertexInputBinding::PerInstance},    // one instance per quad
        });
        layout.setAttributes({
            {0, 0, QRhiVertexInputAttribute::Float2, 0},
            {1, 1, QRhiVertexInputAttribute::Float2, 0},
            {1, 2, QRhiVertexInputAttribute::Float2, 2 * sizeof(float)},
            {1, 3, QRhiVertexInputAttribute::Float2, 4 * sizeof(float)},
            {1, 4, QRhiVertexInputAttribute::Float2, 6 * sizeof(float)},
            {1, 5, QRhiVertexInputAttribute::Float4, 8 * sizeof(float)},
            {1, 6, QRhiVertexInputAttribute::Float, 12 * sizeof(float)},
        });
        m_pipeline->setVertexInputLayout(layout);
        m_pipeline->setShaderResourceBindings(m_srb.get());
        m_pipeline->setRenderPassDescriptor(renderTarget()->renderPassDescriptor());
        m_pipeline->setSampleCount(renderTarget()->sampleCount());
        if (!m_pipeline->create())
            qWarning("tenebraetermy: failed to create graphics pipeline");
    }

    // Runs on the render thread while the GUI thread is blocked, so the session is safe to use.
    void synchronize(QQuickRhiItem *item) override
    {
        TerminalSession *session = static_cast<TerminalView *>(item)->session();
        if (m_atlasLost) {
            session->resetAtlas();
            m_atlasLost = false;
        }
        session->prepareFrame();
        m_wantedAtlasSize = int(session->frameAtlasSize());

        auto instances = session->frameInstances();
        m_instanceData.assign(instances.begin(), instances.end());
        m_instanceCount = session->frameInstanceCount();

        auto uploads = session->frameUploads();
        m_uploads.assign(uploads.begin(), uploads.end());
        auto data = session->frameUploadData();
        m_uploadData.assign(data.begin(), data.end());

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
        QRhiResourceUpdateBatch *batch = m_rhi->nextResourceUpdateBatch();

        if (!m_cornersUploaded) {
            static const float corners[] = {0, 0, 1, 0, 0, 1, 1, 1};
            batch->uploadStaticBuffer(m_corners.get(), corners);
            m_cornersUploaded = true;
        }

        // The atlas grew (the session started it over at the new size): a new, empty texture of
        // that size, which this frame's uploads fill.
        if (m_atlasSize != m_wantedAtlasSize) {
            m_atlasSize = m_wantedAtlasSize;
            m_atlas->setPixelSize(QSize(m_atlasSize, m_atlasSize));
            m_atlas->create();
        }

        if (!m_uploads.empty()) {
            std::vector<QRhiTextureUploadEntry> entries;
            entries.reserve(m_uploads.size() / 5);
            for (size_t i = 0; i + 5 <= m_uploads.size(); i += 5) {
                const quint32 x = m_uploads[i], y = m_uploads[i + 1];
                const quint32 w = m_uploads[i + 2], h = m_uploads[i + 3], offset = m_uploads[i + 4];
                QRhiTextureSubresourceUploadDescription desc(m_uploadData.data() + offset, w * h * 4);
                desc.setSourceSize(QSize(int(w), int(h)));
                desc.setDestinationTopLeft(QPoint(int(x), int(y)));
                entries.emplace_back(0, 0, desc);
            }
            QRhiTextureUploadDescription upload;
            upload.setEntries(entries.cbegin(), entries.cend());
            batch->uploadTexture(m_atlas.get(), upload);
            m_uploads.clear();
        }

        const quint32 bytes = m_instanceCount * kInstanceStride;
        if (bytes > m_instances->size()) {
            m_instances->setSize(qNextPowerOfTwo(bytes));
            m_instances->create();
        }
        if (bytes)
            batch->updateDynamicBuffer(m_instances.get(), 0, bytes, m_instanceData.data());

        const QSize size = renderTarget()->pixelSize();
        float uniforms[20];
        const QMatrix4x4 clip = m_rhi->clipSpaceCorrMatrix();
        std::memcpy(uniforms, clip.constData(), 16 * sizeof(float));
        uniforms[16] = float(size.width());
        uniforms[17] = float(size.height());
        uniforms[18] = uniforms[19] = float(m_atlasSize);
        batch->updateDynamicBuffer(m_uniforms.get(), 0, kUniformSize, uniforms);

        cb->beginPass(renderTarget(), m_clearColor, {1.0f, 0}, batch);
        if (m_instanceCount) {
            cb->setGraphicsPipeline(m_pipeline.get());
            cb->setViewport(QRhiViewport(0, 0, float(size.width()), float(size.height())));
            cb->setShaderResources();
            const QRhiCommandBuffer::VertexInput inputs[] = {{m_corners.get(), 0}, {m_instances.get(), 0}};
            cb->setVertexInput(0, 2, inputs);
            cb->draw(4, m_instanceCount);
        }
        cb->endPass();

        // The atlas was recreated during this frame: render again with a full glyph upload.
        if (m_atlasLost)
            update();
    }

private:
    QRhi *m_rhi = nullptr;
    std::unique_ptr<QRhiBuffer> m_corners;
    std::unique_ptr<QRhiBuffer> m_instances;
    std::unique_ptr<QRhiBuffer> m_uniforms;
    std::unique_ptr<QRhiTexture> m_atlas;
    std::unique_ptr<QRhiSampler> m_sampler;
    std::unique_ptr<QRhiShaderResourceBindings> m_srb;
    std::unique_ptr<QRhiGraphicsPipeline> m_pipeline;
    bool m_cornersUploaded = false;
    bool m_atlasLost = true;
    // The atlas texture's size, and the size the session's atlas has now.
    int m_atlasSize = 0;
    int m_wantedAtlasSize = 1024;

    std::vector<uint8_t> m_instanceData;
    quint32 m_instanceCount = 0;
    std::vector<quint32> m_uploads;
    std::vector<uint8_t> m_uploadData;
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
}

void TerminalView::attach(TerminalSession *session)
{
    m_session = session;
    session->setParent(this);
    QQmlEngine::setObjectOwnership(session, QQmlEngine::CppOwnership);
    connect(session, &TerminalSession::redrawRequested, this, &QQuickItem::update);
    // Count double/triple clicks with the desktop's double-click speed, like the rest of Qt.
    session->setDoubleClickInterval(QGuiApplication::styleHints()->mouseDoubleClickInterval());
}

TerminalSession *TerminalView::releaseSession()
{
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
    // This view's renderer starts with an empty glyph atlas; the session re-sends its glyphs
    // (TerminalRenderer::synchronize), and gets this view's size.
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
    m_session->mouseLeave();
    QQuickRhiItem::hoverLeaveEvent(event);
}

void TerminalView::keyPressEvent(QKeyEvent *event)
{
    if (event->key() == Qt::Key_Control)
        updateLinkPointer(event->modifiers() | Qt::ControlModifier);
    // The key press as a portable key sequence ("Ctrl+Shift+T"), matched against the shortcuts.
    const QString sequence = QKeySequence(event->keyCombination()).toString(QKeySequence::PortableText);
    // Shortcuts for interface actions (tabs, panes, search) arrive as the session's
    // actionRequested signal; here we only learn whether the key was used.
    if (m_session->keyPress(event->key(), modifiers(event->modifiers()), event->text(), sequence) == 0) {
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
    if (!event->commitString().isEmpty())
        m_session->commitText(event->commitString());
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
    const QPointF p = event->position() * devicePixelRatio();
    m_session->mouseRelease(p.x(), p.y(), int(event->button()), modifiers(event->modifiers()));
    event->accept();
}

void TerminalView::mouseMoveEvent(QMouseEvent *event)
{
    showPointer();
    const QPointF p = event->position() * devicePixelRatio();
    m_overLink = m_session->mouseMove(p.x(), p.y(), int(event->buttons().toInt()),
                                      modifiers(event->modifiers())) == 1;
    updateLinkPointer(event->modifiers());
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

void TerminalView::focusInEvent(QFocusEvent *event)
{
    QQuickRhiItem::focusInEvent(event);
    m_session->setFocused(true);
}

void TerminalView::focusOutEvent(QFocusEvent *event)
{
    QQuickRhiItem::focusOutEvent(event);
    m_session->setFocused(false);
}

void TerminalView::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickRhiItem::geometryChange(newGeometry, oldGeometry);
    updateSessionSize();
}

void TerminalView::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickRhiItem::itemChange(change, value);
    if (change == ItemDevicePixelRatioHasChanged || change == ItemSceneChange)
        updateSessionSize();
    // A hidden view (a tab in the background) gives back its GPU memory: its render target is the
    // size of the view (tens of MB on a large screen) and it has a glyph atlas. Without content
    // Qt Quick drops the item's node, and with it the renderer; showing the view makes a new one,
    // which uploads the glyphs again (see TerminalRenderer::initialize).
    // (update() first: the content must be marked changed for Qt Quick to drop the node.)
    if (change == ItemVisibleHasChanged) {
        if (value.boolValue) {
            setFlag(ItemHasContents, true);
            update();
        } else {
            // Let go of the node first (as when the item leaves the scene), or the item would
            // keep a pointer to the node Qt Quick is about to delete.
            QQuickRhiItem::releaseResources();
            update();
            setFlag(ItemHasContents, false);
        }
    }
}

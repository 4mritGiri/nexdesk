use core::net::SocketAddr;
use core::num::NonZeroU16;
use core::time::Duration;
use std::sync::Arc;

use ironrdp_connector::connection_activation::ConnectionActivationState;
use ironrdp_connector::{ConnectionResult, ConnectorResult};
use ironrdp_core::WriteBuf;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_displaycontrol::pdu::MonitorLayoutEntry;
#[cfg(all(windows, feature = "dvc-com-plugin"))]
use ironrdp_dvc::DvcProcessor as _;
use ironrdp_echo::client::EchoClient;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_graphics::pointer::DecodedPointer;
use ironrdp_pdu::input::MousePdu;
use ironrdp_pdu::input::fast_path::FastPathInputEvent;
use ironrdp_pdu::input::mouse::PointerFlags;
#[cfg(any(feature = "dvc-pipe-proxy", all(windows, feature = "dvc-com-plugin")))]
use ironrdp_pdu::pdu_other_err;
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason, SessionResult, fast_path};
use ironrdp_svc::SvcMessage;
use ironrdp_tokio::reqwest::ReqwestNetworkClient;
use ironrdp_tokio::{FramedWrite, single_sequence_step_read, split_tokio_framed};
use smallvec::SmallVec;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
#[cfg(any(feature = "clipboard", all(windows, feature = "dvc-com-plugin")))]
use tracing::error;
#[cfg(feature = "clipboard")]
use tracing::warn;
use tracing::{debug, info, trace};

#[cfg(feature = "clipboard")]
use crate::config::ClipboardType;
#[cfg(feature = "clipboard")]
use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackendFactory};
#[cfg(all(windows, feature = "dvc-com-plugin"))]
use ironrdp_dvc_com_plugin::load_dvc_plugin;
#[cfg(feature = "dvc-pipe-proxy")]
use ironrdp_dvc_pipe_proxy::DvcNamedPipeProxy;
#[cfg(feature = "sound")]
use ironrdp_rdpsnd_native::cpal;

use crate::config::{Config, RDCleanPathConfig, Transport};

// ── Public event types ────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum RdpOutputEvent {
    /// NexDesk patch: the remote picture changed. The pixels are in the shared frame, which is
    /// updated in place (only the changed area is converted); this event is sent again only
    /// after the window has picked the last one up ([`SharedFrame::pending`]), so a slow window
    /// never builds a queue of whole-desktop copies and always shows the newest picture.
    Frame(Arc<SharedFrame>),
    Image {
        buffer: Vec<u32>,
        width: NonZeroU16,
        height: NonZeroU16,
    },
    ConnectionFailure(ironrdp_connector::ConnectorError),
    /// NexDesk patch: which step of connecting is running (for display and logs).
    Stage(&'static str),
    /// NexDesk patch: the security the server chose, once known (`nla`: the sign-in is
    /// checked before the session starts, CredSSP).
    Security { nla: bool },
    PointerDefault,
    PointerHidden,
    PointerPosition {
        x: u16,
        y: u16,
    },
    PointerBitmap(Arc<DecodedPointer>),
    Terminated(SessionResult<GracefulDisconnectReason>),
}

/// NexDesk patch: the remote picture shared between the protocol engine and the window.
#[derive(Debug, Default)]
pub struct SharedFrame {
    pub pixels: std::sync::Mutex<FramePixels>,
    /// Set when a [`RdpOutputEvent::Frame`] is on its way; the window clears it *before* it
    /// reads the pixels, so a change made while it reads is announced again.
    pub pending: core::sync::atomic::AtomicBool,
}

/// `0x00RRGGBB` pixels, row by row.
#[derive(Debug, Default)]
pub struct FramePixels {
    pub buf: Vec<u32>,
    pub width: u16,
    pub height: u16,
}

impl SharedFrame {
    /// Copy the area `r` (inclusive) of `image` in, or all of it when the size changed.
    fn update(&self, image: &DecodedImage, r: &ironrdp_pdu::geometry::InclusiveRectangle) {
        let (w, h) = (image.width(), image.height());
        let mut px = self.pixels.lock().unwrap_or_else(|p| p.into_inner());
        let full = px.width != w || px.height != h;
        if full {
            px.width = w;
            px.height = h;
            px.buf.clear();
            px.buf.resize(usize::from(w) * usize::from(h), 0);
        }
        let (x0, y0, x1, y1) = if full {
            (0, 0, w, h)
        } else {
            (r.left.min(w), r.top.min(h), r.right.saturating_add(1).min(w), r.bottom.saturating_add(1).min(h))
        };
        let (bpp, stride) = (image.bytes_per_pixel(), image.stride());
        let data = image.data();
        for y in usize::from(y0)..usize::from(y1) {
            let row = y * stride;
            let src = &data[row + usize::from(x0) * bpp..row + usize::from(x1) * bpp];
            let dst = &mut px.buf[y * usize::from(w) + usize::from(x0)..y * usize::from(w) + usize::from(x1)];
            for (d, p) in dst.iter_mut().zip(src.chunks_exact(bpp)) {
                *d = u32::from_be_bytes([0, p[0], p[1], p[2]]);
            }
        }
    }
}

#[derive(Debug)]
pub enum RdpInputEvent {
    Resize {
        width: u16,
        height: u16,
        scale_factor: u32,
        /// Physical display size in millimetres (width, height).
        physical_size: Option<(u32, u32)>,
    },
    FastPath(SmallVec<[FastPathInputEvent; 2]>),
    Close,
    #[cfg(feature = "clipboard")]
    Clipboard(ClipboardMessage),
    SendDvcMessages {
        channel_id: u32,
        messages: Vec<SvcMessage>,
    },
}

// ── RdpClient ─────────────────────────────────────────────────────────────────

/// NexDesk patch: bytes read from / written to the server during the active session, so the
/// viewer can show live throughput.
#[derive(Debug, Default)]
pub struct Traffic {
    pub rx: core::sync::atomic::AtomicU64,
    pub tx: core::sync::atomic::AtomicU64,
}

impl Traffic {
    fn add_rx(&self, n: usize) {
        self.rx.fetch_add(n as u64, core::sync::atomic::Ordering::Relaxed);
    }
    fn add_tx(&self, n: usize) {
        self.tx.fetch_add(n as u64, core::sync::atomic::Ordering::Relaxed);
    }
}

pub struct RdpClient {
    config: Config,
    /// NexDesk patch: live byte counters (see [`Traffic`]).
    traffic: Arc<Traffic>,
    output_event_sender: mpsc::Sender<RdpOutputEvent>,
    input_event_sender: mpsc::UnboundedSender<RdpInputEvent>,
    input_event_receiver: mpsc::UnboundedReceiver<RdpInputEvent>,
    /// NexDesk patch: clipboard backend supplied by the embedding application.
    #[cfg(feature = "clipboard")]
    clipboard_factory: Option<Box<dyn CliprdrBackendFactory + Send>>,
}

impl RdpClient {
    pub fn new(config: Config, output_event_sender: mpsc::Sender<RdpOutputEvent>) -> Self {
        let (input_event_sender, input_event_receiver) = mpsc::unbounded_channel();
        Self {
            config,
            traffic: Arc::new(Traffic::default()),
            output_event_sender,
            input_event_sender,
            input_event_receiver,
            #[cfg(feature = "clipboard")]
            clipboard_factory: None,
        }
    }

    /// NexDesk patch: use this clipboard backend instead of the built-in one
    /// (the stock client only has a real clipboard on Windows; elsewhere it is a no-op stub).
    #[cfg(feature = "clipboard")]
    pub fn set_clipboard_factory(&mut self, factory: Box<dyn CliprdrBackendFactory + Send>) {
        self.clipboard_factory = Some(factory);
    }

    /// Return a clone of the input-event sender for injecting keyboard, mouse, and clipboard
    /// events from the GUI thread.
    pub fn input_sender(&self) -> mpsc::UnboundedSender<RdpInputEvent> {
        self.input_event_sender.clone()
    }

    /// NexDesk patch: shared byte counters of this client's active session.
    pub fn traffic(&self) -> Arc<Traffic> {
        self.traffic.clone()
    }

    pub async fn run(mut self) {
        // ── Clipboard initialisation (compile-time gated) ─────────────────────
        //
        // On Windows the WinClipboard object must outlive the entire connection loop, so we
        // keep it alive via `_win_clipboard`.  On non-Windows a StubClipboard backend is used
        // and its ownership can be released immediately after the factory is extracted.
        #[cfg(all(windows, feature = "clipboard"))]
        #[expect(
            clippy::collection_is_never_read,
            reason = "binding owns the Windows clipboard so it stays alive for the connection's lifetime"
        )]
        let _win_clipboard;

        #[cfg(feature = "clipboard")]
        let cliprdr_factory: Option<Box<dyn CliprdrBackendFactory + Send>>;

        #[cfg(feature = "clipboard")]
        if let Some(custom) = self.clipboard_factory.take() {
            cliprdr_factory = if matches!(self.config.channels.clipboard, ClipboardType::Disable) {
                None
            } else {
                Some(custom)
            };
            #[cfg(windows)]
            {
                _win_clipboard = None;
            }
        } else {
            match self.config.channels.clipboard {
                ClipboardType::Disable => {
                    cliprdr_factory = None;
                    #[cfg(windows)]
                    {
                        _win_clipboard = None;
                    }
                }
                ClipboardType::Stub => {
                    use ironrdp_cliprdr_native::StubClipboard;
                    let stub = StubClipboard::new();
                    cliprdr_factory = Some(stub.backend_factory());
                    #[cfg(windows)]
                    {
                        _win_clipboard = None;
                    }
                }
                ClipboardType::Enable => {
                    #[cfg(windows)]
                    {
                        use crate::clipboard::ClientClipboardMessageProxy;
                        use ironrdp_cliprdr_native::WinClipboard;
                        match WinClipboard::new(ClientClipboardMessageProxy::new(self.input_event_sender.clone())) {
                            Ok(win_cb) => {
                                cliprdr_factory = Some(win_cb.backend_factory());
                                _win_clipboard = Some(win_cb);
                            }
                            Err(e) => {
                                let _ = self
                                    .output_event_sender
                                    .send(RdpOutputEvent::ConnectionFailure(ironrdp_connector::custom_err!(
                                        "Windows clipboard initialization",
                                        e
                                    )))
                                    .await;
                                return;
                            }
                        }
                    }

                    #[cfg(not(windows))]
                    {
                        use ironrdp_cliprdr_native::StubClipboard;
                        let stub = StubClipboard::new();
                        cliprdr_factory = Some(stub.backend_factory());
                    }
                }
            }
        }

        // Resolve the per-connection cliprdr factory reference once.  `Option<&dyn …>` is `Copy`,
        // so it can be threaded into every connect attempt across reconnects.
        #[cfg(feature = "clipboard")]
        let cliprdr_factory: CliprdrFactoryRef<'_> = cliprdr_factory.as_deref();
        #[cfg(not(feature = "clipboard"))]
        let cliprdr_factory: CliprdrFactoryRef<'_> = core::marker::PhantomData;

        // ── Connection + session loop ─────────────────────────────────────────
        loop {
            let (connection_result, framed) = match &self.config.transport {
                Transport::Direct => {
                    match connect_direct(&self.config, &self.input_event_sender, cliprdr_factory, &self.output_event_sender).await {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = self
                                .output_event_sender
                                .send(RdpOutputEvent::ConnectionFailure(e))
                                .await;
                            break;
                        }
                    }
                }

                #[cfg(feature = "gateway")]
                Transport::Gateway(gw) => {
                    match connect_gateway(&self.config, gw, &self.input_event_sender, cliprdr_factory).await {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = self
                                .output_event_sender
                                .send(RdpOutputEvent::ConnectionFailure(e))
                                .await;
                            break;
                        }
                    }
                }

                Transport::RDCleanPath(rdcp) => {
                    match connect_rdcleanpath_transport(&self.config, rdcp, &self.input_event_sender, cliprdr_factory)
                        .await
                    {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = self
                                .output_event_sender
                                .send(RdpOutputEvent::ConnectionFailure(e))
                                .await;
                            break;
                        }
                    }
                }
            };

            match active_session(
                framed,
                connection_result,
                &self.output_event_sender,
                &mut self.input_event_receiver,
                self.config.fake_events_interval,
                &self.traffic,
            )
            .await
            {
                Ok(RdpControlFlow::ReconnectWithNewSize { width, height }) => {
                    self.config.connector.desktop_size.width = width;
                    self.config.connector.desktop_size.height = height;
                }
                Ok(RdpControlFlow::TerminatedGracefully(reason)) => {
                    let _ = self
                        .output_event_sender
                        .send(RdpOutputEvent::Terminated(Ok(reason)))
                        .await;
                    break;
                }
                Err(e) => {
                    let _ = self.output_event_sender.send(RdpOutputEvent::Terminated(Err(e))).await;
                    break;
                }
            }
        }
    }
}

// ── Connector builder ─────────────────────────────────────────────────────────

/// Reference to the cliprdr backend factory threaded into the connect helpers.
///
/// Collapses to a zero-sized placeholder when the `clipboard` feature is disabled, so the
/// connect-helper signatures don't need `#[cfg]` on this parameter.
#[cfg(feature = "clipboard")]
type CliprdrFactoryRef<'a> = Option<&'a (dyn CliprdrBackendFactory + Send)>;
#[cfg(not(feature = "clipboard"))]
type CliprdrFactoryRef<'a> = core::marker::PhantomData<&'a ()>;

/// Build a fully wired [`ironrdp_connector::ClientConnector`] with all feature-gated channels attached.
///
/// This helper is used by all transport paths. The cliprdr backend is (re)built here, per
/// connection, from `cliprdr_factory`.
fn build_connector(
    config: &Config,
    client_addr: SocketAddr,
    input_sender: &mpsc::UnboundedSender<RdpInputEvent>,
    cliprdr_factory: CliprdrFactoryRef<'_>,
) -> ironrdp_connector::ClientConnector {
    // `input_sender` is only consumed by the optional DVC wirings below, and `cliprdr_factory`
    // only by the optional CLIPRDR attachment; discard them explicitly when those are compiled out.
    #[cfg(not(any(feature = "dvc-pipe-proxy", all(windows, feature = "dvc-com-plugin"))))]
    let _ = input_sender;
    #[cfg(not(feature = "clipboard"))]
    let _ = cliprdr_factory;

    // NexDesk patch: the graphics pipeline (MS-RDPEGFX). The session composites what it
    // decodes into the same image as plain bitmap updates, so the rest of the engine and the
    // window stay unchanged. GNOME Remote Desktop requires it; Windows uses it when offered.
    let mut drdynvc = ironrdp_dvc::DrdynvcClient::new()
        .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new())))
        .with_dynamic_channel(EchoClient::new());
    if config.connector.support_dyn_vc_gfx_protocol {
        let decoder = crate::h264::load();
        let handler = GfxHandler {
            h264: decoder.is_some(),
            avc444: config.gfx_avc444,
            stats: std::env::var_os("NEXDESK_PERF").map(|_| GfxStats {
                since: std::time::Instant::now(),
                frames: 0,
                updates: Default::default(),
            }),
        };
        drdynvc = drdynvc.with_dynamic_channel(ironrdp_egfx::client::GraphicsPipelineClient::new(
            Box::new(handler),
            decoder,
        ));
    }

    // Attach DVC pipe proxies.
    #[cfg(feature = "dvc-pipe-proxy")]
    for proxy in &config.dvc_pipe_proxies {
        let channel_name = proxy.channel_name.clone();
        let pipe_name = proxy.pipe_name.clone();
        trace!(%channel_name, %pipe_name, "Creating DVC pipe proxy");
        let sender = input_sender.clone();
        drdynvc = drdynvc.with_dynamic_channel(DvcNamedPipeProxy::new(
            &channel_name,
            &pipe_name,
            move |channel_id, messages| {
                sender
                    .send(RdpInputEvent::SendDvcMessages { channel_id, messages })
                    .map_err(|_| pdu_other_err!("send DVC messages to the event loop"))?;
                Ok(())
            },
        ));
    }

    // Load DVC COM plugins (Windows + dvc-com-plugin feature).
    #[cfg(all(windows, feature = "dvc-com-plugin"))]
    {
        for plugin_path in &config.dvc_plugins {
            info!(dll = %plugin_path.display(), "Loading DVC COM plugin");
            let sender_clone = input_sender.clone();
            match load_dvc_plugin(plugin_path, move || {
                let sender = sender_clone.clone();
                Box::new(move |channel_id, messages| {
                    sender
                        .send(RdpInputEvent::SendDvcMessages { channel_id, messages })
                        .map_err(|_| pdu_other_err!("send COM DVC messages to the event loop"))?;
                    Ok(())
                })
            }) {
                Ok(channels) => {
                    for channel in channels {
                        info!(channel_name = %channel.channel_name(), "Registered COM DVC channel");
                        drdynvc = drdynvc.with_dynamic_channel(channel);
                    }
                }
                Err(e) => {
                    error!(dll = %plugin_path.display(), error = %e, "Failed to load DVC COM plugin");
                }
            }
        }
    }

    // Attach user-defined DVC channels from the extension registry.
    for attach_dvc in &config.extensions.dvc_channels {
        attach_dvc(&mut drdynvc, &config.properties);
    }

    // Clone the connector config so we can apply runtime overrides before handing it to the
    // connector.  We want to set `enable_audio_playback` consistently with `channels.sound`.
    let mut connector_config = config.connector.clone();

    // If sound is disabled at runtime (or the feature is off) ensure the connector doesn't
    // advertise audio support, which would confuse the server.
    #[cfg(not(feature = "sound"))]
    {
        connector_config.enable_audio_playback = false;
    }
    #[cfg(feature = "sound")]
    if !config.channels.sound {
        connector_config.enable_audio_playback = false;
    }

    // NexDesk patch: advertise only codecs this build can decode. ironrdp-pdu's `qoi`/`qoiz`
    // features can be switched on by another crate in the same build (Cargo feature
    // unification) while ironrdp-session here has no decoder for them; a server that picked
    // one would send frames that are dropped ("Unsupported codec ID") and the picture stays black.
    if let Some(bitmap) = connector_config.bitmap.as_mut() {
        use ironrdp_pdu::rdp::capability_sets::CodecProperty;

        bitmap.codecs.0.retain(|codec| {
            matches!(
                codec.property,
                CodecProperty::RemoteFx(_)
                    | CodecProperty::ImageRemoteFx(_)
                    | CodecProperty::NsCodec(_)
                    | CodecProperty::Ignore
                    | CodecProperty::None
            ) || cfg!(all(feature = "qoi", feature = "qoiz"))
        });
    }

    // Honor the runtime QOI/QOIZ codec toggles. Both codecs are compiled in and advertised by
    // default, but can be disabled at runtime; when disabled we drop them from the advertised
    // bitmap codec list so the server won't negotiate them.
    #[cfg(any(feature = "qoi", feature = "qoiz"))]
    if let Some(bitmap) = connector_config.bitmap.as_mut() {
        use ironrdp_pdu::rdp::capability_sets::CodecProperty;

        bitmap.codecs.0.retain(|codec| match codec.property {
            #[cfg(feature = "qoi")]
            CodecProperty::Qoi => config.channels.qoi,
            #[cfg(feature = "qoiz")]
            CodecProperty::QoiZ => config.channels.qoiz,
            _ => true,
        });
    }

    let mut connector =
        ironrdp_connector::ClientConnector::new(connector_config, client_addr).with_static_channel(drdynvc);

    // Attach RDPSND (audio).
    #[cfg(feature = "sound")]
    if config.channels.sound {
        connector = connector.with_static_channel(ironrdp_rdpsnd::client::Rdpsnd::new(Box::new(
            cpal::RdpsndBackend::new(),
        )));
    }

    // Attach RDPDR (device redirection).
    #[cfg(feature = "rdpdr")]
    if config.channels.rdpdr.enabled {
        #[cfg_attr(
            not(feature = "smartcard"),
            expect(
                unused_mut,
                reason = "rdpdr_channel is only reassigned when the smartcard feature is enabled"
            )
        )]
        let mut rdpdr_channel =
            ironrdp_rdpdr::Rdpdr::new(Box::new(ironrdp_rdpdr::NoopRdpdrBackend), "IronRDP".to_owned());
        #[cfg(feature = "smartcard")]
        if config.channels.rdpdr.smartcard {
            rdpdr_channel = rdpdr_channel.with_smartcard(0);
        }
        connector = connector.with_static_channel(rdpdr_channel);
    }

    // Attach CLIPRDR (clipboard redirection). The backend is built fresh per connection.
    #[cfg(feature = "clipboard")]
    if let Some(factory) = cliprdr_factory {
        let backend = factory.build_cliprdr_backend();
        connector.attach_static_channel(ironrdp_cliprdr::Cliprdr::new(backend));
    }

    // Attach user-defined static channels from the extension registry.
    for attach_sc in &config.extensions.static_channels {
        attach_sc(&mut connector, &config.properties);
    }

    connector
}

// ── Transport-specific connect helpers ────────────────────────────────────────

trait AsyncReadWrite: AsyncRead + AsyncWrite {}
impl<T> AsyncReadWrite for T where T: AsyncRead + AsyncWrite {}
type UpgradedFramed = ironrdp_tokio::TokioFramed<Box<dyn AsyncReadWrite + Unpin + Send + Sync>>;

/// NexDesk patch: longest wait for the TCP connection to the RDP server.
const TCP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Direct TCP → TLS connection (no gateway).
async fn connect_direct(
    config: &Config,
    input_sender: &mpsc::UnboundedSender<RdpInputEvent>,
    cliprdr_factory: CliprdrFactoryRef<'_>,
    stages: &mpsc::Sender<RdpOutputEvent>,
) -> ConnectorResult<(ConnectionResult, UpgradedFramed)> {
    // NexDesk patch: an SSH tunnel's local end replaces the address, not the server's name.
    let dest = config
        .connect_via
        .map_or_else(|| config.destination.to_string(), |a| a.to_string());
    let _ = stages.try_send(RdpOutputEvent::Stage(if config.connect_via.is_some() {
        "Reaching the computer through the SSH tunnel"
    } else {
        "Reaching the computer"
    }));
    // NexDesk patch: without a limit, a host that silently drops packets (asleep, wrong IP, firewall)
    // leaves the session on "Connecting..." for the operating system's TCP timeout (minutes).
    let stream = tokio::time::timeout(TCP_CONNECT_TIMEOUT, TcpStream::connect(&dest))
        .await
        .map_err(|_| {
            ironrdp_connector::custom_err!(
                "TCP connect",
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("no answer from {dest} within {} seconds (timed out)", TCP_CONNECT_TIMEOUT.as_secs()),
                )
            )
        })?
        .map_err(|e| ironrdp_connector::custom_err!("TCP connect", e))?;
    let client_addr = stream
        .local_addr()
        .map_err(|e| ironrdp_connector::custom_err!("get socket local address", e))?;
    let framed = ironrdp_tokio::TokioFramed::new(stream);

    let connector = build_connector(config, client_addr, input_sender, cliprdr_factory);

    tls_handshake_and_finalize(framed, connector, config, Some(stages)).await
}

/// RDS gateway TCP → gateway auth → TLS connection.
#[cfg(feature = "gateway")]
async fn connect_gateway(
    config: &Config,
    gw: &crate::config::GatewayConfig,
    input_sender: &mpsc::UnboundedSender<RdpInputEvent>,
    cliprdr_factory: CliprdrFactoryRef<'_>,
) -> ConnectorResult<(ConnectionResult, UpgradedFramed)> {
    use ironrdp_mstsgu::GwConnectTarget;

    // Build the GwConnectTarget.  `server` is the RDP target derived from `config.destination`.
    // TODO: preserve the destination port; ironrdp-mstsgu may currently hard-code 3389.
    let gw_target = GwConnectTarget {
        gw_endpoint: gw.endpoint.clone(),
        gw_user: gw.username.clone(),
        gw_pass: gw.password.clone(),
        server: config.destination.name().to_owned(),
    };

    let (gw_stream, client_addr) = ironrdp_mstsgu::GwClient::connect(&gw_target, &config.connector.client_name)
        .await
        .map_err(|e| ironrdp_connector::custom_err!("GW connect", e))?;

    let framed = ironrdp_tokio::TokioFramed::new(gw_stream);

    let connector = build_connector(config, client_addr, input_sender, cliprdr_factory);

    tls_handshake_and_finalize(framed, connector, config, None).await
}

/// RDCleanPath WebSocket → RDCleanPath handshake connection.
async fn connect_rdcleanpath_transport(
    config: &Config,
    rdcp: &RDCleanPathConfig,
    input_sender: &mpsc::UnboundedSender<RdpInputEvent>,
    cliprdr_factory: CliprdrFactoryRef<'_>,
) -> ConnectorResult<(ConnectionResult, UpgradedFramed)> {
    let hostname = rdcp
        .url
        .host_str()
        .ok_or_else(|| ironrdp_connector::general_err!("host missing from the URL"))?;
    let port = rdcp.url.port_or_known_default().unwrap_or(443);

    let socket = TcpStream::connect((hostname, port))
        .await
        .map_err(|e| ironrdp_connector::custom_err!("TCP connect", e))?;
    socket
        .set_nodelay(true)
        .map_err(|e| ironrdp_connector::custom_err!("set TCP_NODELAY", e))?;
    let client_addr = socket
        .local_addr()
        .map_err(|e| ironrdp_connector::custom_err!("get socket local address", e))?;

    let (ws, _) = tokio_tungstenite::client_async_tls(rdcp.url.as_str(), socket)
        .await
        .map_err(|e| ironrdp_connector::custom_err!("WS connect", e))?;
    let ws = crate::ws::websocket_compat(ws);
    let mut framed = ironrdp_tokio::TokioFramed::new(ws);

    let mut connector = build_connector(config, client_addr, input_sender, cliprdr_factory);

    let destination = config.destination.to_string();
    let (upgraded, server_public_key) =
        rdcleanpath_handshake(&mut framed, &mut connector, destination, rdcp.auth_token.clone(), None).await?;

    let connection_result = ironrdp_tokio::connect_finalize(
        upgraded,
        connector,
        &mut framed,
        &mut ReqwestNetworkClient::new(),
        (&config.destination).into(),
        server_public_key,
        config.kerberos_config.clone(),
    )
    .await?
    .into_connected()?;

    let (ws, leftover_bytes) = framed.into_inner();
    let erased_stream: Box<dyn AsyncReadWrite + Unpin + Send + Sync> = Box::new(ws);
    let upgraded_framed = ironrdp_tokio::TokioFramed::new_with_leftover(erased_stream, leftover_bytes);

    Ok((connection_result, upgraded_framed))
}

// ── Shared TLS handshake ──────────────────────────────────────────────────────

async fn tls_handshake_and_finalize<S>(
    mut framed: ironrdp_tokio::TokioFramed<S>,
    mut connector: ironrdp_connector::ClientConnector,
    config: &Config,
    stages: Option<&mpsc::Sender<RdpOutputEvent>>,
) -> ConnectorResult<(ConnectionResult, UpgradedFramed)>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Sync + 'static,
{
    // NexDesk patch: every step has a time limit and a name, so a silent server shows
    // "timed out while <step>" instead of waiting forever.
    let stage = |name: &'static str| {
        info!(stage = name, "RDP connect");
        if let Some(s) = stages {
            let _ = s.try_send(RdpOutputEvent::Stage(name));
        }
    };
    let timed_out = |what: &str, secs: u64| {
        ironrdp_connector::custom_err!(
            "connect",
            std::io::Error::new(std::io::ErrorKind::TimedOut, format!("timed out after {secs} s while {what}"))
        )
    };
    stage("Negotiating with the computer");
    let should_upgrade = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await
    .map_err(|_| timed_out("negotiating the connection (the computer accepted the TCP connection but did not answer)", 20))??;

    stage("Securing the connection (TLS)");

    let (initial_stream, leftover_bytes) = framed.into_inner();

    let tls_fut = async {
        match &config.tls_verifier {
            Some(verifier) => {
                ironrdp_tls::upgrade_with_verifier(initial_stream, config.destination.name(), verifier.clone()).await
            }
            None => ironrdp_tls::upgrade(initial_stream, config.destination.name()).await,
        }
    };
    // The certificate prompt can wait for the user, so this step gets a long limit.
    let (tls_stream, tls_cert) = tokio::time::timeout(std::time::Duration::from_secs(180), tls_fut)
        .await
        .map_err(|_| timed_out("setting up the secure connection or waiting for the certificate answer", 180))?
        .map_err(|e| ironrdp_connector::custom_err!("TLS upgrade", e))?;

    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    if let Some(s) = stages {
        let _ = s.try_send(RdpOutputEvent::Security {
            nla: connector.should_perform_credssp(),
        });
    }

    let erased_stream: Box<dyn AsyncReadWrite + Unpin + Send + Sync> = Box::new(tls_stream);
    let mut upgraded_framed = ironrdp_tokio::TokioFramed::new_with_leftover(erased_stream, leftover_bytes);

    let server_public_key = ironrdp_tls::extract_tls_server_public_key(&tls_cert)
        .ok_or_else(|| ironrdp_connector::general_err!("unable to extract tls server public key"))?
        .to_owned();

    stage("Signing in");
    let connection_result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut upgraded_framed,
            &mut ReqwestNetworkClient::new(),
            (&config.destination).into(),
            server_public_key,
            config.kerberos_config.clone(),
        ),
    )
    .await
    .map_err(|_| timed_out("signing in (the computer stopped answering during login)", 60))??
    // a load-balanced farm may redirect to another server; NexDesk does not follow that yet
    .into_connected()?;
    stage("Waiting for the first picture");

    Ok((connection_result, upgraded_framed))
}

// ── RDCleanPath handshake ─────────────────────────────────────────────────────

async fn rdcleanpath_handshake<S>(
    framed: &mut ironrdp_tokio::Framed<S>,
    connector: &mut ironrdp_connector::ClientConnector,
    destination: String,
    proxy_auth_token: String,
    pcb: Option<String>,
) -> ConnectorResult<(ironrdp_tokio::Upgraded, Vec<u8>)>
where
    S: ironrdp_tokio::FramedRead + FramedWrite,
{
    use ironrdp_connector::Sequence as _;
    use x509_cert::der::Decode as _;

    #[derive(Clone, Copy, Debug)]
    struct RDCleanPathHint;
    const RDCLEANPATH_HINT: RDCleanPathHint = RDCleanPathHint;

    impl ironrdp_pdu::PduHint for RDCleanPathHint {
        fn find_size(&self, bytes: &[u8]) -> ironrdp_core::DecodeResult<Option<(bool, usize)>> {
            match ironrdp_rdcleanpath::RDCleanPathPdu::detect(bytes) {
                ironrdp_rdcleanpath::DetectionResult::Detected { total_length, .. } => Ok(Some((true, total_length))),
                ironrdp_rdcleanpath::DetectionResult::NotEnoughBytes => Ok(None),
                ironrdp_rdcleanpath::DetectionResult::Failed => {
                    Err(ironrdp_core::other_err!("RDCleanPathHint", "detection failed"))
                }
            }
        }
    }

    let mut buf = WriteBuf::new();
    info!("Begin RDCleanPath connection procedure");

    // Send X224 + RDCleanPath request.
    {
        let ironrdp_connector::ClientConnectorState::ConnectionInitiationSendRequest = connector.state else {
            return Err(ironrdp_connector::general_err!(
                "invalid connector state (send request)"
            ));
        };
        debug_assert!(connector.next_pdu_hint().is_none());
        let written = connector.step_no_input(&mut buf)?;
        let x224_pdu_len = written.size().expect("written size");
        debug_assert_eq!(x224_pdu_len, buf.filled_len());
        let x224_pdu = buf.filled().to_vec();

        let rdcleanpath_req =
            ironrdp_rdcleanpath::RDCleanPathPdu::new_request(x224_pdu, destination, proxy_auth_token, pcb)
                .map_err(|e| ironrdp_connector::custom_err!("new RDCleanPath request", e))?;
        debug!(message = ?rdcleanpath_req, "Send RDCleanPath request");
        let rdcleanpath_req = rdcleanpath_req
            .to_der()
            .map_err(|e| ironrdp_connector::custom_err!("RDCleanPath request encode", e))?;
        framed
            .write_all(&rdcleanpath_req)
            .await
            .map_err(|e| ironrdp_connector::custom_err!("couldn't write RDCleanPath request", e))?;
    }

    // Read RDCleanPath response.
    {
        let rdcleanpath_res = framed
            .read_by_hint(&RDCLEANPATH_HINT)
            .await
            .map_err(|e| ironrdp_connector::custom_err!("read RDCleanPath response", e))?;
        let rdcleanpath_res = ironrdp_rdcleanpath::RDCleanPathPdu::from_der(&rdcleanpath_res)
            .map_err(|e| ironrdp_connector::custom_err!("RDCleanPath response decode", e))?;
        debug!(message = ?rdcleanpath_res, "Received RDCleanPath PDU");

        let (x224_connection_response, server_cert_chain) = match rdcleanpath_res
            .into_enum()
            .map_err(|e| ironrdp_connector::custom_err!("invalid RDCleanPath PDU", e))?
        {
            ironrdp_rdcleanpath::RDCleanPath::Request { .. } => {
                return Err(ironrdp_connector::general_err!(
                    "received unexpected RDCleanPath type (request)"
                ));
            }
            ironrdp_rdcleanpath::RDCleanPath::Response {
                x224_connection_response,
                server_cert_chain,
                server_addr: _,
            } => (x224_connection_response, server_cert_chain),
            ironrdp_rdcleanpath::RDCleanPath::GeneralErr(error) => {
                return Err(ironrdp_connector::custom_err!("received RDCleanPath error", error));
            }
            ironrdp_rdcleanpath::RDCleanPath::NegotiationErr {
                x224_connection_response,
            } => {
                if let Ok(x224_confirm) = ironrdp_core::decode::<
                    ironrdp_pdu::x224::X224<ironrdp_pdu::nego::ConnectionConfirm>,
                >(&x224_connection_response)
                {
                    if let ironrdp_pdu::nego::ConnectionConfirm::Failure { code } = x224_confirm.0 {
                        let negotiation_failure = ironrdp_connector::NegotiationFailure::from(code);
                        return Err(ironrdp_connector::ConnectorError::new(
                            "RDP negotiation failed",
                            ironrdp_connector::ConnectorErrorKind::Negotiation(negotiation_failure),
                        ));
                    }
                }
                return Err(ironrdp_connector::general_err!(
                    "received RDCleanPath negotiation error"
                ));
            }
        };

        let ironrdp_connector::ClientConnectorState::ConnectionInitiationWaitConfirm { .. } = connector.state else {
            return Err(ironrdp_connector::general_err!(
                "invalid connector state (wait confirm)"
            ));
        };
        debug_assert!(connector.next_pdu_hint().is_some());

        buf.clear();
        let written = connector.step(x224_connection_response.as_bytes(), None, &mut buf)?;
        debug_assert!(written.is_nothing());

        let server_cert = server_cert_chain
            .into_iter()
            .next()
            .ok_or_else(|| ironrdp_connector::general_err!("server cert chain missing from rdcleanpath response"))?;

        let cert = x509_cert::Certificate::from_der(server_cert.as_bytes())
            .map_err(|e| ironrdp_connector::custom_err!("server cert decode", e))?;

        let server_public_key = cert
            .tbs_certificate()
            .subject_public_key_info()
            .subject_public_key
            .as_bytes()
            .ok_or_else(|| ironrdp_connector::general_err!("subject public key BIT STRING is not aligned"))?
            .to_owned();

        let should_upgrade = ironrdp_tokio::skip_connect_begin(connector);
        let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, connector);

        Ok((upgraded, server_public_key))
    }
}

// ── Active session ────────────────────────────────────────────────────────────

enum RdpControlFlow {
    ReconnectWithNewSize { width: u16, height: u16 },
    TerminatedGracefully(GracefulDisconnectReason),
}

async fn active_session(
    framed: UpgradedFramed,
    connection_result: ConnectionResult,
    output_event_sender: &mpsc::Sender<RdpOutputEvent>,
    input_event_receiver: &mut mpsc::UnboundedReceiver<RdpInputEvent>,
    fake_events_interval: Option<Duration>,
    traffic: &Traffic,
) -> SessionResult<RdpControlFlow> {
    let (mut reader, mut writer) = split_tokio_framed(framed);
    let desktop_size = connection_result.desktop_size;
    let mut image = DecodedImage::new(PixelFormat::RgbA32, desktop_size.width, desktop_size.height);
    let shared = Arc::new(SharedFrame::default());
    let mut engine_perf = EnginePerf::from_env();

    // We retain the factory to drive the Deactivation-Reactivation Sequence locally.
    let activation_factory = connection_result.activation_factory;

    let mut active_stage = ActiveStageBuilder {
        static_channels: connection_result.static_channels,
        user_channel_id: connection_result.user_channel_id,
        io_channel_id: connection_result.io_channel_id,
        message_channel_id: connection_result.message_channel_id,
        share_id: connection_result.share_id,
        compression_type: connection_result.compression_type,
        enable_server_pointer: connection_result.enable_server_pointer,
        pointer_software_rendering: connection_result.pointer_software_rendering,
    }
    .build();

    // Timer interval for driving clipboard lock timeouts.
    let mut cleanup_interval = tokio::time::interval(Duration::from_secs(5));

    // Anti-idle: track the time of the last real input and the last known mouse position so we can
    // synthesize a no-op mouse move when the session has been idle for too long. Default to the
    // middle of the screen so a synthetic move before any real input doesn't snap the pointer to a
    // corner.
    let mut last_input = tokio::time::Instant::now();
    let mut last_mouse_pos = (desktop_size.width / 2, desktop_size.height / 2);
    let mut fake_events_interval =
        fake_events_interval.map(|interval| tokio::time::interval(core::cmp::max(interval, Duration::from_secs(1))));

    let disconnect_reason = 'outer: loop {
        let outputs = tokio::select! {
            frame = reader.read_pdu() => {
                let (action, payload) = frame.map_err(|e| ironrdp_session::custom_err!("read frame", e))?;
                traffic.add_rx(payload.len());
                trace!(?action, frame_length = payload.len(), "Frame received");
                let started = std::time::Instant::now();
                let out = active_stage.process(&mut image, action, &payload, reader.last_read_at())?;
                engine_perf.add(started.elapsed(), payload.len());
                out
            }
            input_event = input_event_receiver.recv() => {
                let input_event = input_event.ok_or_else(|| ironrdp_session::general_err!("GUI is stopped"))?;

                last_input = tokio::time::Instant::now();
                if matches!(input_event, RdpInputEvent::FastPath(_)) {
                    engine_perf.input_sent();
                }

                match input_event {
                    RdpInputEvent::Resize { width, height, scale_factor, physical_size } => {
                        trace!(width, height, "Resize event");
                        let width = u32::from(width);
                        let height = u32::from(height);
                        // TODO: Make adjust_display_size take and return width and height as u16.
                        // From the function's doc comment, the width and height values must be less than or equal to 8192 pixels.
                        // Therefore, we can remove unnecessary casts from u16 to u32 and back.
                        let (width, height) = MonitorLayoutEntry::adjust_display_size(width, height);
                        debug!(width, height, "Adjusted display size");
                        if let Some(response_frame) = active_stage.encode_resize(width, height, Some(scale_factor), physical_size) {
                            vec![ActiveStageOutput::ResponseFrame(response_frame?)]
                        } else {
                            // TODO(#271): use the "auto-reconnect cookie": https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/15b0d1c9-2891-4adb-a45e-deb4aeeeab7c
                            debug!("Reconnecting with new size");
                            let width = u16::try_from(width).expect("always in the range");
                            let height = u16::try_from(height).expect("always in the range");
                            return Ok(RdpControlFlow::ReconnectWithNewSize { width, height })
                        }
                    }
                    RdpInputEvent::FastPath(events) => {
                        trace!(?events);
                        for event in &events {
                            if let FastPathInputEvent::MouseEvent(mouse) = event {
                                last_mouse_pos = (mouse.x_position, mouse.y_position);
                            }
                        }
                        active_stage.process_fastpath_input(&mut image, &events)?
                    }
                    RdpInputEvent::Close => {
                        active_stage.graceful_shutdown()?
                    }
                    #[cfg(feature = "clipboard")]
                    RdpInputEvent::Clipboard(event) => {
                        if let Some(cliprdr_client) = active_stage.get_svc_processor_mut::<ironrdp_cliprdr::CliprdrClient>() {
                            if let Some(svc_messages) = match event {
                                ClipboardMessage::SendInitiateCopy(formats) => {
                                    Some(cliprdr_client.initiate_copy(&formats)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::SendInitiateFileCopy(files) => {
                                    Some(cliprdr_client.initiate_file_copy(files)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::SendFormatData(response) => {
                                    Some(cliprdr_client.submit_format_data(response)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::SendInitiatePaste(format) => {
                                    Some(cliprdr_client.initiate_paste(format)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::SendFileContentsRequest(request) => {
                                    Some(cliprdr_client.request_file_contents(request)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::SendFileContentsResponse(response) => {
                                    Some(cliprdr_client.submit_file_contents(response)
                                        .map_err(|e| ironrdp_session::custom_err!("CLIPRDR", e))?)
                                }
                                ClipboardMessage::Error(e) => {
                                    error!("Clipboard backend error: {}", e);
                                    None
                                }
                            } {
                                let frame = active_stage.process_svc_processor_messages(svc_messages)?;
                                vec![ActiveStageOutput::ResponseFrame(frame)]
                            } else {
                                Vec::new()
                            }
                        } else {
                            warn!("Clipboard event received, but Cliprdr is not available");
                            Vec::new()
                        }
                    }
                    RdpInputEvent::SendDvcMessages { channel_id, messages } => {
                        trace!(channel_id, ?messages, "Send DVC messages");
                        let frame = active_stage.encode_dvc_messages(messages)?;
                        vec![ActiveStageOutput::ResponseFrame(frame)]
                    }
                }
            }
            _ = cleanup_interval.tick() => {
                // Drive clipboard lock timeout cleanup.
                #[cfg(feature = "clipboard")]
                if let Some(cliprdr_client) = active_stage.get_svc_processor_mut::<ironrdp_cliprdr::CliprdrClient>() {
                    match cliprdr_client.drive_timeouts() {
                        Ok(svc_messages) => {
                            let frame = active_stage.process_svc_processor_messages(svc_messages)?;
                            if !frame.is_empty() {
                                vec![ActiveStageOutput::ResponseFrame(frame)]
                            } else {
                                Vec::new()
                            }
                        }
                        Err(e) => {
                            warn!(error = %e, "Clipboard timeout cleanup failed");
                            Vec::new()
                        }
                    }
                } else {
                    Vec::new()
                }
                #[cfg(not(feature = "clipboard"))]
                Vec::new()
            }
            _ = async { match fake_events_interval.as_mut() {
                Some(interval) => interval.tick().await,
                None => core::future::pending().await,
            }} => {
                // Anti-idle: synthesize a no-op mouse move if the session has been idle for at least
                // the configured interval, keeping the connection alive without user interaction.
                if last_input.elapsed() >= fake_events_interval.as_ref().map_or(Duration::MAX, |i| i.period()) {
                    last_input = tokio::time::Instant::now();
                    let mut events = SmallVec::<[FastPathInputEvent; 2]>::new();
                    events.push(FastPathInputEvent::MouseEvent(MousePdu {
                        flags: PointerFlags::MOVE,
                        number_of_wheel_rotation_units: 0,
                        x_position: last_mouse_pos.0,
                        y_position: last_mouse_pos.1,
                    }));
                    active_stage.process_fastpath_input(&mut image, &events)?
                } else {
                    Vec::new()
                }
            }
        };

        for out in outputs {
            match out {
                ActiveStageOutput::ResponseFrame(frame) => {
                    traffic.add_tx(frame.len());
                    writer
                        .write_all(&frame)
                        .await
                        .map_err(|e| ironrdp_session::custom_err!("write response", e))?
                }
                ActiveStageOutput::GraphicsUpdate(region) => {
                    engine_perf.picture_arrived();
                    // NexDesk patch: update the shared picture in place and announce it only
                    // when the window has taken the previous announcement.
                    if image.width() == 0 || image.height() == 0 {
                        continue;
                    }
                    shared.update(&image, &region);
                    if !shared.pending.swap(true, core::sync::atomic::Ordering::AcqRel) {
                        output_event_sender
                            .send(RdpOutputEvent::Frame(Arc::clone(&shared)))
                            .await
                            .map_err(|e| ironrdp_session::custom_err!("output_event_sender", e))?;
                    }
                }
                ActiveStageOutput::PointerDefault => {
                    output_event_sender
                        .send(RdpOutputEvent::PointerDefault)
                        .await
                        .map_err(|e| ironrdp_session::custom_err!("output_event_sender", e))?;
                }
                ActiveStageOutput::PointerHidden => {
                    output_event_sender
                        .send(RdpOutputEvent::PointerHidden)
                        .await
                        .map_err(|e| ironrdp_session::custom_err!("output_event_sender", e))?;
                }
                ActiveStageOutput::PointerPosition { x, y } => {
                    output_event_sender
                        .send(RdpOutputEvent::PointerPosition { x, y })
                        .await
                        .map_err(|e| ironrdp_session::custom_err!("output_event_sender", e))?;
                }
                ActiveStageOutput::PointerBitmap(pointer) => {
                    output_event_sender
                        .send(RdpOutputEvent::PointerBitmap(pointer))
                        .await
                        .map_err(|e| ironrdp_session::custom_err!("output_event_sender", e))?;
                }
                ActiveStageOutput::DeactivateAll => {
                    // Deactivation-Reactivation Sequence:
                    // https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/dfc234ce-481a-4674-9a5d-2a7bafb14432
                    debug!("Executing Deactivation-Reactivation Sequence");
                    let mut connection_activation = activation_factory.create();
                    let mut buf = WriteBuf::new();
                    'activation_seq: loop {
                        let written = single_sequence_step_read(&mut reader, &mut connection_activation, &mut buf)
                            .await
                            .map_err(|e| {
                                ironrdp_session::custom_err!("read deactivation-reactivation sequence step", e)
                            })?;
                        if written.size().is_some() {
                            writer.write_all(buf.filled()).await.map_err(|e| {
                                ironrdp_session::custom_err!("write deactivation-reactivation sequence step", e)
                            })?;
                        }
                        if let ConnectionActivationState::Finalized {
                            desktop_size,
                            share_id,
                            enable_server_pointer,
                            pointer_software_rendering,
                            static_channel_chunk_size,
                            window_support_level,
                            ..
                        } = connection_activation.connection_activation_state()
                        {
                            debug!(?desktop_size, "Deactivation-Reactivation Sequence completed");
                            image = DecodedImage::new(PixelFormat::RgbA32, desktop_size.width, desktop_size.height);
                            active_stage.set_fastpath_processor(
                                fast_path::ProcessorBuilder {
                                    io_channel_id: connection_activation.io_channel_id(),
                                    user_channel_id: connection_activation.user_channel_id(),
                                    share_id,
                                    enable_server_pointer,
                                    pointer_software_rendering,
                                }
                                .build(),
                            );
                            active_stage.set_share_id(share_id);
                            active_stage.set_enable_server_pointer(enable_server_pointer);
                            if !active_stage.set_static_channel_chunk_size(static_channel_chunk_size) {
                                return Err(ironrdp_session::general_err!("invalid static channel chunk size"));
                            }
                            active_stage.set_window_support_level(window_support_level);
                            break 'activation_seq;
                        }
                    }
                }
                ActiveStageOutput::MultitransportRequest(pdu) => {
                    debug!(
                        request_id = pdu.request_id,
                        requested_protocol = ?pdu.requested_protocol,
                        "Multitransport request received (UDP transport not implemented)"
                    );
                }
                ActiveStageOutput::AutoDetect(request) => {
                    debug!(?request, "Auto-detect");
                }
                ActiveStageOutput::Terminate(reason) => break 'outer reason,
                // NexDesk port: RemoteApp windows, monitor layouts, saved logon info and other
                // outputs of newer IronRDP that a full-desktop viewer does not use
                other => trace!(?other, "Unused session output"),
            }
        }
    };

    Ok(RdpControlFlow::TerminatedGracefully(disconnect_reason))
}

/// NexDesk patch: graphics pipeline capabilities (see `capabilities`).
struct GfxHandler {
    /// A Cisco OpenH264 decoder was loaded (see `h264.rs`).
    h264: bool,
    /// H.264 4:4:4 allowed; otherwise AVC420 only (`Config::set_gfx_avc444`).
    avc444: bool,
    /// `NEXDESK_PERF=1`: frames and codecs received, reported every 2 s.
    stats: Option<GfxStats>,
}

/// What the graphics pipeline delivered since the last report.
struct GfxStats {
    since: std::time::Instant,
    frames: u32,
    updates: std::collections::BTreeMap<String, u32>,
}

impl GfxStats {
    fn count(&mut self, codec: String) {
        *self.updates.entry(codec).or_default() += 1;
    }

    fn frame(&mut self) {
        self.frames += 1;
        let wall = self.since.elapsed();
        if wall >= Duration::from_secs(2) {
            let codecs: Vec<String> = self.updates.iter().map(|(c, n)| format!("{c} {n}")).collect();
            info!(
                "perf graphics: {:.1} frames/s, updates: {}",
                f64::from(self.frames) / wall.as_secs_f64(),
                if codecs.is_empty() { "none".into() } else { codecs.join(", ") }
            );
            self.since = std::time::Instant::now();
            self.frames = 0;
            self.updates.clear();
        }
    }
}

impl ironrdp_egfx::client::GraphicsPipelineHandler for GfxHandler {
    fn on_bitmap_updated(&mut self, update: &ironrdp_egfx::client::BitmapUpdate) {
        if let Some(s) = &mut self.stats {
            s.count(format!("{:?}", update.codec_id));
        }
    }

    fn on_wire_to_surface2(&mut self, _pdu: &ironrdp_egfx::pdu::WireToSurface2Pdu) {
        if let Some(s) = &mut self.stats {
            s.count("Progressive".into());
        }
    }

    fn on_frame_complete(&mut self, _frame_id: u32) {
        if let Some(s) = &mut self.stats {
            s.frame();
        }
    }

    /// With H.264: every version with AVC (the client itself drops the AVC444 sets when the
    /// decoder cannot return YUV planes). Without it: the modern versions with AVC switched
    /// off. The stock list implies AVC in every 10.x set; without a decoder those are all
    /// filtered out and only 8.0 is left, so servers fell back to their oldest codecs.
    fn capabilities(&self) -> Vec<ironrdp_egfx::pdu::CapabilitySet> {
        use ironrdp_egfx::pdu::{
            CapabilitiesV103Flags, CapabilitiesV104Flags, CapabilitiesV107Flags, CapabilitiesV10Flags,
            CapabilitiesV81Flags, CapabilitiesV8Flags, CapabilitySet,
        };
        // AVC420 only: version 8.1 is the newest that offers AVC420 without AVC444 (every 10.x
        // set either allows both or neither), and the server picks the newest it is offered.
        if self.h264 && !self.avc444 {
            return vec![
                CapabilitySet::V8_1 {
                    flags: CapabilitiesV81Flags::SMALL_CACHE | CapabilitiesV81Flags::AVC420_ENABLED,
                },
                CapabilitySet::V8 {
                    flags: CapabilitiesV8Flags::SMALL_CACHE,
                },
            ];
        }
        let on = self.h264;
        let v107 = if on { CapabilitiesV107Flags::empty() } else { CapabilitiesV107Flags::AVC_DISABLED };
        let v104 = if on { CapabilitiesV104Flags::empty() } else { CapabilitiesV104Flags::AVC_DISABLED };
        let v103 = if on { CapabilitiesV103Flags::empty() } else { CapabilitiesV103Flags::AVC_DISABLED };
        let v10 = if on { CapabilitiesV10Flags::empty() } else { CapabilitiesV10Flags::AVC_DISABLED };
        let v81 = if on { CapabilitiesV81Flags::AVC420_ENABLED } else { CapabilitiesV81Flags::empty() };
        vec![
            CapabilitySet::V10_7 {
                flags: CapabilitiesV107Flags::SMALL_CACHE | v107,
            },
            CapabilitySet::V10_6 {
                flags: CapabilitiesV104Flags::SMALL_CACHE | v104,
            },
            CapabilitySet::V10_5 {
                flags: CapabilitiesV104Flags::SMALL_CACHE | v104,
            },
            CapabilitySet::V10_4 {
                flags: CapabilitiesV104Flags::SMALL_CACHE | v104,
            },
            CapabilitySet::V10_3 { flags: v103 },
            CapabilitySet::V10_2 {
                flags: CapabilitiesV10Flags::SMALL_CACHE | v10,
            },
            CapabilitySet::V10 {
                flags: CapabilitiesV10Flags::SMALL_CACHE | v10,
            },
            CapabilitySet::V8_1 {
                flags: CapabilitiesV81Flags::SMALL_CACHE | v81,
            },
            CapabilitySet::V8 {
                flags: CapabilitiesV8Flags::SMALL_CACHE,
            },
        ]
    }
}

#[cfg(test)]
mod gfx_caps_tests {
    /// "Smooth motion" with H.264: only 8.1 with AVC420 (and 8.0), so the server cannot pick
    /// AVC444.
    #[test]
    fn avc420_only_offers_version_8_1() {
        use ironrdp_egfx::client::GraphicsPipelineHandler as _;
        use ironrdp_egfx::pdu::{CapabilitiesV81Flags, CapabilitySet};
        let caps = super::GfxHandler {
            h264: true,
            avc444: false,
            stats: None,
        }
        .capabilities();
        assert_eq!(caps.len(), 2);
        assert!(matches!(
            caps[0],
            CapabilitySet::V8_1 { flags } if flags.contains(CapabilitiesV81Flags::AVC420_ENABLED)
        ));
        assert!(matches!(caps[1], CapabilitySet::V8 { .. }));
    }

    use ironrdp_dvc::DvcProcessor as _;
    use ironrdp_egfx::client::GraphicsPipelineClient;
    use ironrdp_egfx::pdu::GfxPdu;

    /// Without an H.264 decoder every set that implies AVC is dropped before it is sent; all
    /// the sets NexDesk offers must reach the server, or it only sees the oldest one (8.0).
    #[test]
    fn every_offered_set_is_advertised_without_h264() {
        let mut gfx = GraphicsPipelineClient::new(
            Box::new(super::GfxHandler {
                h264: false,
                avc444: true,
                stats: None,
            }),
            None,
        );
        let messages = gfx.start(1).expect("start");
        assert_eq!(messages.len(), 1);
        let mut buf = vec![0u8; ironrdp_core::Encode::size(&*messages[0])];
        ironrdp_core::Encode::encode(&*messages[0], &mut ironrdp_core::WriteCursor::new(&mut buf))
            .expect("encode");
        match ironrdp_core::decode::<GfxPdu>(&buf).expect("decode") {
            GfxPdu::CapabilitiesAdvertise(pdu) => assert_eq!(pdu.0.len(), 9, "all sets advertised"),
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// NexDesk patch: `NEXDESK_PERF=1` prints, every 2 s, how busy the engine was decoding what the
/// server sent. Near 100 % the engine cannot keep up: data queues in the connection and the
/// picture falls behind.
struct EnginePerf {
    on: bool,
    /// The first keyboard/mouse input sent since the last picture update arrived.
    waiting_since: Option<std::time::Instant>,
    /// Input-to-picture times (ms) measured since the last report.
    lags: Vec<u32>,
    busy: Duration,
    slowest: Duration,
    pdus: u32,
    bytes: usize,
    since: std::time::Instant,
}

impl EnginePerf {
    fn from_env() -> Self {
        Self {
            on: std::env::var_os("NEXDESK_PERF").is_some(),
            waiting_since: None,
            lags: Vec::new(),
            busy: Duration::ZERO,
            slowest: Duration::ZERO,
            pdus: 0,
            bytes: 0,
            since: std::time::Instant::now(),
        }
    }

    /// Keyboard or mouse input went to the server.
    fn input_sent(&mut self) {
        if self.on && self.waiting_since.is_none() {
            self.waiting_since = Some(std::time::Instant::now());
        }
    }

    /// A picture update arrived: how long after the input it followed? (The first update after
    /// an input, so typing in an editor measures the round trip you feel; moving the pointer
    /// over a still screen may only change the cursor and pairs with a later update.)
    fn picture_arrived(&mut self) {
        if let Some(t) = self.waiting_since.take() {
            self.lags.push(u32::try_from(t.elapsed().as_millis()).unwrap_or(u32::MAX));
        }
    }

    fn add(&mut self, took: Duration, bytes: usize) {
        if !self.on {
            return;
        }
        self.busy += took;
        self.slowest = self.slowest.max(took);
        self.pdus += 1;
        self.bytes += bytes;
        let wall = self.since.elapsed();
        if wall >= Duration::from_secs(2) {
            info!(
                "perf engine: busy {:.0}% of {:.1} s, {} messages, {:.0} KB/s in, slowest {:.1} ms",
                self.busy.as_secs_f64() / wall.as_secs_f64() * 100.0,
                wall.as_secs_f64(),
                self.pdus,
                self.bytes as f64 / 1024.0 / wall.as_secs_f64(),
                self.slowest.as_secs_f64() * 1000.0
            );
            if !self.lags.is_empty() {
                let mut l = core::mem::take(&mut self.lags);
                l.sort_unstable();
                info!(
                    "perf input->picture: {} samples, fastest {} ms, median {} ms, slowest {} ms",
                    l.len(),
                    l[0],
                    l[l.len() / 2],
                    l[l.len() - 1]
                );
            }
            let waiting = self.waiting_since;
            *self = Self::from_env();
            self.waiting_since = waiting;
        }
    }
}

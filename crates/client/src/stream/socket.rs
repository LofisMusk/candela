//! Opening the WebSocket.

use std::sync::Arc;

use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
};

use crate::{Error, Result, ServerUrl};

pub(super) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// TLS settings of the socket. The crypto provider is named here: left to
/// rustls, it panics in apps whose other dependencies bring a second one. As in
/// `reqwest`: the app's own choice, else ring.
pub(super) fn tls() -> Result<Arc<ClientConfig>> {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // Deprecated for lack of post-quantum key exchange. The alternative needs a C
    // toolchain for every platform, and the whole workspace is on ring.
    #[allow(deprecated)]
    let provider = CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider()));
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| Error::invalid(format!("Cannot set up TLS: {err}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

pub(super) async fn connect(server: &ServerUrl, tls: Arc<ClientConfig>) -> Result<Socket> {
    // Small messages, sent at once: no Nagle.
    let (socket, _) = connect_async_tls_with_config(
        server.websocket()?,
        None,
        true,
        Some(Connector::Rustls(tls)),
    )
    .await
    .map_err(Error::network)?;
    Ok(socket)
}

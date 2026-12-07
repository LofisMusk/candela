//! WebSocket helpers shared by the adapters.

use futures_util::{Stream, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::Result;

pub(crate) type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Opens a WebSocket connection.
pub(crate) async fn connect(url: &str) -> Result<Ws> {
    let (ws, _resp) = tokio_tungstenite::connect_async(url).await?;
    Ok(ws)
}

/// Turns a socket into a stream of text payloads. Ping/pong is handled by
/// tungstenite; the stream ends when the server closes the connection.
pub(crate) fn texts(ws: Ws) -> impl Stream<Item = Result<String>> + Send + 'static {
    ws.take_while(|m| futures_util::future::ready(!matches!(m, Ok(Message::Close(_)))))
        .filter_map(|m| {
            futures_util::future::ready(match m {
                Ok(Message::Text(t)) => Some(Ok(t.as_str().to_owned())),
                Ok(Message::Binary(b)) => String::from_utf8(b.to_vec()).ok().map(Ok),
                Ok(_) => None,
                Err(e) => Some(Err(e.into())),
            })
        })
}

/// Current wall-clock time in UTC ms (for providers that omit timestamps).
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

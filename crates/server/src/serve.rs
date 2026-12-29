//! The HTTP server loop (#346): `axum::serve` with a header read timeout,
//! which `axum::serve` does not expose. A client that opens a connection
//! and sends its headers slowly, or never finishes them, is cut off after
//! [`HEADER_READ_TIMEOUT`] instead of holding the connection open. The first
//! request has its limit here, from the moment the client connects; hyper's
//! timer has the later ones.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tower::ServiceExt;

/// How long a client has to send a request's headers; for the first one,
/// from the moment it connects. Fixed (D-014).
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// How long open connections get to finish once shutdown starts.
const DRAIN: Duration = Duration::from_secs(30);

/// Serve `app` on `listener` until `shutdown` resolves, then let open
/// connections finish (at most [`DRAIN`]). Handlers can read the client
/// address with `ConnectInfo<SocketAddr>`, as with
/// `into_make_service_with_connect_info`.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);
    let graceful = GracefulShutdown::new();
    tokio::pin!(shutdown);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(a) => a,
                Err(err) => {
                    // Out of file descriptors and the like: wait, then go on.
                    tracing::warn!(%err, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let app = app.clone();
        let asked = Arc::new(AtomicBool::new(false));
        let first = asked.clone();
        let svc = tower::service_fn(move |mut req: hyper::Request<Incoming>| {
            first.store(true, Ordering::Relaxed);
            req.extensions_mut().insert(ConnectInfo::<SocketAddr>(peer));
            app.clone().oneshot(req)
        });
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(svc))
            .into_owned();
        let conn = graceful.watch(conn);
        tokio::spawn(async move {
            tokio::pin!(conn);
            // The limit is on the first request, never on its answer.
            let early = tokio::time::timeout(HEADER_READ_TIMEOUT, conn.as_mut()).await;
            if early.is_err() && asked.load(Ordering::Relaxed) {
                let _ = conn.await;
            }
        });
    }
    drop(listener);
    if tokio::time::timeout(DRAIN, graceful.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("connections still open after the drain time; closing them");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::time::Instant;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    /// An empty HTTP/2 SETTINGS frame, after the preface.
    const HTTP2: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
    /// `GET /` for the host `x`, as the HEADERS frame of the stream 1.
    const HTTP2_GET: &[u8] = b"\0\0\x06\x01\x05\0\0\0\x01\x82\x84\x86\x41\x01x";

    /// Send `bytes`, then nothing: how long the server keeps the connection.
    async fn kept(addr: SocketAddr, bytes: &[u8]) -> Duration {
        let mut c = TcpStream::connect(addr).await.unwrap();
        let since = Instant::now();
        c.write_all(bytes).await.unwrap();
        let limit = HEADER_READ_TIMEOUT + Duration::from_secs(5);
        let mut got = Vec::new();
        let end = tokio::time::timeout(limit, c.read_to_end(&mut got)).await;
        assert!(end.is_ok(), "still open after {bytes:?}");
        since.elapsed()
    }

    /// What the server answers to `parts`, sent 3 seconds apart, up to the
    /// end of its body.
    async fn answer(addr: SocketAddr, parts: &[&[u8]]) -> Vec<u8> {
        let mut c = TcpStream::connect(addr).await.unwrap();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            c.write_all(part).await.unwrap();
        }
        let mut got = Vec::new();
        while !got.windows(4).any(|w| w == b"done") {
            let n = c.read_buf(&mut got).await.unwrap();
            assert!(n > 0, "closed before its answer: {got:?}");
        }
        got
    }

    #[tokio::test]
    async fn a_connection_that_asks_nothing_is_closed_and_a_slow_answer_is_not() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // The answer takes longer than the headers may.
        let app = Router::new().route(
            "/",
            axum::routing::get(|| async {
                tokio::time::sleep(HEADER_READ_TIMEOUT + Duration::from_secs(2)).await;
                "done"
            }),
        );
        tokio::spawn(serve(listener, app, std::future::pending()));
        let slow: [&[u8]; 2] = [b"GET / HTTP/1.1\r\n", b"host: x\r\n\r\n"];
        let slow2: [&[u8]; 2] = [HTTP2, HTTP2_GET];
        let (silent, half, idle, one, two) = tokio::join!(
            kept(addr, b""),
            kept(addr, b"PRI * HTTP/2.0\r\n"),
            kept(addr, HTTP2),
            answer(addr, &slow),
            answer(addr, &slow2),
        );
        for t in [silent, half, idle] {
            assert!(t >= HEADER_READ_TIMEOUT - Duration::from_secs(1), "{t:?}");
        }
        assert!(one.starts_with(b"HTTP/1.1 200"), "{one:?}");
        assert!(!two.starts_with(b"HTTP/1.1"), "{two:?}");
    }
}

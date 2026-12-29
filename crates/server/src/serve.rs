//! The HTTP server loop (#346): `axum::serve` with a header read timeout,
//! which `axum::serve` does not expose. A client that opens a connection
//! and sends its headers slowly, or never finishes them, is cut off after
//! [`HEADER_READ_TIMEOUT`] instead of holding the connection open. The first
//! request has its limit here, from the moment the client connects; hyper's
//! timer has the later ones in HTTP/1. An HTTP/2 connection with no request
//! in progress for as long is asked to end.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::body::{Frame, Incoming, SizeHint};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::Instant;
use tower::ServiceExt;

/// How long a client has to send a request's headers; for the first one,
/// from the moment it connects. Fixed (D-014).
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// How long open connections get to finish once shutdown starts.
const DRAIN: Duration = Duration::from_secs(30);

/// How long an HTTP/2 connection has to end once asked to: the end of an
/// answer may still be on its way to a slow client.
const CLOSING: Duration = Duration::from_secs(20);

/// The requests of one connection.
struct Requests {
    /// In progress: their answer is not all handed over.
    open: usize,
    /// When the last one ended.
    ended: Instant,
    /// Whether the connection is HTTP/2, known from its first request.
    http2: Option<bool>,
}

type Shared = Arc<Mutex<Requests>>;

fn lock(requests: &Shared) -> MutexGuard<'_, Requests> {
    requests.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request in progress, until dropped.
struct InProgress(Shared);

impl InProgress {
    fn start(requests: &Shared, http2: bool) -> Self {
        let mut all = lock(requests);
        all.open += 1;
        all.http2 = Some(http2);
        drop(all);
        Self(requests.clone())
    }
}

impl Drop for InProgress {
    fn drop(&mut self) {
        let mut all = lock(&self.0);
        all.open = all.open.saturating_sub(1);
        all.ended = Instant::now();
    }
}

/// The body of an answer, whose request is in progress until its end.
struct Answer {
    body: Body,
    _request: InProgress,
}

impl hyper::body::Body for Answer {
    type Data = hyper::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// What to do with a connection when its time is up.
enum Next {
    /// Look again then; never for HTTP/1, whose timer hyper has.
    Look(Option<Instant>),
    /// No request came in time.
    Close,
    /// None is in progress any more.
    End,
}

fn next(requests: &Requests, now: Instant) -> Next {
    let quiet = requests.ended + HEADER_READ_TIMEOUT;
    match requests.http2 {
        None => Next::Close,
        Some(false) => Next::Look(None),
        Some(true) if requests.open > 0 => Next::Look(Some(now + HEADER_READ_TIMEOUT)),
        Some(true) if quiet > now => Next::Look(Some(quiet)),
        Some(true) => Next::End,
    }
}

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
    let (stop, stopped) = watch::channel(());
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
        let requests: Shared = Arc::new(Mutex::new(Requests {
            open: 0,
            ended: Instant::now(),
            http2: None,
        }));
        let seen = requests.clone();
        let svc = tower::service_fn(move |mut req: hyper::Request<Incoming>| {
            let request = InProgress::start(&seen, req.version() == hyper::Version::HTTP_2);
            req.extensions_mut().insert(ConnectInfo::<SocketAddr>(peer));
            let answer = app.clone().oneshot(req);
            async move {
                answer.await.map(|r| {
                    r.map(|body| Answer {
                        body,
                        _request: request,
                    })
                })
            }
        });
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(svc))
            .into_owned();
        let mut stopped = stopped.clone();
        tokio::spawn(async move {
            tokio::pin!(conn);
            // The limit is on what the client sends, never on an answer.
            let mut look = Some(Instant::now() + HEADER_READ_TIMEOUT);
            let (mut stopping, mut closing) = (false, false);
            loop {
                let time_is_up = async {
                    match look {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    _ = conn.as_mut() => return,
                    _ = stopped.changed(), if !stopping => {
                        stopping = true;
                        conn.as_mut().graceful_shutdown();
                    }
                    () = time_is_up => {
                        let now = Instant::now();
                        let what = next(&lock(&requests), now);
                        match what {
                            Next::Look(at) => look = at,
                            Next::Close => return,
                            Next::End if closing => return,
                            Next::End => {
                                closing = true;
                                look = Some(now + CLOSING);
                                conn.as_mut().graceful_shutdown();
                            }
                        }
                    }
                }
            }
        });
    }
    drop((listener, stopped));
    let _ = stop.send(());
    // Each connection has a receiver until it ends.
    if tokio::time::timeout(DRAIN, stop.closed()).await.is_err() {
        tracing::warn!("connections still open after the drain time; closing them");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    /// An empty HTTP/2 SETTINGS frame, after the preface.
    const HTTP2: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
    /// `GET /` for the host `x`, as the HEADERS frame of the stream 1.
    const HTTP2_GET: &[u8] = b"\0\0\x06\x01\x05\0\0\0\x01\x82\x84\x86\x41\x01x";

    /// `GET /index.html`, the same way.
    const HTTP2_INDEX: &[u8] = b"\0\0\x06\x01\x05\0\0\0\x01\x82\x85\x86\x41\x01x";

    /// Send `bytes`, then nothing: how long the server keeps the connection.
    async fn kept(addr: SocketAddr, bytes: &[u8]) -> Duration {
        let mut c = TcpStream::connect(addr).await.unwrap();
        let since = Instant::now();
        c.write_all(bytes).await.unwrap();
        let limit = HEADER_READ_TIMEOUT + CLOSING + Duration::from_secs(5);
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
        let slowly = || async {
            tokio::time::sleep(HEADER_READ_TIMEOUT + Duration::from_secs(2)).await;
            "done"
        };
        let app = Router::new()
            .route("/", axum::routing::get(slowly))
            .route("/index.html", axum::routing::get(|| async { "done" }));
        tokio::spawn(serve(listener, app, std::future::pending()));
        let slow: [&[u8]; 2] = [b"GET / HTTP/1.1\r\n", b"host: x\r\n\r\n"];
        let slow2: [&[u8]; 2] = [HTTP2, HTTP2_GET];
        // Asked and answered, then nothing more.
        let once = [HTTP2, HTTP2_INDEX].concat();
        let (silent, half, idle, after, one, two) = tokio::join!(
            kept(addr, b""),
            kept(addr, b"PRI * HTTP/2.0\r\n"),
            kept(addr, HTTP2),
            kept(addr, &once),
            answer(addr, &slow),
            answer(addr, &slow2),
        );
        for t in [silent, half, idle, after] {
            assert!(t >= HEADER_READ_TIMEOUT - Duration::from_secs(1), "{t:?}");
        }
        assert!(one.starts_with(b"HTTP/1.1 200"), "{one:?}");
        assert!(!two.starts_with(b"HTTP/1.1"), "{two:?}");
    }
}

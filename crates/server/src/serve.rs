//! The HTTP server loop (#346): `axum::serve` with a header read timeout,
//! which `axum::serve` does not expose. A client that opens a connection
//! and sends its headers slowly, or never finishes them, is cut off after
//! [`HEADER_READ_TIMEOUT`] instead of holding the connection open. The first
//! request has its limit here, from the moment the client connects; hyper's
//! timer has the later ones in HTTP/1. An HTTP/2 connection with no request
//! in progress for as long is asked to end, and one whose client reads nothing
//! of its answers for five minutes is closed.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::body::{Buf, Bytes, Frame, Incoming, SizeHint};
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

/// How long an HTTP/2 connection has to end once asked to.
const CLOSING: Duration = Duration::from_secs(20);

/// How long an HTTP/2 client may take nothing of the answers that wait for
/// it. A protection, not a setting (rule 17): a slow client that still reads
/// takes some of them many times over in that time.
const STALLED: Duration = Duration::from_secs(300);

/// The requests of one connection.
struct Requests {
    /// In progress: their answer is not all sent.
    open: usize,
    /// Pieces of their answers that wait for the client to read.
    unsent: usize,
    /// When some of these pieces last left, or began to wait.
    moved: Instant,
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

/// Data of an answer, on its way to the client. Its request is in progress
/// until the last of it is written: HTTP/2 takes a whole answer at once, and
/// sends it as fast as the client reads. The bytes are not copied.
struct Sending {
    data: Bytes,
    request: Arc<InProgress>,
}

impl Sending {
    fn new(data: Bytes, request: &Arc<InProgress>) -> Self {
        let mut all = lock(&request.0);
        // The client has all its time from the moment it has to read.
        if all.unsent == 0 {
            all.moved = Instant::now();
        }
        all.unsent += 1;
        drop(all);
        Self {
            data,
            request: request.clone(),
        }
    }
}

impl Buf for Sending {
    fn remaining(&self) -> usize {
        self.data.remaining()
    }

    fn chunk(&self) -> &[u8] {
        self.data.chunk()
    }

    fn advance(&mut self, cnt: usize) {
        self.data.advance(cnt);
        lock(&self.request.0).moved = Instant::now();
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let mut all = lock(&self.request.0);
        all.unsent = all.unsent.saturating_sub(1);
    }
}

/// The body of an answer, whose request is in progress until its end.
struct Answer {
    body: Body,
    request: Arc<InProgress>,
}

impl hyper::body::Body for Answer {
    type Data = Sending;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(cx);
        // Trailers go through as they are.
        frame.map_ok(|f| f.map_data(|data| Sending::new(data, &self.request)))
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
    /// No request came in time, or the client stopped reading.
    Close,
    /// None is in progress any more.
    End,
}

fn next(requests: &Requests, now: Instant) -> Next {
    let quiet = requests.ended + HEADER_READ_TIMEOUT;
    match requests.http2 {
        None => Next::Close,
        Some(false) => Next::Look(None),
        Some(true) if requests.unsent > 0 && requests.moved + STALLED <= now => Next::Close,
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
            unsent: 0,
            moved: Instant::now(),
            ended: Instant::now(),
            http2: None,
        }));
        let seen = requests.clone();
        let svc = tower::service_fn(move |mut req: hyper::Request<Incoming>| {
            let http2 = req.version() == hyper::Version::HTTP_2;
            let request = Arc::new(InProgress::start(&seen, http2));
            req.extensions_mut().insert(ConnectInfo::<SocketAddr>(peer));
            let answer = app.clone().oneshot(req);
            async move { answer.await.map(|r| r.map(|body| Answer { body, request })) }
        });
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(svc))
            .into_owned();
        let mut stopped = stopped.clone();
        tokio::spawn(async move {
            tokio::pin!(conn);
            // The limit is on what the client sends, never on an answer that
            // it still reads.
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

    /// An answer handed over in one piece reaches a client that reads it for
    /// longer than a quiet connection is kept.
    #[tokio::test]
    async fn a_slow_http2_reader_receives_the_whole_of_a_large_answer() {
        /// What a client lets the server send before it says more.
        const WINDOW: usize = 65_535;
        const MORE: usize = 40_000;
        const LARGE: usize = WINDOW + 5 * MORE;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let large = || async { vec![b'x'; LARGE] };
        let app = Router::new().route("/", axum::routing::get(large));
        tokio::spawn(serve(listener, app, std::future::pending()));
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(&[HTTP2, HTTP2_GET].concat()).await.unwrap();
        let since = Instant::now();
        let (mut got, mut allowed) = (0, WINDOW);
        while got < LARGE {
            if got == allowed {
                tokio::time::sleep(Duration::from_secs(8)).await;
                // For the connection, then for the stream 1.
                for stream in [0_u8, 1] {
                    let mut update = vec![0, 0, 4, 8, 0, 0, 0, 0, stream];
                    update.extend(u32::try_from(MORE).unwrap().to_be_bytes());
                    c.write_all(&update).await.unwrap();
                }
                allowed += MORE;
            }
            let mut head = [0; 9];
            let read = c.read_exact(&mut head).await;
            assert!(read.is_ok(), "closed after {got} of {LARGE}");
            let long = u32::from_be_bytes([0, head[0], head[1], head[2]]);
            let mut payload = vec![0; usize::try_from(long).unwrap()];
            c.read_exact(&mut payload).await.unwrap();
            // A DATA frame.
            if head[3] == 0 {
                assert!(payload.iter().all(|b| *b == b'x'));
                got += payload.len();
            }
        }
        assert_eq!(got, LARGE);
        assert!(since.elapsed() > HEADER_READ_TIMEOUT + CLOSING);
    }

    /// A client that reads nothing any more does not hold its connection for
    /// ever; one that waits for the server does.
    #[tokio::test]
    async fn a_client_that_stopped_reading_is_closed_and_one_that_waits_is_not() {
        let now = Instant::now();
        let requests: Shared = Arc::new(Mutex::new(Requests {
            open: 0,
            unsent: 0,
            moved: now,
            ended: now,
            http2: None,
        }));
        let after = |time: Duration| next(&lock(&requests), Instant::now() + time);
        let request = Arc::new(InProgress::start(&requests, true));
        assert!(matches!(after(STALLED * 2), Next::Look(Some(_))));

        let mut sending = Sending::new(Bytes::from_static(b"done"), &request);
        drop(request);
        let short = STALLED - Duration::from_secs(1);
        assert!(matches!(after(short), Next::Look(Some(_))));
        assert!(matches!(after(STALLED), Next::Close));
        // Reading some of it gives the client its time again.
        tokio::time::sleep(Duration::from_millis(20)).await;
        let read = Instant::now();
        sending.advance(2);
        assert!(lock(&requests).moved >= read);
        // All sent: the request has ended.
        drop(sending);
        assert!(matches!(after(HEADER_READ_TIMEOUT), Next::End));
    }
}

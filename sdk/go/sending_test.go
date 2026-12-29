package openlens

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"
)

// How events travel: one bad value, a server that is away, and the shutdown.

type sent struct {
	Event      string         `json:"event"`
	UUID       string         `json:"uuid"`
	Properties map[string]any `json:"properties"`
}

// fakeServer records the batches it gets and answers the nth request with
// what answer says.
type fakeServer struct {
	*httptest.Server
	mu      sync.Mutex
	batches [][]sent
	sizes   []int
}

func newFakeServer(t *testing.T, answer func(n int) int) *fakeServer {
	f := &fakeServer{}
	f.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		raw, _ := io.ReadAll(r.Body)
		var body struct{ Batch []sent }
		if err := json.Unmarshal(raw, &body); err != nil {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		f.mu.Lock()
		f.batches = append(f.batches, body.Batch)
		f.sizes = append(f.sizes, len(raw))
		n := len(f.batches)
		f.mu.Unlock()
		if answer != nil {
			w.WriteHeader(answer(n))
		}
	}))
	t.Cleanup(f.Close)
	return f
}

func (f *fakeServer) count() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return len(f.batches)
}

// names are the events of each batch, in the order received.
func (f *fakeServer) names() []string {
	f.mu.Lock()
	defer f.mu.Unlock()
	var out []string
	for _, b := range f.batches {
		var names []string
		for _, e := range b {
			names = append(names, e.Event)
		}
		out = append(out, strings.Join(names, " "))
	}
	return out
}

// errorLog is an OnError that keeps what it is told.
type errorLog struct {
	mu   sync.Mutex
	errs []string
}

func (l *errorLog) add(err error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.errs = append(l.errs, err.Error())
}

func (l *errorLog) all() []string {
	l.mu.Lock()
	defer l.mu.Unlock()
	return append([]string(nil), l.errs...)
}

func eventually(t *testing.T, what string, ok func() bool) {
	t.Helper()
	for end := time.Now().Add(10 * time.Second); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		if ok() {
			return
		}
	}
	t.Fatalf("not in 10 s: %s", what)
}

func start(t *testing.T, cfg Config) *Client {
	t.Helper()
	cfg.Key = "pk_t"
	if cfg.FlushInterval == 0 {
		cfg.FlushInterval = time.Minute
	}
	ol, err := New(cfg)
	if err != nil {
		t.Fatal(err)
	}
	return ol
}

type panics struct{}

func (panics) MarshalJSON() ([]byte, error) { panic("no text") }

func TestAValueJSONCannotHoldCostsItsPropertyOnly(t *testing.T) {
	srv := newFakeServer(t, nil)
	var log errorLog
	ol := start(t, Config{Host: srv.URL, OnError: log.add})
	loop := map[string]any{}
	loop["self"] = loop
	var deep any
	for i := 0; i < 300; i++ {
		deep = []any{deep}
	}
	nearly := any("x")
	for i := 0; i < maxDepth; i++ {
		nearly = []any{nearly}
	}
	cart := map[string]any{"items": 2}
	ol.Capture("u1", "before", nil)
	ol.Capture("u1", "paid", map[string]any{
		"amount": 9.9, "cart": cart, "cut": "caf\xc3", "nearly": nearly, "quoted": `a "[[{" \`,
		"nan": math.NaN(), "inf": math.Inf(1), "chan": make(chan int), "loop": loop, "deep": deep, "panics": panics{},
	})
	cart["items"] = 3
	ol.Capture("u1", "after", nil)
	ol.Shutdown()
	if got := srv.names(); len(got) != 1 || got[0] != "before paid after" {
		t.Fatalf("batches %q", got)
	}
	p := srv.batches[0][1].Properties
	if p["amount"] != 9.9 || p["cut"] != "caf\ufffd" || p["nearly"] == nil || p["quoted"] != `a "[[{" \` {
		t.Fatalf("the other properties are kept: %v", p)
	}
	if got := p["cart"].(map[string]any)["items"]; got != float64(2) {
		t.Fatalf("a map is sent as it was when captured: %v", got)
	}
	errs := strings.Join(log.all(), "\n")
	for _, k := range []string{"nan", "inf", "chan", "loop", "deep", "panics"} {
		if _, ok := p[k]; ok || !strings.Contains(errs, fmt.Sprintf("%q of \"paid\"", k)) {
			t.Fatalf("%s: left out and reported, got %v in\n%s", k, p[k], errs)
		}
	}
}

func TestAFullQueueIsSentWithoutHoldingTheCaller(t *testing.T) {
	gate := make(chan struct{})
	answer := sync.OnceFunc(func() { close(gate) })
	defer answer()
	srv := newFakeServer(t, func(int) int { <-gate; return 200 })
	var log errorLog
	ol := start(t, Config{Host: srv.URL, FlushAt: 2, Timeout: 20 * time.Second, OnError: log.add})
	captured := make(chan struct{})
	go func() {
		ol.Capture("u1", "a", nil)
		ol.Capture("u1", "b", nil)
		close(captured)
	}()
	select {
	case <-captured:
	case <-time.After(10 * time.Second):
		t.Fatal("Capture waited for the answer of the server")
	}
	eventually(t, "sent before the interval", func() bool { return srv.count() == 1 })
	ol.Capture("u1", "c", nil)
	answer()
	ol.Shutdown()
	if got := strings.Join(srv.names(), " "); got != "a b c" || len(log.all()) != 0 {
		t.Fatalf("nothing lost at the shutdown: %q, errors %v", got, log.all())
	}
}

func TestEventsAreKeptWhileTheServerIsAway(t *testing.T) {
	for _, away := range []int{429, 500, 503} {
		srv := newFakeServer(t, func(n int) int {
			if n <= 2 {
				return away
			}
			return 200
		})
		var log errorLog
		ol := start(t, Config{Host: srv.URL, FlushAt: 2, OnError: log.add})
		ol.Capture("u1", "a", nil)
		ol.Capture("u1", "b", nil)
		eventually(t, "the events are queued again", func() bool {
			ol.mu.Lock()
			defer ol.mu.Unlock()
			return ol.failing
		})
		ol.Flush() // the second request, also refused
		ol.Capture("u1", "c", nil)
		ol.Capture("u1", "d", nil)
		time.Sleep(50 * time.Millisecond)
		if n := srv.count(); n != 2 {
			t.Fatalf("%d: asked again at each event: %d requests", away, n)
		}
		ol.Flush()
		ol.Shutdown()
		if got := srv.names(); len(got) != 3 || got[2] != "a b c d" || len(log.all()) != 2 {
			t.Fatalf("%d: batches %q, errors %v", away, got, log.all())
		}
		for i, e := range srv.batches[0] {
			if e.UUID == "" || srv.batches[2][i].UUID != e.UUID {
				t.Fatalf("%d: event %d sent again under another UUID", away, i)
			}
		}
	}
}

func TestWhatTheServerRefusesIsDropped(t *testing.T) {
	srv := newFakeServer(t, func(n int) int {
		if n == 1 {
			return 400
		}
		return 200
	})
	ol := start(t, Config{Host: srv.URL})
	ol.Capture("u1", "a", nil)
	ol.Flush()
	ol.Capture("u1", "b", nil)
	ol.Shutdown()
	if got := srv.names(); len(got) != 2 || got[0] != "a" || got[1] != "b" {
		t.Fatalf("batches %q", got)
	}
}

func TestTheQueueAndTheBodiesHaveABound(t *testing.T) {
	srv := newFakeServer(t, nil)
	var log errorLog
	ol := start(t, Config{Host: srv.URL, FlushAt: 1 << 30, Timeout: time.Minute, OnError: log.add})
	text := strings.Repeat("x", 3000)
	for i := 0; i < maxQueue+10; i++ {
		ol.Capture("u1", fmt.Sprintf("e%d", i), map[string]any{"text": text})
	}
	ol.Shutdown()
	names := strings.Fields(strings.Join(srv.names(), " "))
	if len(names) != maxQueue {
		t.Fatalf("%d events sent", len(names))
	}
	if first, last := names[0], names[maxQueue-1]; first != "e10" || last != fmt.Sprintf("e%d", maxQueue+9) {
		t.Fatalf("the oldest go: from %s to %s", first, last)
	}
	for i, size := range srv.sizes {
		if size > 1<<20 || len(srv.batches[i]) > 1000 {
			t.Fatalf("batch %d: %d bytes, %d events", i, size, len(srv.batches[i]))
		}
	}
	if got := strings.Join(log.all(), "\n"); !strings.Contains(got, "10 events dropped") {
		t.Fatalf("the loss is reported: %q", got)
	}
}

func TestShutdownGivesUpOnAServerThatDoesNotAnswer(t *testing.T) {
	gate := make(chan struct{})
	srv := newFakeServer(t, func(int) int { <-gate; return 200 })
	defer close(gate)
	// The app's own client has no timeout.
	ol := start(t, Config{Host: srv.URL, FlushAt: 1, Timeout: 300 * time.Millisecond, HTTPClient: &http.Client{}})
	ol.Capture("u1", "a", nil)
	eventually(t, "a request is running", func() bool { return srv.count() == 1 })
	ol.Capture("u1", "b", nil)
	done := make(chan struct{})
	go func() { ol.Shutdown(); close(done) }()
	select {
	case <-done:
	case <-time.After(10 * time.Second):
		t.Fatal("Shutdown waits without an end")
	}
}

func TestShutdownStartsNoRequestAfterItsTimeEvenOnASlowServer(t *testing.T) {
	srv := newFakeServer(t, func(int) int { time.Sleep(400 * time.Millisecond); return 200 })
	var log errorLog
	ol := start(t, Config{Host: srv.URL, FlushAt: 2500, Timeout: 500 * time.Millisecond, OnError: log.add})
	for i := 0; i < 2500; i++ {
		ol.Capture("u1", "a", nil)
	}
	eventually(t, "a request is running", func() bool { return srv.count() == 1 })
	ol.Shutdown()
	// One in the first timeout, one started just before its end.
	if n := srv.count(); n > 2 || len(log.all()) == 0 {
		t.Fatalf("%d requests, errors %v", n, log.all())
	}
}

func TestNothingAnErrorHandlerDoesStopsTheSDK(t *testing.T) {
	srv := newFakeServer(t, func(n int) int {
		if n == 1 {
			return 503
		}
		return 200
	})
	var ol *Client
	var log errorLog
	ready := make(chan struct{})
	ol = start(t, Config{Host: srv.URL, FlushAt: 1, FlushInterval: 100 * time.Millisecond, OnError: func(err error) {
		<-ready
		log.add(err)
		ol.Flush()
		panic("the handler's own")
	}})
	close(ready)
	ol.Capture("u1", "a", nil)
	eventually(t, "the goroutine tried again", func() bool { return srv.count() == 2 })
	ol.Shutdown()
	if errs := log.all(); len(errs) != 1 {
		t.Fatalf("reported %v", errs)
	}
}

func TestErrorsDoNotQuoteTheUser(t *testing.T) {
	for _, host := range []string{"http://127.0.0.1:9", "http://lens example"} {
		var log errorLog
		ol := start(t, Config{Host: host, Timeout: time.Second, OnError: log.add})
		if ol.IsEnabled(context.Background(), "beta", "user-42", Traits{Role: "owner", Account: "acme"}) {
			t.Fatal("flag on without an answer")
		}
		ol.Shutdown()
		errs := log.all()
		if len(errs) != 1 {
			t.Fatalf("%s: reported %v", host, errs)
		}
		for _, private := range []string{"user-42", "acme", "owner"} {
			if strings.Contains(errs[0], private) {
				t.Fatalf("%s: %q quotes the user", host, errs[0])
			}
		}
	}
}

package openlens

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"math"
	"math/big"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
	"unicode/utf8"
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
		_, _ = io.WriteString(w, `{"accepted":1,"rejected":[]}`)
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
	for i := 0; i < maxDepth-1; i++ {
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

// written is JSON the app wrote itself: encoding/json checks its syntax only.
type written string

func (w written) MarshalJSON() ([]byte, error) { return []byte(w), nil }

func TestJSONThatTheAppWroteDoesNotLoseTheBatch(t *testing.T) {
	ol := start(t, Config{Host: "http://127.0.0.1:9", Timeout: time.Second})
	defer ol.Shutdown()
	var log errorLog
	ol.cfg.OnError = log.add
	big, _ := new(big.Int).SetString("1"+strings.Repeat("0", 400), 10)
	ol.Capture("u1", "raw", map[string]any{
		"half": json.RawMessage(`{"a":["cut \ud83d","\\ud83d",12345678901234567890]}`), "pair": json.RawMessage(`"\ud83d\ude00"`),
		"bytes": json.RawMessage("\"caf\xc3\""), "own": written(`"\uDC00"`), "inside": map[string]any{"n": []any{written(`"\ud800"`)}},
		"small": json.Number("1e-999"), "fine": json.Number("1.5e300"), "html": "<a&b>",
		"number": json.Number("1e999"), "list": []any{json.RawMessage(`-1E400`)}, "big": big,
	})
	ol.mu.Lock()
	line := string(ol.queue[0])
	ol.mu.Unlock()
	for _, want := range []string{
		"\"half\":{\"a\":[\"cut \ufffd\",\"\\\\ud83d\",12345678901234567890]}", "\"pair\":\"\U0001f600\"",
		"\"bytes\":\"caf\ufffd\"", "\"own\":\"\ufffd\"", "\"inside\":{\"n\":[\"\ufffd\"]}",
		`"small":1e-999`, `"fine":1.5e300`, `"html":"<a&b>"`,
	} {
		if !strings.Contains(line, want) {
			t.Errorf("%s is not in %s", want, line)
		}
	}
	errs := strings.Join(log.all(), "\n")
	for _, k := range []string{"number", "list", "big"} {
		if strings.Contains(line, `"`+k+`"`) || !strings.Contains(errs, fmt.Sprintf("%q of \"raw\"", k)) {
			t.Errorf("%s: left out and reported: %s\n%s", k, line, errs)
		}
	}
	if !json.Valid([]byte(line)) || !utf8.ValidString(line) {
		t.Errorf("not JSON: %s", line)
	}
}

func TestWhatTheServerWouldRefuseIsSaid(t *testing.T) {
	srv := newFakeServer(t, nil)
	var log errorLog
	ol := start(t, Config{Host: srv.URL, Release: "v1", OnError: log.add})
	nested := func(lists int, inner any) any {
		for i := 0; i < lists; i++ {
			inner = []any{inner}
		}
		return inner
	}
	// The server counts a text as 1 and takes 10.
	ol.Capture("u1", "deep", map[string]any{"fits": nested(9, "x"), "empty": nested(9, []any{}), "over": nested(10, "x")})
	// It takes 64 KB of properties, in UTF-8, without those it stores apart.
	room := 64<<10 - len(`{"$lib":"go","text":""}`)
	exact := strings.Repeat("<", room)
	ol.Capture("u1", "fits", map[string]any{"text": exact, "$role": strings.Repeat("r", 2000)})
	ol.Capture("u1", "over", map[string]any{"text": exact + "<"})
	ol.Capture("u1", "$feedback", map[string]any{"$text": strings.Repeat("a", 100_000)}) // which it cuts itself
	ol.Shutdown()
	if got := srv.names(); len(got) != 1 || got[0] != "deep fits $feedback" {
		t.Fatalf("batches %q", got)
	}
	p := srv.batches[0][0].Properties
	if _, over := p["over"]; over || p["fits"] == nil || p["empty"] == nil {
		t.Fatalf("properties %v", p)
	}
	errs := log.all()
	if len(errs) != 2 || !strings.Contains(errs[0], `"over" of "deep" left out`) || !strings.Contains(errs[1], `"over" dropped: its properties pass 64 KB`) {
		t.Fatalf("reported %q", errs)
	}
}

func TestTheEventsThatTheServerRefusesInAnAnswer200AreCounted(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		_, _ = io.WriteString(w, `{"accepted":1,"rejected":[{"index":1,"reason":"distinct_id is too long"}]}`)
	}))
	defer srv.Close()
	var log errorLog
	ol := start(t, Config{Host: srv.URL, OnError: log.add})
	ol.Capture("u1", "a", nil)
	ol.Capture(strings.Repeat("a", 300), "a", nil)
	ol.Shutdown()
	if errs := log.all(); len(errs) != 1 || errs[0] != "openlens: 1 events refused by the server" {
		t.Fatalf("reported %q", errs)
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

func TestABurstIsSentWholeWhileTheServerAnswers(t *testing.T) {
	srv := newFakeServer(t, func(int) int { time.Sleep(10 * time.Millisecond); return 200 })
	var log errorLog
	ol := start(t, Config{Host: srv.URL, Timeout: time.Minute, OnError: log.add})
	for i := 0; i < 20_000; i++ {
		ol.Capture("u1", fmt.Sprintf("e%d", i), nil)
	}
	ol.Shutdown()
	names := strings.Fields(strings.Join(srv.names(), " "))
	if len(names) != 20_000 || len(log.all()) != 0 {
		t.Fatalf("%d events sent, errors %q", len(names), log.all())
	}
	for i, name := range names {
		if name != fmt.Sprintf("e%d", i) {
			t.Fatalf("event %d is %s", i, name)
		}
	}
}

func TestAServerThatIsAwayKeepsFewerEvents(t *testing.T) {
	srv := newFakeServer(t, func(n int) int {
		if n == 1 {
			return 503
		}
		return 200
	})
	var log errorLog
	ol := start(t, Config{Host: srv.URL, FlushAt: 1 << 30, Timeout: time.Minute, OnError: log.add})
	text := strings.Repeat("x", 3000)
	for i := 0; i < maxAway+5; i++ {
		ol.Capture("u1", fmt.Sprintf("e%d", i), map[string]any{"text": text})
	}
	ol.Flush()
	for i := 0; i < 5; i++ {
		ol.Capture("u1", fmt.Sprintf("e%d", maxAway+5+i), nil)
	}
	ol.Shutdown()
	names := strings.Fields(strings.Join(srv.names()[1:], " "))
	if len(names) != maxAway {
		t.Fatalf("%d events sent", len(names))
	}
	if first, last := names[0], names[maxAway-1]; first != "e10" || last != fmt.Sprintf("e%d", maxAway+9) {
		t.Fatalf("the oldest go: from %s to %s", first, last)
	}
	for i, size := range srv.sizes {
		if size > 1<<20 || len(srv.batches[i]) > 1000 {
			t.Fatalf("batch %d: %d bytes, %d events", i, size, len(srv.batches[i]))
		}
	}
	if got := strings.Count(strings.Join(log.all(), "\n"), "5 events dropped"); got != 2 {
		t.Fatalf("the loss is reported: %q", log.all())
	}
}

func TestTheQueueHasABoundInBytes(t *testing.T) {
	ol := start(t, Config{Host: "http://127.0.0.1:9", FlushAt: 1 << 30, Timeout: time.Second})
	defer ol.Shutdown()
	text := strings.Repeat("x", 60_000)
	for i := 0; i < 700; i++ {
		ol.Capture("u1", "big", map[string]any{"text": text})
	}
	ol.mu.Lock()
	defer ol.mu.Unlock()
	size := 0
	for _, line := range ol.queue {
		size += len(line)
	}
	if size != ol.bytes || size > maxQueueBytes || size < maxQueueBytes-100_000 || ol.dropped != 700-len(ol.queue) {
		t.Fatalf("%d bytes, counted as %d, %d dropped", size, ol.bytes, ol.dropped)
	}
}

func TestAnEventCapturedAfterShutdownIsReportedAndWaitsForAFlush(t *testing.T) {
	srv := newFakeServer(t, nil)
	var ol *Client
	var log errorLog
	ol = start(t, Config{Host: srv.URL, FlushAt: 1, OnError: func(err error) {
		log.add(err)
		ol.Capture("u1", "noted", nil) // it does not go on for ever
	}})
	ol.Shutdown()
	ol.Capture("u1", "late", nil)
	if errs := log.all(); len(errs) != 1 || !strings.Contains(errs[0], `"late" captured after Shutdown`) {
		t.Fatalf("reported %q", errs)
	}
	ol.Flush()
	if got := srv.names(); len(got) != 1 || got[0] != "late noted" {
		t.Fatalf("batches %q", got)
	}
}

func TestTheTimeoutOfTheAppsClientIsKept(t *testing.T) {
	for _, c := range []struct{ given, client, want time.Duration }{
		{0, 0, 5 * time.Second},
		{0, 30 * time.Second, 30 * time.Second},
		{time.Second, 30 * time.Second, time.Second},
	} {
		ol := start(t, Config{Host: "http://127.0.0.1:9", Timeout: c.given, HTTPClient: &http.Client{Timeout: c.client}})
		if ol.cfg.Timeout != c.want {
			t.Errorf("%v and %v: %v", c.given, c.client, ol.cfg.Timeout)
		}
		ol.Shutdown()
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

func TestAnErrorHandlerMayCaptureAndShutDown(t *testing.T) {
	srv := newFakeServer(t, func(int) int { return 400 })
	var ol *Client
	var log errorLog
	ol = start(t, Config{Host: srv.URL, FlushAt: 1, Timeout: 100 * time.Millisecond, OnError: func(err error) {
		log.add(err)
		ol.Capture("u1", "noted", nil)
		ol.Shutdown()
	}})
	ol.Capture("u1", "a", nil)
	eventually(t, "the refusal is reported", func() bool { return len(log.all()) > 0 })
	done := make(chan struct{})
	go func() { ol.Shutdown(); close(done) }()
	select {
	case <-done:
	case <-time.After(10 * time.Second):
		t.Fatal("Shutdown waits without an end")
	}
	if n, errs := srv.count(), log.all(); n > 2 || len(errs) > 3 {
		t.Fatalf("%d requests, reports %q", n, errs)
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

func TestEventsWaitWhenSomethingElseAnswers(t *testing.T) {
	for _, c := range []struct {
		status             int
		location, body, as string
	}{
		{301, "https://lens.example.com/ol/capture?key=s3cr3t", "", "HTTP 301, a redirect to https://lens.example.com/ol: "},
		{302, "https://sso.example.com/login/user-42?next=s3cr3t", "", "HTTP 302, a redirect to https://sso.example.com: "},
		{308, "", "", "HTTP 308, a redirect: "},
		{200, "", "<html>Sign in</html>", "HTTP 200, but not as OpenLens does"},
		{200, "", "{}", "HTTP 200, but not as OpenLens does"},
	} {
		var n atomic.Int32
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if raw, _ := io.ReadAll(r.Body); n.Add(1) == 3 {
				_, _ = fmt.Fprintf(w, `{"accepted":%d,"rejected":[]}`, strings.Count(string(raw), "distinct_id"))
				return
			}
			if c.location != "" {
				w.Header().Set("location", c.location)
			}
			w.WriteHeader(c.status)
			_, _ = io.WriteString(w, c.body)
		}))
		var log errorLog
		ol := start(t, Config{Host: srv.URL, OnError: log.add})
		waiting := func() int {
			ol.mu.Lock()
			defer ol.mu.Unlock()
			return len(ol.queue)
		}
		ol.Capture("u1", "a", nil)
		ol.Flush()
		ol.Capture("u1", "b", nil)
		ol.Flush()
		if errs := log.all(); waiting() != 2 || len(errs) != 1 || !strings.Contains(errs[0], c.as) || strings.Contains(errs[0], "s3cr3t") || strings.Contains(errs[0], "user-42") {
			t.Fatalf("%d: %d events wait, said once: %q", c.status, waiting(), errs)
		}
		ol.Flush()
		if waiting() != 0 {
			t.Fatalf("%d: %d events wait once OpenLens answers", c.status, waiting())
		}
		ol.Capture("u1", "c", nil)
		ol.Shutdown()
		if errs := log.all(); len(errs) != 3 || !strings.Contains(errs[2], "1 events not sent") {
			t.Fatalf("%d: said again, with what is lost at the end: %q", c.status, errs)
		}
		srv.Close()
	}
}

func TestAnAppWithoutAHandlerReadsOnceThatSomethingElseAnswers(t *testing.T) {
	var out strings.Builder
	before := log.Writer()
	log.SetOutput(&out)
	defer log.SetOutput(before)
	for lines, onError := range []func(error){func(error) {}, nil} {
		out.Reset()
		var status atomic.Int32
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
			w.Header().Set("location", "https://lens.example.com/ol/capture?key=s3cr3t")
			w.WriteHeader(int(status.Load()))
			_, _ = io.WriteString(w, `{"accepted":1,"rejected":[]}`)
		}))
		ol := start(t, Config{Host: srv.URL, FlushInterval: time.Hour, OnError: onError})
		send := func(answer int32) {
			status.Store(answer)
			ol.Capture("u1", "a", nil)
			ol.Flush()
		}
		send(503)
		if out.String() != "" {
			t.Fatalf("any other error is silent: %q", out.String())
		}
		send(307)
		send(307)
		if n := strings.Count(out.String(), "\n"); n != lines {
			t.Fatalf("%d lines for two sends, not %d: %q", n, lines, out.String())
		}
		send(200)
		send(307)
		status.Store(200)
		ol.Shutdown()
		srv.Close()
		if n := strings.Count(out.String(), "HTTP 307, a redirect to https://lens.example.com/ol: "); n != 2*lines {
			t.Fatalf("%d lines, not %d, once OpenLens answered between them: %q", n, 2*lines, out.String())
		}
		if strings.Contains(out.String(), "s3cr3t") || strings.Contains(out.String(), "u1") {
			t.Fatalf("private: %q", out.String())
		}
	}
}

// An OnError that shuts down, told by the last send of Shutdown itself and then
// by a Flush.
func TestAnErrorHandlerMayShutDownWhateverReports(t *testing.T) {
	for name, end := range map[string]func(*Client){"Shutdown": (*Client).Shutdown, "Flush": (*Client).Flush} {
		srv := newFakeServer(t, func(int) int { return 400 })
		var ol *Client
		var log errorLog
		ol = start(t, Config{Host: srv.URL, OnError: func(err error) {
			log.add(err)
			ol.Shutdown()
		}})
		ol.Capture("u1", "a", nil)
		done := make(chan struct{})
		go func() { end(ol); close(done) }()
		select {
		case <-done:
		case <-time.After(10 * time.Second):
			t.Fatalf("%s: Shutdown in OnError waits for itself", name)
		}
		if n, errs := srv.count(), log.all(); n != 1 || len(errs) != 1 {
			t.Fatalf("%s: %d requests, reports %q", name, n, errs)
		}
	}
}

package openlens

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestBatchesAndFlags(t *testing.T) {
	var mu sync.Mutex
	var got []map[string]any
	var key string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodPost {
			var b map[string]any
			_ = json.NewDecoder(r.Body).Decode(&b)
			mu.Lock()
			got = append(got, b)
			key = r.Header.Get("x-openlens-key")
			mu.Unlock()
			_, _ = w.Write([]byte(`{"accepted":3}`))
			return
		}
		flags := []string{}
		if r.URL.Query().Get("role") == "admin" {
			flags = append(flags, "beta")
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"flags": flags})
	}))
	defer srv.Close()
	ol, err := New(Config{Host: srv.URL + "/", Key: "pk_t", Release: "v9", FlushInterval: time.Minute})
	if err != nil {
		t.Fatal(err)
	}
	ol.Identify("u1", Traits{Role: "admin", Seats: 12, DisplayName: "Lena Fischer"})
	ol.Capture("u1", "invoice_sent", nil)
	ol.Feature("u1", "export", nil)
	ol.Identify("u1", Traits{ClearDisplayName: true})
	ol.Identify("u2", Traits{Role: "viewer"})
	ol.Shutdown()
	if len(got) != 1 || key != "pk_t" {
		t.Fatalf("want one batch with the key, got %d batches, key %q", len(got), key)
	}
	batch := got[0]["batch"].([]any)
	names := []string{}
	for _, e := range batch {
		names = append(names, e.(map[string]any)["event"].(string))
	}
	if len(names) != 5 || names[0] != "$identify" || names[1] != "invoice_sent" || names[2] != "$feature" {
		t.Fatalf("events %v", names)
	}
	p0 := batch[0].(map[string]any)["properties"].(map[string]any)
	p1 := batch[1].(map[string]any)["properties"].(map[string]any)
	if p0["$role"] != "admin" || p0["$seats"] != float64(12) || p0["$display_name"] != "Lena Fischer" || p1["$release"] != "v9" || p1["$lib"] != "go" {
		t.Fatalf("properties %v %v", p0, p1)
	}
	if name, sent := batch[3].(map[string]any)["properties"].(map[string]any)["$display_name"]; !sent || name != "" {
		t.Fatalf("a name is taken away with an empty one, got %v (%v)", name, sent)
	}
	if name, sent := batch[4].(map[string]any)["properties"].(map[string]any)["$display_name"]; sent {
		t.Fatalf("no name was given, got %v", name)
	}
	if !ol.IsEnabled(context.Background(), "beta", "u1", Traits{Role: "admin"}) {
		t.Fatal("beta should be on for admin")
	}
	if ol.IsEnabled(context.Background(), "beta", "u2", Traits{Role: "member"}) {
		t.Fatal("beta should be off for member")
	}
}

func TestAIOutcomeCarriesLabelsAndItsSession(t *testing.T) {
	ol, err := New(Config{Host: "http://127.0.0.1:9", Key: "pk_t", Timeout: time.Second, FlushInterval: time.Minute, OnError: func(error) {}})
	if err != nil {
		t.Fatal(err)
	}
	ol.AIOutcome("u1", "summary", "edited", AIAnswer{PromptVersion: "v2", SessionID: "s-1"})
	var ev struct {
		Event      string
		SessionID  string `json:"session_id"`
		Properties map[string]any
	}
	ol.mu.Lock()
	err = json.Unmarshal(ol.queue[0], &ev)
	ol.mu.Unlock()
	if err != nil || ev.Event != "$ai_outcome" || ev.SessionID != "s-1" || ev.Properties["$outcome"] != "edited" || ev.Properties["$prompt_version"] != "v2" {
		t.Fatalf("event %v", ev)
	}
	if _, ok := ev.Properties["$model"]; ok {
		t.Fatal("no model was given")
	}
	ol.Shutdown()
}

func TestAFlagThatCannotBeCheckedIsOffAndReported(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusServiceUnavailable)
		_, _ = w.Write([]byte(`{"error":"the flags could not be read now, try again"}`))
	}))
	defer srv.Close()
	var errs []error
	ol, err := New(Config{Host: srv.URL, Key: "pk_t", FlushInterval: time.Minute, OnError: func(e error) { errs = append(errs, e) }})
	if err != nil {
		t.Fatal(err)
	}
	defer ol.Shutdown()
	if ol.IsEnabled(context.Background(), "beta", "u1", Traits{}) {
		t.Fatal("flag on without an answer")
	}
	if len(errs) != 1 || !strings.Contains(errs[0].Error(), "503") {
		t.Fatalf("reported %v", errs)
	}
}

func TestNeverPanicsWhenDown(t *testing.T) {
	var errs []error
	var mu sync.Mutex
	ol, err := New(Config{Host: "http://127.0.0.1:9", Key: "pk_t", Timeout: time.Second, FlushInterval: time.Minute,
		OnError: func(e error) { mu.Lock(); errs = append(errs, e); mu.Unlock() }})
	if err != nil {
		t.Fatal(err)
	}
	ol.Capture("u1", "x", nil)
	ol.Shutdown()
	if ol.IsEnabled(context.Background(), "beta", "u1", Traits{}) {
		t.Fatal("flag on while down")
	}
	if len(errs) < 1 {
		t.Fatal("errors should reach OnError")
	}
}

func TestRequiresHostAndKey(t *testing.T) {
	if _, err := New(Config{Host: "http://x"}); err == nil {
		t.Fatal("missing key accepted")
	}
}

func TestCheckIn(t *testing.T) {
	var mu sync.Mutex
	var seen []*http.Request
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		seen = append(seen, r)
		n := len(seen)
		mu.Unlock()
		if n > 1 {
			w.WriteHeader(http.StatusTooManyRequests)
		}
		_, _ = w.Write([]byte(`{}`))
	}))
	defer srv.Close()
	var errs int
	ol, err := New(Config{Host: srv.URL, Key: "pk_t", FlushInterval: time.Minute, OnError: func(error) { mu.Lock(); errs++; mu.Unlock() }})
	if err != nil {
		t.Fatal(err)
	}
	defer ol.Shutdown()
	ctx := context.Background()
	if !ol.CheckIn(ctx, "nightly-export", CheckInOptions{Status: "error", Duration: 1500 * time.Millisecond, ExpectEvery: 24 * time.Hour}) {
		t.Fatal("first check-in should succeed")
	}
	mu.Lock()
	r := seen[0]
	mu.Unlock()
	q := r.URL.Query()
	if r.Method != http.MethodPost || r.URL.Path != "/check-in/nightly-export" || r.Header.Get("x-openlens-key") != "pk_t" {
		t.Fatalf("request %s %s", r.Method, r.URL)
	}
	if q.Get("status") != "error" || q.Get("ms") != "1500" || q.Get("expectEvery") != "86400" || q.Get("key") != "" {
		t.Fatalf("query %v", q)
	}
	if ol.CheckIn(ctx, "nightly-export", CheckInOptions{}) {
		t.Fatal("a refused check-in reports false")
	}
	mu.Lock()
	defer mu.Unlock()
	if errs < 1 {
		t.Fatal("the refusal goes to OnError")
	}
}

func TestSubscription(t *testing.T) {
	var mu sync.Mutex
	var paths, auth []string
	var bodies []map[string]any
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var b map[string]any
		_ = json.NewDecoder(r.Body).Decode(&b)
		mu.Lock()
		paths = append(paths, r.URL.Path)
		auth = append(auth, r.Header.Get("authorization")+r.Header.Get("x-openlens-key"))
		bodies = append(bodies, b)
		n := len(bodies)
		mu.Unlock()
		if n > 1 {
			w.WriteHeader(http.StatusUnprocessableEntity)
		}
	}))
	defer srv.Close()
	errs := 0
	cfg := Config{Host: srv.URL, Key: "pk_t", Environment: "production", FlushInterval: time.Minute, OnError: func(error) { mu.Lock(); errs++; mu.Unlock() }}
	bare, err := New(cfg)
	if err != nil {
		t.Fatal(err)
	}
	defer bare.Shutdown()
	cfg.Token, cfg.Project = "olt_t", "shop"
	ol, err := New(cfg)
	if err != nil {
		t.Fatal(err)
	}
	defer ol.Shutdown()
	ctx := context.Background()
	change := SubscriptionChange{Account: "acme", Amount: 49.9, Currency: "EUR", Status: "active", Seats: 3}
	if !ol.Subscription(ctx, change) {
		t.Fatal("the first call should succeed")
	}
	if ol.Subscription(ctx, change) || bare.Subscription(ctx, change) {
		t.Fatal("a refusal and a missing token report false")
	}
	mu.Lock()
	defer mu.Unlock()
	if len(bodies) != 2 || errs != 2 {
		t.Fatalf("%d sent, %d errors", len(bodies), errs)
	}
	if paths[0] != "/api/projects/shop/subscriptions" || auth[0] != "Bearer olt_t" {
		t.Fatalf("request %q %q", paths[0], auth[0])
	}
	b := bodies[0]
	if len(b) != 6 || b["account"] != "acme" || b["amount"] != 49.9 || b["seats"] != float64(3) || b["environment"] != "production" {
		t.Fatalf("body %v", b)
	}
}

func TestTheSubscriptionTokenIsInNoText(t *testing.T) {
	var auth []string
	srv := httptest.NewServer(http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) { auth = append(auth, r.Header.Get("authorization")) }))
	defer srv.Close()
	change := SubscriptionChange{Account: "acme", Amount: 1, Currency: "EUR", Status: "active"}
	for _, token := range []string{"olt_a\nolt_b", "olt_a olt_b", "olt_é", " \n"} {
		var told []error
		ol, err := New(Config{Host: srv.URL, Key: "pk_t", Token: token, FlushInterval: time.Minute, OnError: func(e error) { told = append(told, e) }})
		if err != nil {
			t.Fatal(err)
		}
		if ol.Subscription(context.Background(), change) || len(told) != 1 || !strings.Contains(told[0].Error(), "Config.Token") || strings.Contains(told[0].Error(), "olt_") {
			t.Errorf("%q", told)
		}
		ol.Shutdown()
	}
	// As a secret read from a file is: with the line break at its end.
	ol, err := New(Config{Host: srv.URL, Key: "pk_t", Token: "olt_w\n", FlushInterval: time.Minute})
	if err != nil {
		t.Fatal(err)
	}
	defer ol.Shutdown()
	if !ol.Subscription(context.Background(), change) || len(auth) != 1 || auth[0] != "Bearer olt_w" {
		t.Errorf("sent %q", auth)
	}
	if text := fmt.Sprintf("%+v %#v", ol, ol); strings.Contains(text, "olt_w") {
		t.Errorf("in %s", text)
	}
}

func TestWhatIsSentFollowsNoRedirect(t *testing.T) {
	// The same host name, where the HTTP client would keep the token.
	var asked atomic.Int32
	other := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { asked.Add(1) }))
	defer other.Close()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, other.URL, http.StatusTemporaryRedirect)
	}))
	defer srv.Close()
	var errs []error
	ol, err := New(Config{Host: srv.URL, Key: "pk_t", Token: "olt_t", FlushInterval: time.Minute, OnError: func(e error) { errs = append(errs, e) }})
	if err != nil {
		t.Fatal(err)
	}
	defer ol.Shutdown()
	if ol.Subscription(context.Background(), SubscriptionChange{Account: "acme", Amount: 1, Currency: "EUR", Status: "active"}) {
		t.Fatal("a redirect is not an answer")
	}
	ol.Capture("u1", "a", nil)
	ol.Flush()
	if ol.CheckIn(context.Background(), "nightly-export", CheckInOptions{}) {
		t.Fatal("a redirect is not an answer to a check-in")
	}
	if asked.Load() != 0 {
		t.Fatal("the redirect was followed")
	}
	if len(errs) != 3 || !strings.Contains(errs[0].Error(), "307") {
		t.Fatalf("reported %v", errs)
	}
}

func TestDetectRelease(t *testing.T) {
	sha := "0123456789abcdef0123456789abcdef01234567"
	env := func(m map[string]string) func(string) string { return func(k string) string { return m[k] } }
	if got := DetectRelease(env(map[string]string{"RENDER_GIT_COMMIT": "abc", "GITHUB_SHA": sha})); got != sha[:12] {
		t.Fatalf("earlier variable first, shortened: %q", got)
	}
	if got := DetectRelease(env(map[string]string{"SOURCE_COMMIT": " ", "HEROKU_SLUG_COMMIT": "v12"})); got != "v12" {
		t.Fatalf("blank skipped: %q", got)
	}
	t.Setenv("SOURCE_COMMIT", "deadbeef")
	ol, _ := New(Config{Host: "http://x", Key: "k", FlushInterval: time.Minute})
	ol2, _ := New(Config{Host: "http://x", Key: "k", Release: "v2", FlushInterval: time.Minute})
	defer ol.Shutdown()
	defer ol2.Shutdown()
	if ol.cfg.Release != "deadbeef" || ol2.cfg.Release != "v2" {
		t.Fatalf("host commit by default, explicit wins: %q %q", ol.cfg.Release, ol2.cfg.Release)
	}
}

func failingHandler() error { return &os.PathError{Op: "open", Path: "/data/42", Err: os.ErrNotExist} }

func TestCaptureException(t *testing.T) {
	var mu sync.Mutex
	var errs []map[string]any
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var b struct{ Batch []map[string]any }
		_ = json.NewDecoder(r.Body).Decode(&b)
		mu.Lock()
		for _, e := range b.Batch {
			if e["event"] == "$error" {
				errs = append(errs, e)
			}
		}
		mu.Unlock()
		_, _ = w.Write([]byte(`{"accepted":1}`))
	}))
	defer srv.Close()
	ol, _ := New(Config{Host: srv.URL, Key: "pk_t", FlushInterval: time.Minute})
	h := http.Header{}
	h.Set("traceparent", "00-"+strings.Repeat("a", 32)+"-"+strings.Repeat("b", 16)+"-01")
	h.Set("X-OpenLens-Session", "s1")
	ctx := RequestContext(h)
	ctx.Route, ctx.Method = "/api/entries/{id}", "get"
	ol.CaptureException(failingHandler(), ctx)
	for i := 0; i < 10; i++ {
		ol.CaptureException(errors.New("same"), ErrorContext{})
	}
	func() {
		defer func() { _ = recover() }()
		defer ol.CapturePanic()
		panic("boom")
	}()
	ol.Shutdown()
	mu.Lock()
	defer mu.Unlock()
	first := errs[0]
	p := first["properties"].(map[string]any)
	if first["distinct_id"] != ServerID || first["session_id"] != "s1" || p["trace_id"] != strings.Repeat("a", 32) {
		t.Fatalf("context %v", first)
	}
	if p["$kind"] != "server" || p["exception.type"] != "*fs.PathError" || p["http.route"] != "/api/entries/{id}" || p["http.request.method"] != "GET" {
		t.Fatalf("properties %v", p)
	}
	if src, _ := p["$source"].(string); !strings.Contains(src, "openlens_test.go:") {
		t.Fatalf("source should be the caller's frame: %q", src)
	}
	same, panics := 0, 0
	for _, e := range errs {
		props := e["properties"].(map[string]any)
		if props["$message"] == "*errors.errorString: same" {
			same++
		}
		if props["$message"] == "panic: boom" {
			panics++
			if src, _ := props["$source"].(string); !strings.Contains(src, "openlens_test.go:") {
				t.Fatalf("a panic's source is where it panicked: %q", src)
			}
		}
	}
	if same >= 10 || panics != 1 {
		t.Fatalf("repeats rate-limited (%d), panic reported once (%d)", same, panics)
	}
}

// Somebody measured anonymously (#1236, D-331): the error names nobody, and
// keeps its route and release.
func TestTheErrorOfAnAnonymousPersonNamesNobody(t *testing.T) {
	var mu sync.Mutex
	errs := map[string]map[string]any{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var b struct{ Batch []map[string]any }
		_ = json.NewDecoder(r.Body).Decode(&b)
		mu.Lock()
		defer mu.Unlock()
		for _, e := range b.Batch {
			errs[e["properties"].(map[string]any)["http.route"].(string)] = e
		}
	}))
	defer srv.Close()
	ol, _ := New(Config{Host: srv.URL, Key: "pk_t", Release: "v7", FlushInterval: time.Minute})
	for route, session := range map[string]string{"/anonymous": "$anonymous", "/detailed": "s1"} {
		h := http.Header{}
		h.Set("X-OpenLens-Session", session)
		ctx := RequestContext(h)
		ctx.Route, ctx.DistinctID = route, "u7"
		ol.CaptureException(errors.New(route), ctx)
	}
	ol.Shutdown()
	mu.Lock()
	defer mu.Unlock()
	quiet, named := errs["/anonymous"], errs["/detailed"]
	if quiet["distinct_id"] != ServerID || quiet["session_id"] != nil || quiet["properties"].(map[string]any)["$release"] != "v7" {
		t.Fatalf("anonymous: %v", quiet)
	}
	if named["distinct_id"] != "u7" || named["session_id"] != "s1" {
		t.Fatalf("detailed: %v", named)
	}
}

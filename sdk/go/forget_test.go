package openlens

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"
)

// Erasing a person (D-300, D-301, D-320): the one call whose outcome the app
// must learn.

const eraseToken = "olt_s3cr3t"

type reply struct {
	status  int // 0: the server hangs up
	headers map[string]string
	body    string
}

var done = reply{status: 200, body: `{"done":true}`}

// forgetServer gives each answer in turn, the last one again and again.
type forgetServer struct {
	*httptest.Server
	mu   sync.Mutex
	seen []call
}

type call struct{ method, uri, auth, key string }

func (f *forgetServer) calls() []call {
	f.mu.Lock()
	defer f.mu.Unlock()
	return slices.Clone(f.seen)
}

func newForgetServer(t *testing.T, replies ...reply) *forgetServer {
	f := &forgetServer{}
	f.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		f.seen = append(f.seen, call{r.Method, r.RequestURI, r.Header.Get("authorization"), r.Header.Get("x-openlens-key")})
		answer := replies[min(len(f.seen), len(replies))-1]
		f.mu.Unlock()
		if answer.status == 0 {
			panic(http.ErrAbortHandler)
		}
		for name, value := range answer.headers {
			w.Header().Set(name, value)
		}
		w.WriteHeader(answer.status)
		_, _ = w.Write([]byte(answer.body))
	}))
	t.Cleanup(f.Close)
	return f
}

// forgetClient has a clock that goes forward by what it waits, at once.
func forgetClient(t *testing.T, cfg Config) (*Client, *[]time.Duration) {
	cfg.Key, cfg.Project = "pk_t", "shop"
	if cfg.EraseToken == "" {
		cfg.EraseToken = eraseToken
	}
	cfg.OnError = func(err error) { t.Errorf("the caller has the error, not OnError: %v", err) }
	c, err := New(cfg)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(c.Shutdown)
	clock, waits := time.Now(), []time.Duration{}
	c.now = func() time.Time { return clock }
	c.wait = func(_ context.Context, d time.Duration) error {
		waits = append(waits, d)
		clock = clock.Add(d)
		return nil
	}
	return c, &waits
}

func refusal(t *testing.T, err error) *ForgetError {
	t.Helper()
	var refused *ForgetError
	if !errors.As(err, &refused) {
		t.Fatalf("not a ForgetError: %v", err)
	}
	return refused
}

func TestForgetNamesThePersonInOneSegmentAndSendsTheEraseTokenOnly(t *testing.T) {
	srv := newForgetServer(t, done)
	c, _ := forgetClient(t, Config{Host: srv.URL + "/", Token: "olt_w", EraseToken: eraseToken + "\n"})
	odd := "a/b c?d#e&f=%+é!'()*:;,@$[]"
	for _, args := range [][2]string{{" " + odd + " ", ""}, {"u1", Withdraw}} {
		if err := c.Forget(context.Background(), args[0], args[1]); err != nil {
			t.Fatal(err)
		}
	}
	calls := srv.calls()
	uri := regexp.MustCompile(`^/api/projects/shop/people/([A-Za-z0-9_.~%-]+)/forget\?reason=leave$`).FindStringSubmatch(calls[0].uri)
	if uri == nil {
		t.Fatalf("the address: %s", calls[0].uri)
	}
	if who, err := url.PathUnescape(uri[1]); err != nil || who != odd {
		t.Errorf("the id, without the spaces around, as in an event: %q", who)
	}
	if got := calls[1].uri; got != "/api/projects/shop/people/u1/forget?reason=withdraw" {
		t.Errorf("the address: %s", got)
	}
	for _, r := range calls {
		if r.method != http.MethodDelete || r.auth != "Bearer "+eraseToken || r.key != "" {
			t.Errorf("%+v", r)
		}
	}
}

func TestForgetNamesThePersonAsTheEventsDo(t *testing.T) {
	srv := newForgetServer(t, done)
	c, _ := forgetClient(t, Config{Host: srv.URL})
	for _, who := range []string{"u\xff\xfe", "\u00a0\u0085u1\u2003\n"} {
		if err := c.Forget(context.Background(), who, Leave); err != nil {
			t.Fatal(err)
		}
	}
	calls := srv.calls()
	for i, sent := range []string{"u%EF%BF%BD%EF%BF%BD", "u1"} {
		if got := calls[i].uri; got != "/api/projects/shop/people/"+sent+"/forget?reason=leave" {
			t.Errorf("the address: %s", got)
		}
	}
}

func TestForgetSendsTheSameCallAgainUntilItIsDone(t *testing.T) {
	srv := newForgetServer(t,
		reply{status: 503, headers: map[string]string{"Retry-After": "60"}, body: "later"},
		reply{},
		reply{status: 429, headers: map[string]string{"Retry-After": "7"}},
		reply{status: 504}, done)
	c, waits := forgetClient(t, Config{Host: srv.URL})
	if err := c.Forget(context.Background(), "u1", Withdraw); err != nil {
		t.Fatal(err)
	}
	if calls := srv.calls(); len(calls) != 5 || len(slices.Compact(calls)) != 1 {
		t.Fatalf("not the same call 5 times: %+v", calls)
	}
	if w := *waits; w[0] != time.Minute || w[1] < time.Second || w[2] < 7*time.Second || w[3] < time.Second {
		t.Errorf("waited %v", w)
	}
}

func TestForgetNeverSaysThatItIsDoneWhenItIsNot(t *testing.T) {
	redirect := func(status int, to string) reply {
		return reply{status: status, headers: map[string]string{"Location": to}}
	}
	for _, c := range []struct {
		answer reply
		text   string
	}{
		{reply{status: 400}, "HTTP 400"},
		{reply{status: 401}, "HTTP 401"},
		{reply{status: 403}, "HTTP 403"},
		{reply{status: 404}, "HTTP 404"},
		{reply{status: 204}, "HTTP 204"},
		{reply{status: 200, body: "<html>Sign in</html>"}, "not as OpenLens does"},
		{reply{status: 200, body: `{"done":false}`}, "not as OpenLens does"},
		{reply{status: 200, body: "null"}, "not as OpenLens does"},
		{redirect(301, "https://new.example.com/ol/api/projects/shop/people/u%2F42/forget?reason=leave"), "a redirect to https://new.example.com/ol: "},
		{redirect(302, "https://sso.example.com/login/u%2F42"), "a redirect to https://sso.example.com: "},
		{redirect(307, "/login/u%2F42"), "a redirect to http://127.0.0.1:"},
	} {
		srv := newForgetServer(t, c.answer, done)
		ol, _ := forgetClient(t, Config{Host: srv.URL})
		e := refusal(t, ol.Forget(context.Background(), "u/42", Leave))
		if e.Status != c.answer.status || e.Retryable || !strings.Contains(e.Error(), c.text) {
			t.Errorf("%+v: %+v", c.answer, e)
		}
		if strings.Contains(e.Error(), "u/42") || strings.Contains(e.Error(), "u%2F42") {
			t.Errorf("the id is in %q", e)
		}
		if len(srv.calls()) != 1 {
			t.Errorf("%+v: asked %d times", c.answer, len(srv.calls()))
		}
	}
}

func TestForgetGivesUpInTheEnd(t *testing.T) {
	for _, answer := range []reply{
		{status: 503, headers: map[string]string{"Retry-After": "60"}},
		{status: 500},
		{},
	} {
		srv := newForgetServer(t, answer)
		c, waits := forgetClient(t, Config{Host: srv.URL})
		e := refusal(t, c.Forget(context.Background(), "u1", ""))
		if e.Status != answer.status || !e.Retryable || len(srv.calls()) < 2 {
			t.Errorf("%+v: %+v after %d calls", answer, e, len(srv.calls()))
		}
		var total time.Duration
		for _, d := range *waits {
			total += d
		}
		if total > forgetFor {
			t.Errorf("waited %v", *waits)
		}
	}
	// No use to wait for longer than that.
	srv := newForgetServer(t, reply{status: 503, headers: map[string]string{"Retry-After": "3600"}})
	c, waits := forgetClient(t, Config{Host: srv.URL})
	if e := refusal(t, c.Forget(context.Background(), "u1", "")); e.Status != 503 || len(*waits) != 0 {
		t.Errorf("%+v, waited %v", e, *waits)
	}
}

func TestForgetEndsWithItsContext(t *testing.T) {
	srv := newForgetServer(t, reply{status: 503, headers: map[string]string{"Retry-After": "60"}})
	c, _ := forgetClient(t, Config{Host: srv.URL})
	c.wait = wait // the real one
	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	e := refusal(t, c.Forget(ctx, "u1", ""))
	if !e.Retryable || !errors.Is(e, context.DeadlineExceeded) {
		t.Errorf("%+v", e)
	}
}

func TestForgetAsksNothingWithoutAPersonAReasonItKnowsOrItsToken(t *testing.T) {
	srv := newForgetServer(t, done)
	c, _ := forgetClient(t, Config{Host: srv.URL})
	refused := []*ForgetError{
		refusal(t, c.Forget(context.Background(), "", "")),
		refusal(t, c.Forget(context.Background(), " \n", Leave)),
		refusal(t, c.Forget(context.Background(), "u1", "bye")),
	}
	for _, token := range []string{" ", "olt_a\nolt_b", "olt_é"} {
		bare, _ := forgetClient(t, Config{Host: srv.URL, EraseToken: token, Token: "olt_w"})
		e := refusal(t, bare.Forget(context.Background(), "u1", ""))
		if !strings.Contains(e.Error(), "EraseToken") || strings.Contains(e.Error(), "olt_") {
			t.Errorf("%q", e)
		}
		refused = append(refused, e)
	}
	if slices.ContainsFunc(refused, func(e *ForgetError) bool { return e.Retryable || e.Status != 0 }) || len(srv.calls()) > 0 {
		t.Errorf("%v, %d calls", refused, len(srv.calls()))
	}
}

type failing struct{}

func (failing) RoundTrip(r *http.Request) (*http.Response, error) {
	return nil, fmt.Errorf("%s with %v", r.URL, r.Header)
}

func TestTheEraseTokenAndThePersonAreInNoText(t *testing.T) {
	c, _ := forgetClient(t, Config{Host: "https://lens.example.com", HTTPClient: &http.Client{Transport: failing{}}})
	e := refusal(t, c.Forget(context.Background(), "u42", ""))
	texts := []string{e.Error(), fmt.Sprintf("%+v %#v", e, e), fmt.Sprintf("%+v", c), fmt.Sprintf("%#v", c)}
	for _, text := range texts {
		if strings.Contains(text, eraseToken) || strings.Contains(text, "u42") {
			t.Errorf("in %s", text)
		}
	}
}

// Package openlens is the OpenLens server SDK for Go: a thin client over the
// HTTP API, with the standard library only.
//
// Events are queued and sent in batches from a background goroutine, which ends
// with the program: call Flush or Shutdown before main returns or os.Exit, even
// with FlushAt 1, or the last events are lost. Errors never reach the app: they
// go to Config.OnError. Only Forget returns its own.
//
//	ol, err := openlens.New(openlens.Config{Host: "https://lens.example.com", Key: "pk_...", Release: "v1.4.2"})
//	ol.Identify("42", openlens.Traits{Role: "owner", Account: "acme"})
//	ol.Capture("42", "invoice_sent", nil)
//	if ol.IsEnabled(ctx, "new-billing", "42", openlens.Traits{Role: "owner"}) { ... }
//	ol.Shutdown()
//
// Server errors: ol.CaptureException(err, openlens.RequestContext(r.Header))
// where an error is handled, and defer ol.CapturePanic() for panics.
package openlens

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"runtime/debug"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"unicode/utf8"
)

// Version of this SDK.
const Version = "0.1.0"

// ServerID is the distinct id of events that belong to no user (server errors).
const ServerID = "$server"

// SessionHeader is the header the browser SDK adds to its own requests: the session id.
const SessionHeader = "X-Openlens-Session"

// anonymous is what that header says when the browser SDK measures the person
// anonymously (D-331).
const anonymous = "$anonymous"

// maxSameError is the most errors with one message sent per minute.
const maxSameError = 5

const (
	// maxAway is how many events are kept while the server is away: past it,
	// the oldest go.
	maxAway = 5000
	// maxQueue and maxQueueBytes are what may wait at all, in a burst: a
	// bound on memory.
	maxQueue      = 50_000
	maxQueueBytes = 32_000_000
	// maxBatch and maxBody bound one request: the server takes 1,000 events
	// and 1 MiB.
	maxBatch = 500
	maxBody  = 900_000
	// forgetFor is how long Forget sends the same call again, and forgetAnswer
	// how long it waits for one answer: OpenLens answers within 2 minutes.
	forgetFor    = 5 * time.Minute
	forgetAnswer = 130 * time.Second
	// maxDepth is the deepest value the server stores: 1 for a text or a
	// number, and 1 more for each list or object around it.
	maxDepth = 10
	// maxProperties is the most bytes it stores of one event's properties.
	maxProperties = 64 << 10
)

var (
	// apart are the properties the server stores apart: they do not count in
	// that size.
	apart = map[string]bool{
		"$current_url": true, "$pathname": true, "$feature": true, "$role": true, "$account": true,
		"$plan": true, "$environment": true, "$release": true, "$flags": true,
	}
	// cutThere are the events whose long texts it cuts itself.
	cutThere = map[string]bool{
		"$feedback": true, "$mood": true, "$mood_shown": true, "$ai_outcome": true, "$search": true,
		"invite_sent": true, "invite_accepted": true,
	}
)

// commitVars are the variables hosts set to the deployed commit, in order of preference (#495).
var commitVars = []string{
	"SOURCE_COMMIT",
	"GITHUB_SHA",
	"VERCEL_GIT_COMMIT_SHA",
	"CF_PAGES_COMMIT_SHA",
	"RENDER_GIT_COMMIT",
	"HEROKU_SLUG_COMMIT",
}

var (
	fullSHA     = regexp.MustCompile(`^[0-9a-fA-F]{13,64}$`)
	traceparent = regexp.MustCompile(`^([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$`)
	traceID     = regexp.MustCompile(`^[0-9a-f]{32}$`)
	sessionID   = regexp.MustCompile(`^[A-Za-z0-9_-]{1,100}$`)
	selfFile    = func() string { _, f, _, _ := runtime.Caller(0); return f }()
)

// DetectRelease returns the release the host exposes: the deployed commit
// from getenv (shortened to 12 characters when it is a full hash), else the
// VCS revision Go stamped into the binary, else "".
func DetectRelease(getenv func(string) string) string {
	for _, name := range commitVars {
		if v := strings.TrimSpace(getenv(name)); v != "" {
			return shortRelease(v)
		}
	}
	if bi, ok := debug.ReadBuildInfo(); ok {
		for _, s := range bi.Settings {
			if s.Key == "vcs.revision" && s.Value != "" {
				return shortRelease(s.Value)
			}
		}
	}
	return ""
}

func shortRelease(v string) string {
	if fullSHA.MatchString(v) {
		return strings.ToLower(v[:12])
	}
	if len(v) > 200 {
		return v[:200]
	}
	return v
}

// Config holds the client settings. Host and Key are required.
type Config struct {
	Host string
	Key  string
	// Release default: the commit the host exposes (SOURCE_COMMIT,
	// GITHUB_SHA, ...), else the binary's VCS revision.
	Release       string
	Environment   string        // default: $OPENLENS_ENVIRONMENT, else "production"
	FlushAt       int           // default 50 events
	FlushInterval time.Duration // default 5 s
	Timeout       time.Duration // default: HTTPClient.Timeout, else 5 s
	// OnError is told what goes wrong. Without it only one error is said, with
	// log.Print: something else than OpenLens answers at Host.
	OnError    func(error)
	HTTPClient *http.Client
	// Token is an API token with the write scope on Project, for
	// Subscription only (#1102): a secret, unlike Key.
	Token string
	// EraseToken is an API token with the erase scope on Project, for Forget
	// only: a secret, too.
	EraseToken string
	// Project is the project's id, for Subscription and Forget. Default "default".
	Project string
}

// Traits are what OpenLens slices every KPI by.
type Traits struct {
	Role    string
	Account string
	Plan    string
	// CreatedAt is when the account was created: its signup (Identify
	// only, #707). The zero time sends nothing.
	CreatedAt time.Time
	// Seats the account pays (Identify only, #1103). 0 sends nothing.
	Seats int
	// DisplayName is the name that the pages show beside the id (Identify
	// only): never an email address. Empty sends nothing.
	DisplayName string
	// ClearDisplayName takes the stored name away (Identify only).
	ClearDisplayName bool
	// Properties feed flag rules (IsEnabled only, never stored).
	Properties map[string]string
}

type event struct {
	Event      string                     `json:"event"`
	DistinctID string                     `json:"distinct_id"`
	UUID       string                     `json:"uuid"`
	Timestamp  string                     `json:"timestamp"`
	Properties map[string]json.RawMessage `json:"properties"`
	SessionID  string                     `json:"session_id,omitempty"`
}

// Client sends events and checks flags. It is safe for concurrent use.
type Client struct {
	cfg  Config
	host string
	http *http.Client
	// direct is http without redirects, for what is sent: of a POST, a
	// redirect makes a GET without the events, which any page answers. Nor
	// does a token go to another host than the one given.
	direct *http.Client
	// token and eraseToken give Config.Token and Config.EraseToken: functions,
	// which no format prints.
	token, eraseToken func() string
	// now and wait are the clock of Forget.
	now  func() time.Time
	wait func(context.Context, time.Duration) error
	stop chan struct{}
	done chan struct{}
	// wake tells the background goroutine that the queue is full enough.
	wake chan struct{}
	once sync.Once
	// sending is held while a request is sent: one at a time.
	sending sync.Mutex
	// reporting is above 0 while OnError is told about a request.
	reporting atomic.Int32

	mu    sync.Mutex // the fields below
	queue [][]byte   // each event as JSON
	bytes int        // in the queue
	// dropped by the full queue since the last report
	dropped int
	// failing: the last request failed and its events are queued again. The
	// goroutine tries again at its interval, a full queue does not wake it.
	failing bool
	// misled is what OnError was told of an answer that is not OpenLens's: a
	// mistake of the settings is said once, until OpenLens answers.
	misled string
	// deadline is when Shutdown stops starting requests; zero: never.
	deadline time.Time
	// ended: Shutdown is over, only Flush sends.
	ended bool
	// errors sent per message in the current minute
	seenMinute int64
	seenErrors map[string]int
}

// New starts a client. It fails only when Host or Key is missing.
func New(cfg Config) (*Client, error) {
	if cfg.Host == "" || cfg.Key == "" {
		return nil, errors.New("openlens: Host and Key are required")
	}
	if cfg.Release == "" {
		// An explicit release wins; else what the host exposes (#495).
		cfg.Release = DetectRelease(os.Getenv)
	}
	if cfg.Environment == "" {
		cfg.Environment = os.Getenv("OPENLENS_ENVIRONMENT")
	}
	if cfg.Environment == "" {
		cfg.Environment = "production"
	}
	if cfg.FlushAt <= 0 {
		cfg.FlushAt = 50
	}
	if cfg.FlushInterval <= 0 {
		cfg.FlushInterval = 5 * time.Second
	}
	hc := cfg.HTTPClient
	if cfg.Timeout <= 0 && hc != nil {
		cfg.Timeout = hc.Timeout
	}
	if cfg.Timeout <= 0 {
		cfg.Timeout = 5 * time.Second
	}
	onError := cfg.OnError
	cfg.OnError = func(err error) {
		// Often called from the background goroutine, where a panic of the
		// app's own handler would end the program.
		defer func() { _ = recover() }()
		var other misled
		if onError != nil {
			onError(err)
		} else if errors.As(err, &other) {
			// The one error that is not silent without a handler: no event
			// arrives until Host changes, and nobody would know (D-319).
			log.Print(err)
		}
	}
	if hc == nil {
		hc = &http.Client{Timeout: cfg.Timeout}
	}
	direct := *hc
	direct.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }
	c := &Client{
		cfg: cfg, host: strings.TrimRight(cfg.Host, "/"), http: hc, direct: &direct,
		stop: make(chan struct{}), done: make(chan struct{}), wake: make(chan struct{}, 1),
	}
	token, eraseToken := strings.TrimSpace(cfg.Token), strings.TrimSpace(cfg.EraseToken)
	c.token, c.cfg.Token = func() string { return token }, ""
	c.eraseToken, c.cfg.EraseToken = func() string { return eraseToken }, ""
	c.now, c.wait = time.Now, wait
	go c.loop()
	return c, nil
}

func now() string { return time.Now().UTC().Format("2006-01-02T15:04:05.000Z") }

func newUUID() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	b[6] = b[6]&0x0f | 0x40
	b[8] = b[8]&0x3f | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:16])
}

// Capture records an event for a user.
func (c *Client) Capture(distinctID, name string, properties map[string]any) {
	c.push(distinctID, name, properties, "")
}

func (c *Client) push(distinctID, name string, properties map[string]any, session string) {
	if distinctID == "" || name == "" {
		return
	}
	own := map[string]any{"$lib": "go", "$environment": c.cfg.Environment}
	if c.cfg.Release != "" {
		own["$release"] = c.cfg.Release
	}
	// Written now: the app may change its maps before they are sent.
	props := map[string]json.RawMessage{}
	for _, given := range []map[string]any{own, properties} {
		for k, v := range given {
			b, err := encode(v)
			if err != nil {
				c.cfg.OnError(fmt.Errorf("openlens: property %q of %q left out: it cannot be written as JSON, or nests too deep", k, name))
				continue
			}
			props[k] = b
		}
	}
	line, err := marshal(event{Event: name, DistinctID: distinctID, UUID: newUUID(), Timestamp: now(), Properties: props, SessionID: session})
	if err != nil {
		c.cfg.OnError(err)
		return
	}
	if !fits(name, line, props) {
		c.cfg.OnError(fmt.Errorf("openlens: event %q dropped: its properties pass 64 KB", name))
		return
	}
	// Not for an OnError that captures: it would go on for ever.
	asked := c.reporting.Load() > 0
	c.mu.Lock()
	c.queue = append(c.queue, line)
	c.bytes += len(line)
	c.bound()
	full := len(c.queue) >= c.cfg.FlushAt && !c.failing
	ended := c.ended
	c.mu.Unlock()
	switch {
	case asked:
	case ended:
		c.report(fmt.Errorf("openlens: event %q captured after Shutdown: it waits for a Flush", name))
	case full:
		select {
		case c.wake <- struct{}{}:
		default: // already awake
		}
	}
}

// marshal is json.Marshal without its escapes for HTML: the server counts the
// bytes of the text itself.
func marshal(v any) ([]byte, error) {
	var b bytes.Buffer
	enc := json.NewEncoder(&b)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return bytes.TrimSuffix(b.Bytes(), []byte("\n")), nil
}

// encode writes a value of the app as JSON that the server reads and stores. A
// MarshalJSON that panics is an error, and so are a number that no float holds
// and what nests deeper than maxDepth.
func encode(v any) (b []byte, err error) {
	defer func() {
		if r := recover(); r != nil {
			b, err = nil, errors.New("openlens: MarshalJSON panicked")
		}
	}()
	if b, err = marshal(v); err != nil {
		return nil, err
	}
	depth, surrogates, err := inspect(b)
	if err != nil {
		return nil, err
	}
	if depth > maxDepth {
		return nil, errors.New("openlens: value nests too deep")
	}
	if surrogates || !utf8.Valid(b) {
		// JSON that the app wrote itself (json.RawMessage, a MarshalJSON):
		// only its syntax was checked, and half of a character would make
		// the server refuse the whole body. Read and written again, it is
		// replaced.
		dec := json.NewDecoder(bytes.NewReader(b))
		dec.UseNumber()
		var again any
		if err = dec.Decode(&again); err != nil {
			return nil, err
		}
		return marshal(again)
	}
	return b, nil
}

// inspect reads the JSON that marshal wrote: how deep it nests, as the server
// counts, and whether half of a character is written as an escape in it. An
// error for a number out of the range of a float.
func inspect(b []byte) (depth int, surrogates bool, err error) {
	depth = 1
	at := 1
	for i := 0; i < len(b); i++ {
		switch ch := b[i]; ch {
		case '"':
			for i++; b[i] != '"'; i++ {
				if b[i] != '\\' {
					continue
				}
				i++
				if b[i] == 'u' && b[i+1]|0x20 == 'd' && b[i+2] >= '8' {
					surrogates = true
				}
			}
		case '{', '[':
			at++
			if b[i+1] != ch+2 { // an empty one holds nothing deeper
				depth = max(depth, at)
			}
		case '}', ']':
			at--
		case '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9':
			from := i
			for i+1 < len(b) && strings.IndexByte("0123456789.eE+-", b[i+1]) >= 0 {
				i++
			}
			if n := b[from : i+1]; len(n) > 300 || bytes.ContainsAny(n, "eE") {
				if _, err := strconv.ParseFloat(string(n), 64); err != nil {
					return 0, false, err
				}
			}
		}
	}
	return depth, surrogates, nil
}

// fits tells whether the server would store an event of this size.
func fits(name string, line []byte, props map[string]json.RawMessage) bool {
	if len(line) <= maxProperties || cutThere[name] {
		return true
	}
	size := 1 // two braces, and one comma less than properties
	for k, v := range props {
		if apart[k] && v[0] != '{' && v[0] != '[' && v[0] != 'n' {
			continue
		}
		key, _ := marshal(k)
		size += len(key) + len(v) + 2
	}
	return size <= maxProperties
}

// bound keeps the latest events. Called with mu held.
func (c *Client) bound() {
	most := maxQueue
	if c.failing {
		most = maxAway
	}
	n, size := 0, c.bytes
	for len(c.queue)-n > most || size > maxQueueBytes {
		size -= len(c.queue[n])
		n++
	}
	c.cut(n)
	c.dropped += n
}

// cut removes the first n events of the queue. Called with mu held.
func (c *Client) cut(n int) {
	for i, line := range c.queue[:n] {
		c.bytes -= len(line)
		c.queue[i] = nil // the array may live on: not what it held
	}
	if c.queue = c.queue[n:]; len(c.queue) == 0 {
		c.queue = nil
	}
}

// Feature marks a use of a feature (a task start).
func (c *Client) Feature(distinctID, key string, properties map[string]any) {
	p := map[string]any{}
	for k, v := range properties {
		p[k] = v
	}
	p["$feature"] = key
	c.Capture(distinctID, "$feature", p)
}

// AIAnswer names one answer of an AI feature, never its content.
type AIAnswer struct {
	PromptVersion string
	Model         string
	ID            string // your own id of the answer: its outcomes count once
	SessionID     string // see RequestContext
}

// AIOutcome records what became of one answer of an AI feature: shown,
// accepted, edited, rejected, retried or abandoned.
func (c *Client) AIOutcome(distinctID, feature, outcome string, a AIAnswer) {
	p := map[string]any{"$about": feature, "$outcome": outcome}
	for k, v := range map[string]string{"$prompt_version": a.PromptVersion, "$model": a.Model, "$interaction": a.ID} {
		if v != "" {
			p[k] = v
		}
	}
	session := ""
	if sessionID.MatchString(a.SessionID) {
		session = a.SessionID
	}
	c.push(distinctID, "$ai_outcome", p, session)
}

// Identify sets the user's role (and account, plan).
func (c *Client) Identify(distinctID string, t Traits) {
	p := map[string]any{}
	if t.Role != "" {
		p["$role"] = t.Role
	}
	if t.Account != "" {
		p["$account"] = t.Account
	}
	if t.Plan != "" {
		p["$plan"] = t.Plan
	}
	if !t.CreatedAt.IsZero() {
		p["$created_at"] = t.CreatedAt.UTC().Format(time.RFC3339)
	}
	if t.Seats > 0 {
		p["$seats"] = t.Seats
	}
	if t.DisplayName != "" || t.ClearDisplayName {
		p["$display_name"] = t.DisplayName
		if t.ClearDisplayName {
			p["$display_name"] = ""
		}
	}
	c.Capture(distinctID, "$identify", p)
}

// IsEnabled reports whether a flag is on for this user; false on any error.
func (c *Client) IsEnabled(ctx context.Context, flag, distinctID string, t Traits) bool {
	q := url.Values{"key": {c.cfg.Key}, "distinct_id": {distinctID}}
	if t.Role != "" {
		q.Set("role", t.Role)
	}
	if t.Account != "" {
		q.Set("account", t.Account)
	}
	if t.Plan != "" {
		q.Set("plan", t.Plan)
	}
	n := 0
	for k, v := range t.Properties {
		if v == "" || n >= 20 {
			continue
		}
		q.Set("p."+strings.ToLower(k), v)
		n++
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.host+"/flags?"+q.Encode(), nil)
	if err != nil {
		c.cfg.OnError(withoutQuery(err))
		return false
	}
	resp, err := c.http.Do(req)
	if err != nil {
		c.cfg.OnError(withoutQuery(err))
		return false
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 300 {
		c.cfg.OnError(fmt.Errorf("openlens: flags returned %d", resp.StatusCode))
		return false
	}
	var body struct {
		Flags []string `json:"flags"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&body); err != nil {
		c.cfg.OnError(err)
		return false
	}
	for _, f := range body.Flags {
		if f == flag {
			return true
		}
	}
	return false
}

// withoutQuery is err without the query of the URL it quotes: that of a flags
// request names the user.
func withoutQuery(err error) error {
	var ue *url.Error
	if !errors.As(err, &ue) {
		return err
	}
	u, _, _ := strings.Cut(ue.URL, "?")
	return &url.Error{Op: ue.Op, URL: u, Err: ue.Err}
}

// CheckInOptions describe one run of a job; every field is optional.
type CheckInOptions struct {
	// Status is "ok" (default) or "error".
	Status string
	// Duration is how long the run took (0: not given).
	Duration time.Duration
	// ExpectEvery is the time between runs, instead of the schedule
	// OpenLens learns (0: not given; 10 s to 31 days).
	ExpectEvery time.Duration
}

// CheckIn reports a run of a cron or background job (#609), so OpenLens
// alerts when the job does not run, fails or gets slower. Call it at the
// end of the job. It is sent at once (not queued) and returns false on any
// error; it never panics.
//
//	ol.CheckIn(ctx, "nightly-export", openlens.CheckInOptions{Duration: time.Since(start)})
func (c *Client) CheckIn(ctx context.Context, slug string, o CheckInOptions) bool {
	q := url.Values{}
	if o.Status != "" {
		q.Set("status", o.Status)
	}
	if o.Duration > 0 {
		q.Set("ms", fmt.Sprint(o.Duration.Milliseconds()))
	}
	if o.ExpectEvery > 0 {
		q.Set("expectEvery", fmt.Sprint(int64(o.ExpectEvery.Seconds())))
	}
	u := c.host + "/check-in/" + url.PathEscape(slug)
	if len(q) > 0 {
		u += "?" + q.Encode()
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, u, nil)
	if err != nil {
		c.cfg.OnError(err)
		return false
	}
	req.Header.Set("x-openlens-key", c.cfg.Key)
	resp, err := c.direct.Do(req)
	if err != nil {
		c.cfg.OnError(err)
		return false
	}
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 1<<20))
	resp.Body.Close()
	if resp.StatusCode >= 300 {
		c.cfg.OnError(fmt.Errorf("openlens: check-in returned %d", resp.StatusCode))
		return false
	}
	return true
}

// SubscriptionChange is what a subscription became (#1102). It has no field
// for a card or a billing address: never put one in a text.
type SubscriptionChange struct {
	Account      string `json:"account"`                // as Identify names it
	Subscription string `json:"subscription,omitempty"` // default: the account
	Plan         string `json:"plan,omitempty"`
	// Amount is what one Interval costs, seats included, in units of the
	// currency (49.9, not 4990).
	Amount   float64    `json:"amount"`
	Currency string     `json:"currency"`           // ISO 4217 code
	Interval string     `json:"interval,omitempty"` // "month" (default), "quarter" or "year"
	Status   string     `json:"status"`             // "trialing", "active", "past_due", "paused" or "canceled"
	Seats    int        `json:"seats,omitempty"`
	At       *time.Time `json:"at,omitempty"` // default: now
}

// Subscription records what a subscription became: call it from your billing
// webhooks. It is sent at once with Config.Token, never with the public key,
// and returns false on any error; it never panics.
func (c *Client) Subscription(ctx context.Context, s SubscriptionChange) bool {
	if !isToken(c.token()) {
		c.cfg.OnError(errors.New("openlens: Subscription needs Config.Token: an API token with the write scope"))
		return false
	}
	project := c.cfg.Project
	if project == "" {
		project = "default"
	}
	body, err := json.Marshal(struct {
		SubscriptionChange
		Environment string `json:"environment"`
	}{s, c.cfg.Environment})
	if err != nil {
		c.cfg.OnError(err)
		return false
	}
	u := c.host + "/api/projects/" + url.PathEscape(project) + "/subscriptions"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, u, bytes.NewReader(body))
	if err != nil {
		c.cfg.OnError(err)
		return false
	}
	req.Header.Set("content-type", "application/json")
	req.Header.Set("authorization", "Bearer "+c.token())
	resp, err := c.direct.Do(req)
	if err != nil {
		c.cfg.OnError(err)
		return false
	}
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 1<<20))
	resp.Body.Close()
	if resp.StatusCode >= 300 {
		c.cfg.OnError(fmt.Errorf("openlens: subscription returned %d", resp.StatusCode))
		return false
	}
	return true
}

// The reasons of Forget.
const (
	// Leave: the person closes their account. Nothing about this id is ever
	// kept again.
	Leave = "leave"
	// Withdraw: the person takes back the detailed measurement, and may accept
	// again later. Change the mode in the browser first.
	Withdraw = "withdraw"
)

// ForgetError is what Forget returns: OpenLens did not say that the person is
// erased. Its text has neither the person's id nor the token.
type ForgetError struct {
	Status    int  // OpenLens's answer; 0 without one
	Retryable bool // the same call may work later
	text      string
	ended     error // of the context, when it ended first
}

func (e *ForgetError) Error() string { return "openlens: Forget " + e.text }

// Unwrap gives the error of the context that ended the call, if one did.
func (e *ForgetError) Unwrap() error { return e.ended }

// Forget erases a person: what they did, their profile, their recordings, and
// the rest of the list in docs/privacy.md (D-300, D-301). What your team wrote
// about them, such as a ticket, stays.
// The reason is Leave, also when it is "", or Withdraw.
//
// Its error is the caller's, never OnError's: nil only once OpenLens says that
// it is done, else a *ForgetError. It sends the same call again for up to 5
// minutes, or until ctx ends, so call it from a job that can run again, not
// from a request.
func (c *Client) Forget(ctx context.Context, who, reason string) error {
	who = strings.TrimSpace(string([]rune(who))) // as the id of an event is, also with bytes that are no text
	if who == "" {
		return &ForgetError{text: "needs the id of a person"}
	}
	if reason == "" {
		reason = Leave
	}
	if reason != Leave && reason != Withdraw {
		return &ForgetError{text: "takes the reason Leave or Withdraw"}
	}
	if !isToken(c.eraseToken()) {
		return &ForgetError{text: "needs Config.EraseToken: an API token with the erase scope"}
	}
	project := c.cfg.Project
	if project == "" {
		project = "default"
	}
	path := "/api/projects/" + segment(project) + "/people/" + segment(who) + "/forget"
	end := c.now().Add(forgetFor)
	for pause := time.Second; ; pause = min(2*pause, time.Minute) {
		left := max(time.Second, end.Sub(c.now()))
		failed, after := c.tryForget(ctx, path, reason, min(left, forgetAnswer))
		if failed == nil {
			return nil
		}
		again := max(pause, after)
		if !failed.Retryable || !c.now().Add(again).Before(end) {
			return failed
		}
		if err := c.wait(ctx, again); err != nil {
			failed.ended = err
			return failed
		}
	}
}

// isToken says whether a header can carry this text as a token.
func isToken(text string) bool {
	return text != "" && !strings.ContainsFunc(text, func(r rune) bool { return r < '!' || r > '~' })
}

// wait returns after d, or when ctx ends, with its error.
func wait(ctx context.Context, d time.Duration) error {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-t.C:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

// tryForget sends one call of Forget: why it is not done, and how long the
// server asks to wait. The error of the HTTP client is never shown: its text
// has the address, and so the person's id.
func (c *Client) tryForget(ctx context.Context, path, reason string, timeout time.Duration) (*ForgetError, time.Duration) {
	// The HTTPClient of the app may give up sooner than OpenLens answers.
	hc := *c.direct
	hc.Timeout = 0
	limited, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	req, err := http.NewRequestWithContext(limited, http.MethodDelete, c.host+path+"?reason="+reason, nil)
	if err != nil {
		return &ForgetError{text: "needs a Host that is an address"}, 0
	}
	req.Header.Set("authorization", "Bearer "+c.eraseToken())
	resp, err := hc.Do(req)
	var said []byte
	if err == nil {
		said, err = io.ReadAll(io.LimitReader(resp.Body, 1<<20))
		resp.Body.Close()
	}
	if err != nil {
		return &ForgetError{Retryable: true, text: "got no answer: " + why(err), ended: ctx.Err()}, 0
	}
	status := resp.StatusCode
	switch {
	case status >= 300 && status < 400:
		return &ForgetError{Status: status, text: fmt.Sprintf("answered HTTP %d, a redirect%s: Host must be the final address of OpenLens", status, leadsTo(resp, path))}, 0
	case status != http.StatusOK:
		var after time.Duration
		if s, err := strconv.ParseUint(resp.Header.Get("retry-after"), 10, 20); err == nil {
			after = time.Duration(s) * time.Second
		}
		return &ForgetError{Status: status, Retryable: status == http.StatusTooManyRequests || status >= 500, text: fmt.Sprintf("answered HTTP %d", status)}, after
	}
	var answer struct {
		Done bool `json:"done"`
	}
	if json.Unmarshal(said, &answer) != nil || !answer.Done {
		return &ForgetError{Status: status, text: "answered HTTP 200, but not as OpenLens does: check Host and the proxy in front of it"}, 0
	}
	return nil, 0
}

// why says in a few words, without an address, what kept a request from its
// answer.
func why(err error) string {
	var sys *os.SyscallError
	if errors.As(err, &sys) {
		return sys.Error()
	}
	if errors.Is(err, context.DeadlineExceeded) {
		return "it took too long"
	}
	if errors.Is(err, context.Canceled) {
		return "the context was cancelled"
	}
	for inner := err; inner != nil; inner = errors.Unwrap(inner) {
		err = inner
	}
	return fmt.Sprintf("%T", err)
}

// segment is one segment of a path, with every reserved character encoded.
func segment(text string) string {
	return strings.ReplaceAll(url.QueryEscape(text), "+", "%20")
}

// ErrorContext describes where a server error happened; every field is optional.
type ErrorContext struct {
	DistinctID string // default ServerID
	SessionID  string // the browser's x-openlens-session header, see RequestContext
	TraceID    string // the incoming traceparent's trace id, see RequestContext
	Anonymous  bool   // measured anonymously, see RequestContext: DistinctID is not sent
	Route      string // the route template (/api/entries/{id}), never the raw URL
	Method     string
	Properties map[string]any
}

// RequestContext reads the trace id of the incoming W3C traceparent (read,
// never written) and the session the browser SDK sent in x-openlens-session,
// or that it measures the person anonymously.
func RequestContext(h http.Header) ErrorContext {
	var ctx ErrorContext
	if m := traceparent.FindStringSubmatch(strings.TrimSpace(h.Get("traceparent"))); m != nil &&
		m[1] != "ff" && strings.Trim(m[2], "0") != "" && strings.Trim(m[3], "0") != "" {
		ctx.TraceID = m[2]
	}
	sid := strings.TrimSpace(h.Get(SessionHeader))
	if sessionID.MatchString(sid) {
		ctx.SessionID = sid
	}
	ctx.Anonymous = sid == anonymous
	return ctx
}

// CaptureException reports a server error. It is sent as $error with
// $kind "server", so it is grouped and compared per release like
// a browser error. The stack is the caller's. It never panics.
func (c *Client) CaptureException(err error, ctx ErrorContext) {
	if err == nil {
		return
	}
	c.captureError(fmt.Sprintf("%T", err), err.Error(), 3, ctx)
}

// CapturePanic reports a panic, sends it at once and panics again with the
// same value, so the program fails as it would have. Defer it directly:
//
//	defer ol.CapturePanic()
func (c *Client) CapturePanic() {
	v := recover()
	if v == nil {
		return
	}
	if err, ok := v.(error); ok {
		c.captureError(fmt.Sprintf("%T", err), err.Error(), 3, ErrorContext{})
	} else {
		c.captureError("panic", fmt.Sprint(v), 3, ErrorContext{})
	}
	c.Flush()
	panic(v)
}

func (c *Client) captureError(typ, msg string, skip int, ctx ErrorContext) {
	defer func() {
		if r := recover(); r != nil {
			c.cfg.OnError(fmt.Errorf("openlens: capture error: %v", r))
		}
	}()
	message := truncate(typ+": "+msg, 500)
	if !c.allowError(message) {
		return
	}
	props := map[string]any{}
	for k, v := range ctx.Properties {
		props[k] = v
	}
	props["$kind"] = "server"
	props["$message"] = message
	stack, source := callerStack(skip)
	if stack != "" {
		props["$stack"] = stack
	}
	if source != "" {
		props["$source"] = source
	}
	// OpenTelemetry semantic-convention names next to OpenLens's own.
	props["exception.type"] = truncate(typ, 200)
	if ctx.Route != "" {
		props["http.route"] = truncate(ctx.Route, 300)
	}
	if ctx.Method != "" {
		props["http.request.method"] = truncate(strings.ToUpper(ctx.Method), 10)
	}
	if traceID.MatchString(ctx.TraceID) && strings.Trim(ctx.TraceID, "0") != "" {
		props["trace_id"] = ctx.TraceID
	}
	session := ""
	if sessionID.MatchString(ctx.SessionID) {
		session = ctx.SessionID
	}
	distinct := ctx.DistinctID
	if distinct == "" || ctx.Anonymous {
		distinct = ServerID
	}
	c.push(distinct, "$error", props, session)
}

// allowError lets at most maxSameError errors of one message per minute through.
func (c *Client) allowError(message string) bool {
	minute := time.Now().Unix() / 60
	c.mu.Lock()
	defer c.mu.Unlock()
	if minute != c.seenMinute || c.seenErrors == nil {
		c.seenMinute = minute
		c.seenErrors = map[string]int{}
	}
	n, seen := c.seenErrors[message]
	n++
	if len(c.seenErrors) < 1000 || seen {
		c.seenErrors[message] = n
	}
	return n <= maxSameError
}

// callerStack formats the stack from skip frames above its caller (at most
// 50 frames, 4000 bytes) and the first frame of the app's own code as
// file:line:0, outside this SDK, the standard library and the module cache.
func callerStack(skip int) (string, string) {
	pcs := make([]uintptr, 50)
	n := runtime.Callers(skip+1, pcs)
	frames := runtime.CallersFrames(pcs[:n])
	goroot := runtime.GOROOT()
	var b strings.Builder
	source := ""
	for {
		f, more := frames.Next()
		if f.Function != "" {
			fmt.Fprintf(&b, "%s\n\t%s:%d\n", f.Function, f.File, f.Line)
			if source == "" && isAppFrame(f, goroot) {
				source = fmt.Sprintf("%s:%d:0", f.File, f.Line)
			}
		}
		if !more {
			break
		}
	}
	return truncate(b.String(), 4000), source
}

func isAppFrame(f runtime.Frame, goroot string) bool {
	switch {
	case f.File == "" || f.File == selfFile || strings.HasPrefix(f.Function, "runtime."):
		return false
	case strings.Contains(f.File, "/pkg/mod/") || strings.Contains(f.File, "@v"):
		return false
	case goroot != "" && strings.HasPrefix(f.File, filepath.ToSlash(goroot)+"/src/"):
		return false
	case !filepath.IsAbs(f.File):
		// -trimpath: the standard library's first path element has no dot.
		first, _, _ := strings.Cut(f.File, "/")
		return strings.Contains(first, ".")
	}
	return true
}

func truncate(s string, n int) string {
	if len(s) <= n {
		return s
	}
	return strings.ToValidUTF8(s[:n], "")
}

// Flush sends queued events now, once the request being sent has ended. It
// does nothing while OnError is told about a request.
func (c *Client) Flush() {
	if c.reporting.Load() > 0 {
		return // OnError may be the caller: it would wait for itself
	}
	c.report(c.send()...)
}

// send sends the events queued now, in as many requests as they need. When the
// server is away (no answer, 429, 5xx, or something else answers in its place)
// they are queued again, with the same UUIDs, so none counts twice; what it
// refuses is dropped. It returns what to tell OnError once nothing is held
// here: OnError may call Shutdown.
func (c *Client) send() (told []error) {
	c.sending.Lock()
	defer c.sending.Unlock()
	c.mu.Lock()
	left := len(c.queue)
	c.mu.Unlock()
	for left > 0 {
		lines := c.take(min(left, maxBatch))
		if len(lines) == 0 {
			break
		}
		left -= len(lines)
		away, err := c.post(lines)
		var other misled
		c.mu.Lock()
		c.failing = away
		if errors.As(err, &other) {
			if c.misled == other.Error() {
				err = nil // said already
			}
			c.misled = other.Error()
		} else if !away {
			c.misled = ""
		}
		if away {
			for _, line := range lines {
				c.bytes += len(line)
			}
			c.queue = append(lines, c.queue...)
			c.bound()
		}
		c.mu.Unlock()
		if err != nil {
			told = append(told, err)
		}
		if away {
			break
		}
	}
	c.mu.Lock()
	dropped := c.dropped
	c.dropped = 0
	c.mu.Unlock()
	if dropped > 0 {
		told = append(told, fmt.Errorf("openlens: %d events dropped, the oldest of a full queue", dropped))
	}
	return told
}

// take removes from the queue the events of one request, most at most; none
// once Shutdown has run out of time.
func (c *Client) take(most int) [][]byte {
	c.mu.Lock()
	defer c.mu.Unlock()
	if !c.deadline.IsZero() && time.Now().After(c.deadline) {
		return nil
	}
	n, size := 0, 0
	for n < len(c.queue) && n < most {
		size += len(c.queue[n]) + 1
		if n > 0 && size > maxBody {
			break
		}
		n++
	}
	lines := append([][]byte(nil), c.queue[:n]...)
	c.cut(n)
	return lines
}

// misled is the error of an answer that is not OpenLens's.
type misled string

func (m misled) Error() string { return "openlens: /capture " + string(m) }

// leadsTo is " to <address>" for a redirect of path: the one to give as Host
// when it leads to the same path, else the site alone. Never its query, nor
// another path: they may name someone.
func leadsTo(resp *http.Response, path string) string {
	to, err := resp.Location()
	if err != nil || to.Host == "" {
		return ""
	}
	base, same := strings.CutSuffix(to.EscapedPath(), path)
	if !same {
		base = ""
	}
	return " to " + to.Scheme + "://" + to.Host + base
}

// post sends one batch; away: the server may take it later.
func (c *Client) post(lines [][]byte) (away bool, err error) {
	var body bytes.Buffer
	body.WriteString(`{"sent_at":"` + now() + `","batch":[`)
	body.Write(bytes.Join(lines, []byte(",")))
	body.WriteString(`]}`)
	// The app's own HTTPClient may have no timeout.
	ctx, cancel := context.WithTimeout(context.Background(), c.cfg.Timeout)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.host+"/capture", &body)
	if err != nil {
		return true, err
	}
	req.Header.Set("content-type", "application/json")
	req.Header.Set("x-openlens-key", c.cfg.Key)
	resp, err := c.direct.Do(req)
	if err != nil {
		return true, err
	}
	defer resp.Body.Close()
	answer, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	status := resp.StatusCode
	switch {
	case status >= 400:
		away = status == http.StatusTooManyRequests || status >= 500
		return away, fmt.Errorf("openlens: capture returned %d", status)
	case status >= 300:
		return true, misled(fmt.Sprintf("answered HTTP %d, a redirect%s: Host must be the final address of OpenLens", status, leadsTo(resp, "/capture")))
	case err != nil:
		return true, err
	}
	// Rejected: what the server took but could not store, a name or an id too
	// long. Accepted is there in each of its answers.
	var taken struct {
		Accepted *int              `json:"accepted"`
		Rejected []json.RawMessage `json:"rejected"`
	}
	if json.Unmarshal(answer, &taken) != nil || taken.Accepted == nil {
		return true, misled(fmt.Sprintf("answered HTTP %d, but not as OpenLens does: check Host and the proxy in front of it", status))
	}
	if n := len(taken.Rejected); n > 0 {
		return false, fmt.Errorf("openlens: %d events refused by the server", n)
	}
	return false, nil
}

// report tells OnError about requests, or about an event that none will send.
func (c *Client) report(errs ...error) {
	if len(errs) == 0 {
		return
	}
	c.reporting.Add(1)
	defer c.reporting.Add(-1)
	for _, err := range errs {
		c.cfg.OnError(err)
	}
}

// Shutdown sends what is left and stops the background goroutine: call it
// before the program ends. It gives up after about two timeouts, and reports
// the events it could not send. An event captured later waits for a Flush.
func (c *Client) Shutdown() {
	var told []error
	first := false
	c.once.Do(func() {
		first = true
		c.mu.Lock()
		c.deadline = time.Now().Add(c.cfg.Timeout)
		c.mu.Unlock()
		close(c.stop)
		select {
		case <-c.done:
			told = c.send()
		case <-time.After(2 * c.cfg.Timeout):
			// OnError does not return, or it is what called Shutdown.
		}
		c.mu.Lock()
		c.deadline, c.ended = time.Time{}, true
		c.mu.Unlock()
	})
	// After Do: OnError may call Shutdown, which would wait here for itself.
	c.report(told...)
	if !first {
		return
	}
	c.mu.Lock()
	unsent := 0
	// A server that is away was reported by this last try.
	if !c.failing || c.misled != "" {
		unsent = len(c.queue)
	}
	c.mu.Unlock()
	if unsent > 0 {
		c.report(fmt.Errorf("openlens: %d events not sent before the shutdown", unsent))
	}
}

func (c *Client) loop() {
	defer close(c.done)
	t := time.NewTicker(c.cfg.FlushInterval)
	defer t.Stop()
	for {
		select {
		case <-c.stop:
			return
		case <-t.C:
		case <-c.wake:
		}
		c.report(c.send()...)
	}
}

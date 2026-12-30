<?php

declare(strict_types=1);

namespace OpenLens;

/**
 * OpenLens server SDK for PHP: a thin client over the HTTP API.
 *
 * No extension beyond json (streams, not curl). PHP has no background
 * thread, so events are queued and sent every flushAt events, and at the end
 * of the request (a shutdown function). Errors never reach the app: they go
 * to onError, except those of forget().
 *
 *   $ol = new \OpenLens\OpenLens('https://lens.example.com', 'pk_...', ['release' => 'v1.4.2']);
 *   $ol->identify('42', ['role' => 'owner', 'account' => 'acme']);
 *   $ol->capture('42', 'invoice_sent');
 *   if ($ol->isEnabled('new-billing', '42', ['role' => 'owner'])) { ... }
 *
 * Server errors: $ol->captureException($e) in a catch (or the framework's
 * report hook), and $ol->captureUncaught() once for crashes.
 */
final class OpenLens
{
    public const VERSION = '0.1.0';
    /** The distinct id of events that belong to no user (server errors). */
    public const SERVER_ID = '$server';
    /** The header the browser SDK adds to its own requests: the session id. */
    public const SESSION_HEADER = 'x-openlens-session';
    /** What it says when the browser SDK measures the person anonymously (D-331). */
    private const ANONYMOUS = '$anonymous';
    /** Variables hosts set to the deployed commit, in order of preference (#495). */
    public const COMMIT_VARS = ['SOURCE_COMMIT', 'GITHUB_SHA', 'VERCEL_GIT_COMMIT_SHA', 'CF_PAGES_COMMIT_SHA', 'RENDER_GIT_COMMIT', 'HEROKU_SLUG_COMMIT'];
    /** At most this many errors with one message per minute. */
    private const MAX_SAME_ERROR = 5;
    /** Events and bytes kept while the server is away: past them, the oldest go. */
    private const MAX_QUEUE = 1000;
    private const MAX_QUEUE_BYTES = 8_000_000;
    /** Most events and bytes in one request: the server takes 1,000 and 1 MiB. */
    private const MAX_BATCH = 500;
    private const MAX_BODY = 900_000;
    /** How long forget() sends the same call again, and how long it waits for
     * one answer (seconds): OpenLens answers within 2 minutes. */
    private const FORGET_FOR = 300;
    private const FORGET_ANSWER = 130;
    /** The lists and objects that may be around a value: the server stores a
     * depth of 10, and counts 1 for the value itself. */
    private const MAX_DEPTH = 9;
    /** Most bytes the server stores of one event's properties. */
    private const MAX_PROPERTIES = 64 * 1024;
    /** Properties it stores apart: they do not count in that size. */
    private const APART = ['$current_url', '$pathname', '$feature', '$role', '$account', '$plan', '$environment', '$release', '$flags'];
    /** Events whose long texts it cuts itself. */
    private const CUT = ['$feedback', '$mood', '$mood_shown', '$ai_outcome', '$search', 'invite_sent', 'invite_accepted'];
    /** The text itself, as the server counts its bytes, and not `\u00e9`. */
    private const JSON = JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_LINE_TERMINATORS | JSON_INVALID_UTF8_SUBSTITUTE;
    /** What a token is made of: a line break would begin another header. */
    private const TOKEN = '/^[!-~]+$/D';
    private const FATAL = E_ERROR | E_PARSE | E_CORE_ERROR | E_COMPILE_ERROR | E_USER_ERROR;

    private string $host;
    private string $key;
    private string $token;
    private string $eraseToken;
    private string $project;
    private ?string $release;
    private string $environment;
    private int $flushAt;
    private float $timeout;
    /** @var (callable(\Throwable): void)|null */
    private $onError;
    /** @var list<string> each event as JSON */
    private array $queue = [];
    /** Bytes in the queue. */
    private int $bytes = 0;
    /** Events queued since the last request: flushAt of them make a new one. */
    private int $fresh = 0;
    /** Events dropped by the full queue since the last report. */
    private int $dropped = 0;
    /** The last request failed and its events are queued again. */
    private bool $failing = false;
    /** What onError was told of an answer that is not OpenLens's: a mistake of
     * the settings is said once, until OpenLens answers. */
    private ?string $misled = null;
    /** onError is running. */
    private bool $reporting = false;
    /** The process the queue belongs to. */
    private int|false $pid;
    /** @var \WeakMap<\Throwable, true> */
    private \WeakMap $reported;
    /** @var list<string> the last exceptions reported, as PHP prints them */
    private array $reportedTexts = [];
    private int $seenMinute = -1;
    /** @var array<string, int> */
    private array $seenErrors = [];

    /**
     * @param array{release?: string, environment?: string, flushAt?: int, timeout?: float, onError?: callable, token?: string, eraseToken?: string, project?: string} $options
     */
    public function __construct(string $host, string $key, #[\SensitiveParameter] array $options = [])
    {
        if ($host === '' || $key === '') {
            $options = [];
            throw new \InvalidArgumentException('OpenLens: host and key are required');
        }
        $this->host = rtrim($host, '/');
        $this->key = $key;
        // An API token with the `write` scope on this project, for
        // subscription() only (#1102): a secret, unlike the key. getenv()
        // gives false for a variable that is not set.
        $this->token = trim((string) ($options['token'] ?? ''));
        // Another one, with the `erase` scope, for forget() only.
        $this->eraseToken = trim((string) ($options['eraseToken'] ?? ''));
        $this->project = $options['project'] ?? 'default';
        // An explicit release wins; else what the host exposes (#495).
        $this->release = $options['release'] ?? self::detectRelease();
        $this->reported = new \WeakMap();
        $env = getenv('OPENLENS_ENVIRONMENT');
        $this->environment = $options['environment'] ?? ($env !== false && $env !== '' ? $env : 'production');
        $this->flushAt = $options['flushAt'] ?? 50;
        $this->timeout = $options['timeout'] ?? 5.0;
        $this->onError = $options['onError'] ?? null;
        $this->pid = self::pid();
        register_shutdown_function(function (): void {
            $this->flush();
            // Again after those of the app, which may capture too.
            register_shutdown_function(function (): void {
                if ($this->fresh > 0) {
                    $this->flush();
                }
                // A server that is away was reported by the last try.
                if ($this->queue !== [] && (!$this->failing || $this->misled !== null)) {
                    $this->report(new \RuntimeException('OpenLens: ' . count($this->queue) . ' events not sent before the end of the script'));
                }
            });
        });
    }

    /** Record an event for a user. @param array<string, mixed> $properties */
    public function capture(string $distinctId, string $event, array $properties = []): void
    {
        $this->push($distinctId, $event, $properties, null);
    }

    /**
     * The release the host exposes: the deployed commit (shortened to 12
     * characters when it is a full hash), else null. Reads getenv() unless
     * $env is given.
     * @param array<string, string>|null $env
     */
    public static function detectRelease(?array $env = null): ?string
    {
        foreach (self::COMMIT_VARS as $name) {
            $v = $env === null ? getenv($name) : ($env[$name] ?? false);
            $v = is_string($v) ? trim($v) : '';
            if ($v !== '') {
                return preg_match('/^[0-9a-f]{13,64}$/i', $v) === 1 ? strtolower(substr($v, 0, 12)) : substr($v, 0, 200);
            }
        }
        return null;
    }

    /**
     * `traceId` of the incoming W3C traceparent (read, never written) and
     * `sessionId` from the browser SDK's x-openlens-session header, or
     * `anonymous` when that header says so, for
     * captureException. Takes $_SERVER (HTTP_TRACEPARENT) or a header array
     * (PSR-7 getHeaders() included).
     * @param array<string, mixed> $headers
     * @return array{traceId?: string, sessionId?: string, anonymous?: bool}
     */
    public static function requestContext(array $headers): array
    {
        $h = [];
        foreach ($headers as $k => $v) {
            $v = is_array($v) ? ($v[0] ?? '') : $v;
            if (is_scalar($v)) {
                $name = str_replace('_', '-', strtolower((string) $k));
                $h[str_starts_with($name, 'http-') ? substr($name, 5) : $name] = trim((string) $v);
            }
        }
        $ctx = [];
        if (preg_match('/^([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$/D', $h['traceparent'] ?? '', $m) === 1
            && $m[1] !== 'ff' && trim($m[2], '0') !== '' && trim($m[3], '0') !== '') {
            $ctx['traceId'] = $m[2];
        }
        $sid = $h[self::SESSION_HEADER] ?? '';
        if (preg_match('/^[A-Za-z0-9_-]{1,100}$/D', $sid) === 1) {
            $ctx['sessionId'] = $sid;
        }
        if ($sid === self::ANONYMOUS) {
            $ctx['anonymous'] = true;
        }
        return $ctx;
    }

    /**
     * Report a server exception. It is sent as `$error` with `$kind: "server"`,
     * so it is grouped and compared per release like a browser
     * error. `sessionId`, `traceId` and `anonymous` (`distinctId` is then not
     * sent) come from requestContext($_SERVER);
     * `route` is the route template (`/entries/{id}`), never the raw URL.
     * Never throws.
     * @param array{distinctId?: string, sessionId?: string, traceId?: string, anonymous?: bool, route?: string, method?: string, properties?: array<string, mixed>} $context
     */
    public function captureException(\Throwable $e, array $context = []): void
    {
        try {
            if (isset($this->reported[$e])) {
                return;
            }
            $this->reported[$e] = true;
            $frames = [['file' => $e->getFile(), 'line' => $e->getLine()]];
            foreach ($e->getTrace() as $f) {
                $frames[] = ['file' => $f['file'] ?? '', 'line' => $f['line'] ?? 0];
            }
            $stack = get_class($e) . ': ' . $e->getMessage() . "\n" . $e->getTraceAsString();
            $this->captureError(get_class($e), $e->getMessage(), $stack, $frames, $context);
            $this->reportedTexts = array_slice([...$this->reportedTexts, (string) $e], -10);
        } catch (\Throwable $err) {
            $this->report($err);
        }
    }

    /**
     * Report the exception or fatal error that ends the script, at the end of
     * the request, then let PHP fail as it would have (its own message and
     * exit code are kept). An exception already given to captureException()
     * and thrown again, or thrown as the previous one of another, is not
     * reported twice. Opt-in.
     */
    public function captureUncaught(): void
    {
        register_shutdown_function(function (): void {
            try {
                $err = error_get_last();
                if ($err === null || ($err['type'] & self::FATAL) === 0) {
                    return;
                }
                $text = $err['message'];
                foreach ($this->reportedTexts as $known) {
                    if (str_starts_with($text, 'Uncaught ' . $known)) {
                        return;
                    }
                }
                [$head] = explode("\nStack trace:", $text, 2);
                $frames = [['file' => $err['file'], 'line' => $err['line']]];
                if (preg_match('/^Uncaught ([^\s:]+): (.*) in (.+):(\d+)$/s', $head, $m) === 1) {
                    [, $type, $message] = $m;
                    if (preg_match_all('/^#\d+ (\S+?)\((\d+)\)/m', $text, $fs, PREG_SET_ORDER) > 0) {
                        foreach ($fs as $f) {
                            $frames[] = ['file' => $f[1], 'line' => (int) $f[2]];
                        }
                    }
                } else {
                    [$type, $message] = ['FatalError', $head];
                }
                $this->captureError($type, $message, $type . ': ' . $text, $frames, []);
                $this->flush();
            } catch (\Throwable $e) {
                $this->report($e);
            }
        });
    }

    /**
     * @param list<array{file: string, line: int}> $frames innermost first
     * @param array<string, mixed> $context
     */
    private function captureError(string $type, string $msg, string $stack, array $frames, array $context): void
    {
        $message = self::cut($type . ': ' . $msg, 500);
        if (!$this->allowError($message)) {
            return;
        }
        $props = is_array($context['properties'] ?? null) ? $context['properties'] : [];
        $props['$kind'] = 'server';
        $props['$message'] = $message;
        $props['$stack'] = self::cut($stack, 4000);
        foreach (array_slice($frames, 0, 50) as $f) {
            // The first frame of the app's own code: the error's group is its message @ this file.
            if ($f['file'] !== '' && !str_contains($f['file'], '/vendor/')) {
                $props['$source'] = $f['file'] . ':' . $f['line'] . ':0';
                break;
            }
        }
        // OpenTelemetry semantic-convention names next to OpenLens's own.
        $props['exception.type'] = substr($type, 0, 200);
        if (isset($context['route']) && $context['route'] !== '') {
            $props['http.route'] = self::cut((string) $context['route'], 300);
        }
        if (isset($context['method']) && $context['method'] !== '') {
            $props['http.request.method'] = substr(strtoupper((string) $context['method']), 0, 10);
        }
        $trace = $context['traceId'] ?? '';
        if (is_string($trace) && preg_match('/^[0-9a-f]{32}$/D', $trace) === 1 && trim($trace, '0') !== '') {
            $props['trace_id'] = $trace;
        }
        $sid = $context['sessionId'] ?? '';
        $session = is_string($sid) && preg_match('/^[A-Za-z0-9_-]{1,100}$/D', $sid) === 1 ? $sid : null;
        $distinct = empty($context['anonymous']) ? $context['distinctId'] ?? '' : '';
        $this->push(is_string($distinct) && $distinct !== '' ? $distinct : self::SERVER_ID, '$error', $props, $session);
    }

    /** At most MAX_SAME_ERROR of one message per minute. */
    private function allowError(string $message): bool
    {
        $minute = intdiv(time(), 60);
        if ($minute !== $this->seenMinute) {
            $this->seenMinute = $minute;
            $this->seenErrors = [];
        }
        $n = ($this->seenErrors[$message] ?? 0) + 1;
        if (count($this->seenErrors) < 1000 || isset($this->seenErrors[$message])) {
            $this->seenErrors[$message] = $n;
        }
        return $n <= self::MAX_SAME_ERROR;
    }

    /** @param array<string, mixed> $properties */
    private function push(string $distinctId, string $event, array $properties, ?string $sessionId): void
    {
        if ($distinctId === '' || $event === '') {
            return;
        }
        $this->ownQueue();
        $props = ['$lib' => 'php', '$environment' => $this->environment];
        if ($this->release !== null) {
            $props['$release'] = $this->release;
        }
        $item = [
            'event' => $event,
            'distinct_id' => $distinctId,
            'uuid' => self::uuid(),
            'timestamp' => self::now(),
        ];
        if ($sessionId !== null) {
            $item['session_id'] = $sessionId;
        }
        try {
            $line = $this->encode($item, array_merge($props, $properties));
        } catch (\Throwable $e) {
            $this->report($e);
            return;
        }
        $this->queue[] = $line;
        $this->bytes += strlen($line);
        $this->fresh++;
        if ($this->fresh >= min($this->flushAt, self::MAX_QUEUE) || ($this->bytes > self::MAX_QUEUE_BYTES && !$this->failing)) {
            $this->flush();
        }
        $this->bound();
    }

    /**
     * One event as JSON. A property that cannot be written (NAN, a resource,
     * a value that contains itself or nests too deep) is left out and
     * reported: it never costs the events sent with it. Throws for an event
     * that the server would refuse for its size.
     * @param array<string, string> $item
     * @param array<array-key, mixed> $properties
     */
    private function encode(array $item, array $properties): string
    {
        $parts = [];
        $size = 1; // two braces, and one comma less than properties
        foreach ($properties as $name => $value) {
            try {
                $part = json_encode((string) $name, self::JSON) . ':' . json_encode($value, self::JSON, self::MAX_DEPTH);
            } catch (\Throwable) {
                $this->report(new \InvalidArgumentException("OpenLens: property \"{$name}\" of \"{$item['event']}\" left out: it cannot be written as JSON, or nests too deep"));
                continue;
            }
            $parts[] = $part;
            if (!is_scalar($value) || !in_array($name, self::APART, true)) {
                $size += strlen($part) + 1;
            }
        }
        if ($size > self::MAX_PROPERTIES && !in_array($item['event'], self::CUT, true)) {
            throw new \LengthException("OpenLens: event \"{$item['event']}\" dropped: its properties pass 64 KB");
        }
        return substr(json_encode($item, self::JSON), 0, -1) . ',"properties":{' . implode(',', $parts) . '}}';
    }

    /** Keep the latest events. */
    private function bound(): void
    {
        $over = max(0, count($this->queue) - self::MAX_QUEUE);
        $size = array_sum(array_map(strlen(...), array_slice($this->queue, 0, $over)));
        while ($this->bytes - $size > self::MAX_QUEUE_BYTES) {
            $size += strlen($this->queue[$over++]);
        }
        if ($over > 0) {
            array_splice($this->queue, 0, $over);
            $this->bytes -= $size;
            $this->dropped += $over;
        }
    }

    /** This process; false where the host disables getmypid(). */
    private static function pid(): int|false
    {
        return function_exists('getmypid') ? getmypid() : false;
    }

    /** A forked process starts with an empty queue: its parent sends its own events. */
    private function ownQueue(): void
    {
        $pid = self::pid();
        if ($pid !== $this->pid) {
            $this->pid = $pid;
            $this->queue = [];
            $this->bytes = $this->fresh = $this->dropped = 0;
            $this->failing = false;
            $this->misled = null;
        }
    }

    /** Tell onError. An error of the handler itself stays here, and so do
     * those of the calls it makes: it would be told about them for ever.
     * Without a handler an error is silent, unless it is $loud: no event
     * arrives until the settings change, and nobody would know (D-319). */
    private function report(\Throwable $e, bool $loud = false): void
    {
        if ($this->reporting) {
            return;
        }
        $this->reporting = true;
        try {
            if ($this->onError !== null) {
                ($this->onError)($e);
            } elseif ($loud) {
                error_log($e->getMessage());
            }
        } catch (\Throwable) {
            // the app's own handler failed
        } finally {
            $this->reporting = false;
        }
    }

    /** Mark a use of a feature (a task start). @param array<string, mixed> $properties */
    public function feature(string $distinctId, string $key, array $properties = []): void
    {
        $this->capture($distinctId, '$feature', array_merge($properties, ['$feature' => $key]));
    }

    /**
     * What became of one answer of an AI feature: shown, accepted, edited,
     * rejected, retried or abandoned. Never the prompt nor the answer: only
     * the labels named here are sent. `id` is your own id of the answer (its
     * outcomes count once); `sessionId` comes from requestContext($_SERVER).
     * @param array{promptVersion?: string, model?: string, id?: string, sessionId?: string} $options
     */
    public function aiOutcome(string $distinctId, string $feature, string $outcome, array $options = []): void
    {
        $labels = array_filter([
            '$about' => $feature,
            '$outcome' => $outcome,
            '$prompt_version' => $options['promptVersion'] ?? null,
            '$model' => $options['model'] ?? null,
            '$interaction' => $options['id'] ?? null,
        ], fn ($v) => $v !== null);
        $sid = $options['sessionId'] ?? '';
        $session = is_string($sid) && preg_match('/^[A-Za-z0-9_-]{1,100}$/D', $sid) === 1 ? $sid : null;
        $this->push($distinctId, '$ai_outcome', $labels, $session);
    }

    /**
     * Set the user's role (and account, plan). `created_at` (a DateTimeInterface
     * or an RFC 3339 string) is when the account was created: its signup.
     * `seats` is how many the account pays. `display_name` is the name that the
     * pages show instead of the id: never an email address.
     * @param array{role?: string, account?: string, plan?: string, created_at?: string|\DateTimeInterface, seats?: int, display_name?: string} $traits
     */
    public function identify(string $distinctId, array $traits = []): void
    {
        $p = [];
        foreach (['role', 'account', 'plan'] as $t) {
            if (isset($traits[$t]) && $traits[$t] !== '') {
                $p['$' . $t] = $traits[$t];
            }
        }
        $created = $traits['created_at'] ?? null;
        if ($created instanceof \DateTimeInterface) {
            $p['$created_at'] = $created->format(\DateTimeInterface::RFC3339);
        } elseif (is_string($created) && $created !== '') {
            $p['$created_at'] = $created;
        }
        if (isset($traits['seats'])) {
            $p['$seats'] = (int) $traits['seats'];
        }
        if (isset($traits['display_name'])) {
            $p['$display_name'] = (string) $traits['display_name'];
        }
        $this->capture($distinctId, '$identify', $p);
    }

    /**
     * Is a flag on for this user? false on any error. `plan` and
     * `properties` feed the flag's rules (never stored).
     * @param array{role?: string, account?: string, plan?: string, properties?: array<string, scalar>} $traits
     */
    public function isEnabled(string $flag, string $distinctId, array $traits = []): bool
    {
        try {
            $q = ['key' => $this->key, 'distinct_id' => $distinctId];
            foreach (['role', 'account', 'plan'] as $t) {
                if (isset($traits[$t]) && $traits[$t] !== '') {
                    $q[$t] = $traits[$t];
                }
            }
            foreach (array_slice($traits['properties'] ?? [], 0, 20, true) as $k => $v) {
                if ($v !== null && $v !== '') {
                    $q['p.' . strtolower((string) $k)] = is_bool($v) ? ($v ? 'true' : 'false') : (string) $v;
                }
            }
            $body = $this->request('GET', '/flags?' . http_build_query($q), null);
            $data = json_decode($body, true, 16, JSON_THROW_ON_ERROR);
            $flags = is_array($data) ? ($data['flags'] ?? []) : [];
            return is_array($flags) && in_array($flag, $flags, true);
        } catch (\Throwable $e) {
            $this->report($e);
            return false;
        }
    }

    /**
     * Job check-in (#609): call it at the end of a cron or background job, so
     * OpenLens alerts when the job does not run, fails or gets slower. Sent at
     * once (not queued); false on any error, never throws.
     * `status`: 'ok' (default) or 'error'; `ms`: the run's duration;
     * `expectEvery`: seconds between runs, instead of the learned schedule.
     * @param array{status?: string, ms?: int|float, expectEvery?: int|float} $options
     */
    public function checkIn(string $slug, array $options = []): bool
    {
        $q = [];
        if (isset($options['status']) && $options['status'] !== '') {
            $q['status'] = $options['status'];
        }
        if (isset($options['ms'])) {
            $q['ms'] = (string) max(0, (int) round((float) $options['ms']));
        }
        if (isset($options['expectEvery'])) {
            $q['expectEvery'] = (string) (int) round((float) $options['expectEvery']);
        }
        $path = '/check-in/' . rawurlencode($slug) . ($q === [] ? '' : '?' . http_build_query($q));
        try {
            $this->request('POST', $path, null);
            return true;
        } catch (\Throwable $e) {
            $this->report($e);
            return false;
        }
    }

    /**
     * What a subscription became (#1102): call it from your billing webhooks.
     * Sent at once with the `token` option, never with the public key.
     * `amount` is what one `interval` ("month", "quarter" or "year") costs,
     * seats included, in units of the currency (49.9, not 4990); `status` is
     * "trialing", "active", "past_due", "paused" or "canceled". No card and no
     * billing address. False on any error, never throws.
     * @param array{account: string, amount: int|float, currency: string, status: string, subscription?: string, plan?: string, interval?: string, seats?: int, at?: string|\DateTimeInterface} $change
     */
    public function subscription(array $change): bool
    {
        try {
            if (preg_match(self::TOKEN, $this->token) !== 1) {
                throw new \InvalidArgumentException('OpenLens: subscription() needs the token option: an API token with the `write` scope');
            }
            $fields = ['account', 'subscription', 'plan', 'amount', 'currency', 'interval', 'status', 'seats', 'at'];
            $body = array_filter(array_intersect_key($change, array_flip($fields)), static fn ($v): bool => $v !== null);
            if (($body['at'] ?? null) instanceof \DateTimeInterface) {
                $body['at'] = $body['at']->format(DATE_ATOM);
            }
            $body['environment'] = $this->environment;
            $this->request(
                'POST',
                '/api/projects/' . rawurlencode($this->project) . '/subscriptions',
                json_encode($body, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES),
                'token'
            );
            return true;
        } catch (\Throwable $e) {
            $this->report($e);
            return false;
        }
    }

    /** What var_dump() and print_r() show: neither the tokens nor the events.
     * @return array<string, mixed> */
    public function __debugInfo(): array
    {
        return ['host' => $this->host, 'release' => $this->release, 'environment' => $this->environment];
    }

    /**
     * Erase a person: what they did, their profile, their recordings, and the
     * rest of the list in docs/privacy.md (D-300, D-301). What your team wrote
     * about them, such as a ticket, stays.
     * "leave": they close their account, and nothing about this id is ever
     * kept again. "withdraw": they take back the detailed measurement, and may
     * accept again later; change the mode in the browser first.
     *
     * The one call that throws: it returns only once OpenLens says that it is
     * done, and throws a ForgetError otherwise. It sends the same call again
     * for up to 5 minutes, so call it from a job that can run again, not from
     * a request.
     * @throws ForgetError
     */
    public function forget(#[\SensitiveParameter] string $who, string $reason = 'leave'): void
    {
        // As the id of an event is.
        $who = (string) preg_replace('/^\s+|\s+$/uD', '', (string) json_decode(json_encode($who, self::JSON)));
        if ($who === '') {
            throw new ForgetError('OpenLens: forget() needs the id of a person');
        }
        if ($reason !== 'leave' && $reason !== 'withdraw') {
            throw new ForgetError('OpenLens: forget() takes the reason "leave" or "withdraw"');
        }
        if (preg_match(self::TOKEN, $this->eraseToken) !== 1) {
            throw new ForgetError('OpenLens: forget() needs the eraseToken option: an API token with the `erase` scope');
        }
        $path = '/api/projects/' . rawurlencode($this->project) . '/people/' . rawurlencode($who) . '/forget';
        $end = hrtime(true) / 1e9 + self::FORGET_FOR;
        for ($pause = 1; ; $pause = min(2 * $pause, 60)) {
            $left = max(1.0, $end - hrtime(true) / 1e9);
            [$error, $after] = $this->tryForget($path, $reason, min($left, self::FORGET_ANSWER));
            if ($error === null) {
                return;
            }
            $wait = max($pause, $after);
            if (!$error->retryable || hrtime(true) / 1e9 + $wait >= $end) {
                throw $error;
            }
            sleep($wait);
        }
    }

    /**
     * One call of forget(): why it is not done, and how many seconds the
     * server asks to wait. No text has the path, which names the person.
     * @return array{?ForgetError, int}
     */
    private function tryForget(#[\SensitiveParameter] string $path, string $reason, float $timeout): array
    {
        try {
            [$status, $said, $headers] = $this->exchange('DELETE', "{$path}?reason={$reason}", null, 'eraseToken', $timeout, 'forget');
        } catch (\Throwable $e) {
            return [new ForgetError($e->getMessage(), 0, true), 0];
        }
        if ($status >= 300 && $status < 400) {
            $to = self::leadsTo($headers['location'] ?? '', $this->host, $path);
            return [new ForgetError("OpenLens: forget() answered HTTP {$status}, a redirect{$to}: the host must be the final address of OpenLens", $status), 0];
        }
        if ($status !== 200) {
            $after = $headers['retry-after'] ?? '';
            return [new ForgetError("OpenLens: forget() answered HTTP {$status}", $status, $status === 0 || $status === 429 || $status >= 500), preg_match('/^\d{1,6}$/D', $after) === 1 ? (int) $after : 0];
        }
        if ((json_decode($said, true)['done'] ?? null) !== true) {
            return [new ForgetError('OpenLens: forget() answered HTTP 200, but not as OpenLens does: check the host and the proxy in front of it', 200), 0];
        }
        return [null, 0];
    }

    /**
     * Send queued events now, in as many requests as they need, for about two
     * timeouts at most. When the server is away (no answer, 429, 5xx, or
     * something else answers in its place) they are queued again, with the
     * same uuids, so none counts twice; what it refuses is dropped.
     */
    public function flush(): void
    {
        if ($this->reporting) {
            return; // onError called it: it would fail and report again
        }
        $this->ownQueue();
        $this->fresh = 0;
        $end = microtime(true) + $this->timeout;
        $left = count($this->queue);
        do {
            [$n, $size] = [0, 0];
            foreach ($this->queue as $line) {
                if ($n === min($left, self::MAX_BATCH) || ($n > 0 && $size + strlen($line) + $n > self::MAX_BODY)) {
                    break;
                }
                $size += strlen($line);
                $n++;
            }
            if ($n === 0) {
                break;
            }
            $lines = array_splice($this->queue, 0, $n);
            $this->bytes -= $size;
            $left -= $n;
            $this->failing = !$this->post($lines);
            if ($this->failing) {
                $this->queue = [...$lines, ...$this->queue];
                $this->bytes += $size;
                $this->bound();
            }
        } while (!$this->failing && microtime(true) < $end);
        if ($this->dropped > 0) {
            $this->report(new \RuntimeException("OpenLens: {$this->dropped} events dropped, the oldest of a full queue"));
            $this->dropped = 0;
        }
    }

    /**
     * Send one batch; false when the server is away and may take it later.
     * @param list<string> $lines
     */
    private function post(array $lines): bool
    {
        try {
            [$status, $said, $headers] = $this->exchange('POST', '/capture', '{"sent_at":"' . self::now() . '","batch":[' . implode(',', $lines) . ']}');
        } catch (\Throwable $e) {
            $this->report($e);
            return false;
        }
        $answer = json_decode($said, true);
        $misled = match (true) {
            $status >= 300 && $status < 400 => 'a redirect' . self::leadsTo($headers['location'] ?? '', $this->host, '/capture') . ': the host must be the final address of OpenLens',
            $status >= 200 && $status < 300 && !is_int($answer['accepted'] ?? null) => 'but not as OpenLens does: check the host and the proxy in front of it',
            default => null,
        };
        if ($misled !== null) {
            $before = $this->misled;
            $this->misled = "answered HTTP {$status}, {$misled}";
            if ($this->misled !== $before) {
                $this->report(new \RuntimeException("OpenLens: /capture {$this->misled}"), true);
            }
            return false;
        }
        if ($status < 200 || $status >= 400) {
            $away = $status < 200 || $status === 429 || $status >= 500;
            $this->misled = $away ? $this->misled : null;
            $this->report(self::refusal('POST', '/capture', $status));
            return !$away;
        }
        $this->misled = null;
        // What the server took but could not store: a name or an id too long.
        $refused = is_array($answer['rejected'] ?? null) ? count($answer['rejected']) : 0;
        if ($refused > 0) {
            $this->report(new \RuntimeException("OpenLens: {$refused} events refused by the server"));
        }
        return true;
    }

    /** The answer; an exception whose code is the status, 0 without an answer.
     * `$as` is that of exchange(). */
    private function request(string $method, string $path, ?string $body, ?string $as = null): string
    {
        [$status, $answer] = $this->exchange($method, $path, $body, $as);
        if ($status < 200 || $status >= 300) {
            throw self::refusal($method, $path, $status);
        }
        return $answer;
    }

    /** Its text never has the query, which names the user. */
    private static function refusal(string $method, string $path, int $status): \RuntimeException
    {
        [$shown] = explode('?', $path, 2);
        return new \RuntimeException("OpenLens: {$method} {$shown} returned {$status}", $status);
    }

    /**
     * " to <address>" for a redirect: the one to give as host when it leads to
     * the same path, else the site alone. Never its query, nor another path:
     * they may name someone.
     */
    private static function leadsTo(string $location, string $host, string $path): string
    {
        $to = $location === '' ? false : parse_url($location);
        $from = parse_url($host) ?: [];
        if ($to === false) {
            return '';
        }
        if (!isset($to['host'])) { // on the same site
            $to = array_diff_key($from, ['path' => 1]) + $to;
        }
        if (!isset($to['host'])) {
            return '';
        }
        $base = str_ends_with($to['path'] ?? '', $path) ? substr($to['path'], 0, -strlen($path)) : '';
        return ' to ' . ($to['scheme'] ?? $from['scheme'] ?? 'https') . '://' . $to['host'] . (isset($to['port']) ? ":{$to['port']}" : '') . $base;
    }

    /**
     * One request: the status (0 when there is none), the body and the headers
     * of the answer, their names in lowercase. An exception, whose text has
     * `$shown` or the path without its query, when there is no answer.
     * `$as` names the token to send ('token' or 'eraseToken') in place of the
     * public key.
     * @return array{int, string, array<string, string>}
     */
    private function exchange(string $method, #[\SensitiveParameter] string $path, ?string $body, ?string $as = null, ?float $timeout = null, ?string $shown = null): array
    {
        $headers = match ($as) {
            'token' => "authorization: Bearer {$this->token}\r\n",
            'eraseToken' => "authorization: Bearer {$this->eraseToken}\r\n",
            default => "x-openlens-key: {$this->key}\r\n",
        };
        if ($body !== null) {
            $headers .= "content-type: application/json\r\n";
        }
        $ctx = stream_context_create(['http' => [
            'method' => $method,
            'header' => $headers,
            'content' => $body ?? '',
            'timeout' => $timeout ?? $this->timeout,
            'ignore_errors' => true,
            // What is sent goes to the host given, nowhere else: PHP makes a
            // redirected POST a GET without the events, which any page
            // answers, and sends every header to where it leads.
            'follow_location' => $method === 'GET' ? 1 : 0,
        ]]);
        $shown ??= explode('?', $path, 2)[0];
        $err = null;
        set_error_handler(static function (int $no, string $msg) use (&$err): bool {
            $err = $msg;
            return true;
        });
        try {
            $res = file_get_contents($this->host . $path, false, $ctx);
        } finally {
            restore_error_handler();
        }
        if ($res === false) {
            // "file_get_contents(<the URL>): <why>"
            $why = explode('): ', (string) $err, 2)[1] ?? 'request failed';
            throw new \RuntimeException("OpenLens: {$method} {$shown}: {$why}");
        }
        // PHP < 8.4 sets $http_response_header in this scope.
        $lines = function_exists('http_get_last_response_headers') ? (http_get_last_response_headers() ?? []) : ($http_response_header ?? []);
        [$status, $got] = [0, []];
        foreach ($lines as $line) {
            if (preg_match('#^HTTP/\S+ (\d{3})#', $line, $m) === 1) {
                // One for each redirect followed: the last is the answer.
                [$status, $got] = [(int) $m[1], []];
            } elseif (str_contains($line, ':')) {
                [$name, $value] = explode(':', $line, 2);
                $got[strtolower($name)] = trim($value);
            }
        }
        return [$status, $res, $got];
    }

    /** At most $n bytes, without a UTF-8 character cut in the middle (no mbstring). */
    private static function cut(string $s, int $n): string
    {
        if (strlen($s) <= $n) {
            return $s;
        }
        return (string) preg_replace('/[\xC0-\xFF][\x80-\xBF]*$/', '', substr($s, 0, $n));
    }

    private static function now(): string
    {
        return (new \DateTimeImmutable('now', new \DateTimeZone('UTC')))->format('Y-m-d\TH:i:s.v\Z');
    }

    private static function uuid(): string
    {
        $b = random_bytes(16);
        $b[6] = chr((ord($b[6]) & 0x0f) | 0x40);
        $b[8] = chr((ord($b[8]) & 0x3f) | 0x80);
        return vsprintf('%s%s-%s-%s-%s-%s%s%s', str_split(bin2hex($b), 4));
    }
}

/**
 * What forget() throws: OpenLens did not say that the person is erased.
 * `status` is its answer, 0 without one; `retryable`: the same call may work
 * later. Its text has neither the person's id nor the token.
 */
final class ForgetError extends \RuntimeException
{
    public function __construct(string $message, public readonly int $status = 0, public readonly bool $retryable = false)
    {
        parent::__construct($message, $status);
    }
}

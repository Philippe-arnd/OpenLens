<?php
// Run: php tests/test.php (starts `php -S` on a free port). Exits non-zero on failure.
declare(strict_types=1);
require __DIR__ . '/../src/OpenLens.php';

use OpenLens\OpenLens;

function check(bool $ok, string $what): void
{
    if (!$ok) {
        fwrite(STDERR, "FAIL: $what\n");
        exit(1);
    }
    echo "ok - $what\n";
}

$log = tempnam(sys_get_temp_dir(), 'ol');
$sock = stream_socket_server('tcp://127.0.0.1:0');
$port = (int) substr(strrchr(stream_socket_get_name($sock, false), ':'), 1);
fclose($sock);
$srv = proc_open([PHP_BINARY, '-S', "127.0.0.1:$port", __DIR__ . '/server.php'], [1 => ['file', '/dev/null', 'w'], 2 => ['file', '/dev/null', 'w']], $pipes, null, ['OL_LOG' => $log]);
for ($i = 0; $i < 50 && @fsockopen('127.0.0.1', $port) === false; $i++) {
    usleep(100000);
}

$ol = new OpenLens("http://127.0.0.1:$port/", 'pk_t', ['release' => 'v9']);
$ol->identify('u1', ['role' => 'admin', 'seats' => 12, 'display_name' => 'Lena Fischer']);
$ol->capture('u1', 'invoice_sent');
$ol->feature('u1', 'export');
$ol->flush();
$lines = array_values(array_filter(explode("\n", (string) file_get_contents($log))));
check(count($lines) === 1, 'one batch');
$got = json_decode($lines[0], true);
check($got['key'] === 'pk_t', 'key header');
check(array_column($got['body']['batch'], 'event') === ['$identify', 'invoice_sent', '$feature'], 'event order');
check($got['body']['batch'][0]['properties']['$role'] === 'admin', 'role');
check($got['body']['batch'][0]['properties']['$seats'] === 12, 'seats');
check($got['body']['batch'][0]['properties']['$display_name'] === 'Lena Fischer', 'display name');
check($got['body']['batch'][1]['properties']['$release'] === 'v9', 'release');
check($got['body']['batch'][1]['properties']['$lib'] === 'php', 'lib');
check(preg_match('/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/', $got['body']['batch'][0]['uuid']) === 1, 'uuid v4');
check($ol->isEnabled('beta', 'u1', ['role' => 'admin']), 'flag on for admin');
check(!$ol->isEnabled('beta', 'u2', ['role' => 'member']), 'flag off for member');

$ai = new OpenLens("http://127.0.0.1:$port/", 'pk_t');
$ai->aiOutcome('u1', 'summary', 'edited', ['promptVersion' => 'v2', 'sessionId' => 's-1', 'prompt' => 'SECRET']);
$ai->flush();
$aiLines = array_values(array_filter(explode("\n", (string) file_get_contents($log)), fn ($l) => str_contains($l, 'ai_outcome')));
$aiEvent = json_decode($aiLines[0] ?? '{}', true)['body']['batch'][0] ?? [];
check(($aiEvent['session_id'] ?? '') === 's-1', 'AI outcome session');
check(($aiEvent['properties']['$prompt_version'] ?? '') === 'v2' && !array_key_exists('$model', $aiEvent['properties']), 'AI outcome labels');
check(!str_contains($aiLines[0] ?? '', 'SECRET'), 'AI outcome without content');

$ciErrors = [];
$ci = new OpenLens("http://127.0.0.1:$port", 'pk_t', ['onError' => function (\Throwable $e) use (&$ciErrors): void {
    $ciErrors[] = $e;
}]);
check($ci->checkIn('nightly-export', ['status' => 'error', 'ms' => 1234.4, 'expectEvery' => 86400]), 'check-in sent');
$entries = array_map(fn ($l) => json_decode($l, true), array_values(array_filter(explode("\n", (string) file_get_contents($log)))));
$checkIns = array_values(array_filter($entries, fn ($e) => isset($e['check_in'])));
check(count($checkIns) === 1 && $checkIns[0]['key'] === 'pk_t', 'check-in with the key header');
check(!str_contains($checkIns[0]['check_in'], 'pk_t'), 'key not in the URL');
check($checkIns[0]['check_in'] === '/check-in/nightly-export?status=error&ms=1234&expectEvery=86400', 'check-in path and query');
check(!$ci->checkIn('too-fast') && count($ciErrors) === 1, 'a refused check-in is false and reaches onError');

// Subscriptions (#1102): the token, never the key; no other field.
$subErrors = [];
$subOpts = ['environment' => 'production', 'onError' => function (\Throwable $e) use (&$subErrors): void {
    $subErrors[] = $e;
}];
$change = ['account' => 'acme', 'amount' => 49.9, 'currency' => 'EUR', 'status' => 'active', 'seats' => 3];
$shop = new OpenLens("http://127.0.0.1:$port", 'pk_t', $subOpts + ['token' => 'olt_t', 'project' => 'shop']);
check($shop->subscription($change + ['card' => 'x']), 'subscription sent');
$entries = array_map(fn ($l) => json_decode($l, true), array_values(array_filter(explode("\n", (string) file_get_contents($log)))));
$subs = array_values(array_filter($entries, fn ($e) => isset($e['subscription'])));
check(count($subs) === 1 && $subs[0]['subscription'] === '/api/projects/shop/subscriptions', 'subscription path');
check($subs[0]['auth'] === 'Bearer olt_t' && $subs[0]['key'] === '', 'subscription with the token, not the key');
check($subs[0]['change'] == $change + ['environment' => 'production'], 'subscription body');
$closed = new OpenLens("http://127.0.0.1:$port", 'pk_t', $subOpts + ['token' => 'olt_t', 'project' => 'closed']);
$ignored = ini_set('zend.exception_ignore_args', '0');
check(!$closed->subscription($change) && count($subErrors) === 1, 'a refused subscription is false and reaches onError');
ini_set('zend.exception_ignore_args', (string) $ignored);
check(!str_contains(print_r($subErrors[0]->getTrace(), true), 'olt_t'), 'the error of a refused subscription');
$bare = new OpenLens("http://127.0.0.1:$port", 'pk_t', $subOpts);
check(!$bare->subscription($change) && count($subErrors) === 2, 'no token, nothing sent');
foreach (["olt_a\r\nx-other: olt_b", 'olt_a olt_b', 'olt_é', " \n", false] as $token) { // false: getenv() without the variable
    $told = [];
    $odd = new OpenLens("http://127.0.0.1:$port", 'pk_t', ['token' => $token, 'onError' => function (\Throwable $e) use (&$told): void {
        $told[] = $e->getMessage();
    }]);
    $before = (string) file_get_contents($log);
    check(!$odd->subscription($change) && count($told) === 1 && str_contains($told[0], 'token') && !str_contains($told[0], 'olt_'), 'a token that no header can carry is refused, and not said');
    check((string) file_get_contents($log) === $before, 'nor sent');
}
$moved = new OpenLens("http://127.0.0.1:$port", 'pk_t', $subOpts + ['token' => 'olt_t', 'project' => 'moved']);
check(!$moved->subscription($change) && count($subErrors) === 3, 'a redirected subscription is false and reaches onError');
check(!str_contains((string) file_get_contents($log), '"elsewhere"'), 'the token follows no redirect');

$errors = [];
$down = new OpenLens('http://127.0.0.1:9', 'pk_t', ['timeout' => 1.0, 'onError' => function (\Throwable $e) use (&$errors): void {
    $errors[] = $e;
}]);
$down->capture('u1', 'x');
$down->flush();
check(!$down->isEnabled('beta', 'u1'), 'flag off when down');
check(count($errors) >= 1, 'errors reach onError');

check(OpenLens::detectRelease(['RENDER_GIT_COMMIT' => 'abc', 'GITHUB_SHA' => str_repeat('0123456789abcdef', 2)]) === '0123456789ab', 'host commit, earlier variable first, shortened');
check(OpenLens::detectRelease(['SOURCE_COMMIT' => ' ', 'HEROKU_SLUG_COMMIT' => 'v12']) === 'v12', 'blank variable skipped');
check(OpenLens::detectRelease([]) === null, 'no release when the host says nothing');

// Server errors.
file_put_contents($log, '');
$ex = new OpenLens("http://127.0.0.1:$port", 'pk_t');
$ctx = OpenLens::requestContext(['HTTP_TRACEPARENT' => '00-' . str_repeat('a', 32) . '-' . str_repeat('b', 16) . '-01', 'HTTP_X_OPENLENS_SESSION' => 's1']);
$err = new \RuntimeException("entry 42 \xC3");
$ex->captureException($err, $ctx + ['route' => '/entries/{id}', 'method' => 'get']);
$ex->captureException($err); // the same object is reported once
for ($i = 0; $i < 10; $i++) {
    $ex->captureException(new \LogicException('same'));
}
$ex->flush();
$sent = [];
foreach (array_filter(explode("\n", (string) file_get_contents($log))) as $l) {
    $sent = array_merge($sent, json_decode($l, true)['body']['batch'] ?? []);
}
$first = $sent[0];
$p = $first['properties'];
check($first['distinct_id'] === '$server' && $first['session_id'] === 's1' && $p['trace_id'] === str_repeat('a', 32), 'server error with its request context');
check($p['$kind'] === 'server' && $p['exception.type'] === 'RuntimeException' && $p['http.route'] === '/entries/{id}' && $p['http.request.method'] === 'GET', 'server error properties');
check(str_contains($p['$source'], 'test.php:'), 'source is the app frame');
check(count(array_filter($sent, fn ($e) => $e['properties']['exception.type'] === 'RuntimeException')) === 1, 'one object reported once (and invalid UTF-8 does not lose the batch)');
check(count(array_filter($sent, fn ($e) => $e['properties']['$message'] === 'LogicException: same')) < 10, 'a repeated message is rate-limited');
check(OpenLens::requestContext(['traceparent' => '00-' . str_repeat('0', 32) . '-' . str_repeat('b', 16) . '-01', 'x-openlens-session' => 'a b']) === [], 'hostile context ignored');

// Somebody measured anonymously: the error names nobody.
file_put_contents($log, '');
$quiet = new OpenLens("http://127.0.0.1:$port", 'pk_t', ['release' => 'v7']);
foreach (['$anonymous', 's1'] as $session) {
    $quiet->captureException(new \LogicException($session), OpenLens::requestContext(['HTTP_X_OPENLENS_SESSION' => $session]) + ['distinctId' => 'u7', 'route' => '/entries/{id}']);
}
$quiet->flush();
$sent = [];
foreach (array_filter(explode("\n", (string) file_get_contents($log))) as $l) {
    $sent = array_merge($sent, json_decode($l, true)['body']['batch'] ?? []);
}
check(array_map(fn ($e) => [$e['distinct_id'], $e['session_id'] ?? null], $sent) === [['$server', null], ['u7', 's1']], 'the error of an anonymous person names nobody');
check($sent[0]['properties']['http.route'] === '/entries/{id}' && $sent[0]['properties']['$release'] === 'v7', 'and keeps its route and release');

// An uncaught exception is reported by the shutdown function.
file_put_contents($log, '');
$script = tempnam(sys_get_temp_dir(), 'olc');
file_put_contents($script, '<?php require ' . var_export(__DIR__ . '/../src/OpenLens.php', true) . '; $ol = new \\OpenLens\\OpenLens(' . var_export("http://127.0.0.1:$port", true) . ", 'pk_t'); \$ol->captureUncaught(); throw new \\DomainException('crash');");
exec(escapeshellarg(PHP_BINARY) . ' ' . escapeshellarg($script) . ' 2>/dev/null', $out, $code);
unlink($script);
$crash = json_decode(trim((string) file_get_contents($log)), true)['body']['batch'][0]['properties'] ?? [];
check($code !== 0, 'the script still fails');
check(($crash['exception.type'] ?? '') === 'DomainException' && ($crash['$message'] ?? '') === 'DomainException: crash' && str_starts_with($crash['$source'] ?? '', $script), 'uncaught exception reported once with its source');

// How events travel: one bad value, a server that is away, the end of the script.
/** What the server answers to /capture and /flags from now on. */
$answer = function (string $how) use ($log): void {
    file_put_contents("$log.answer", $how);
};
/** The events of each batch received, and nothing left for the next call. */
$batches = function () use ($log): array {
    $lines = array_filter(explode("\n", (string) file_get_contents($log)));
    file_put_contents($log, '');
    return array_map(fn ($l) => json_decode($l, true)['body']['batch'], array_values($lines));
};
$names = fn (array $batches): array => array_map(fn ($b) => implode(' ', array_column($b, 'event')), $batches);
/** Runs a script with a client `$ol`; what it leaves in the log is for $batches. */
$run = function (string $code, string $flags = '') use ($port): void {
    $script = tempnam(sys_get_temp_dir(), 'olc');
    file_put_contents($script, '<?php require ' . var_export(__DIR__ . '/../src/OpenLens.php', true) . '; $ol = new \\OpenLens\\OpenLens(' . var_export("http://127.0.0.1:$port", true) . ", 'pk_t'); $code");
    exec(escapeshellarg(PHP_BINARY) . " $flags " . escapeshellarg($script) . ' 2>/dev/null');
    unlink($script);
};
$told = [];
$make = function (array $options = [], string $host = '') use ($port, &$told): OpenLens {
    $told = [];
    return new OpenLens($host ?: "http://127.0.0.1:$port", 'pk_t', $options + ['onError' => function (\Throwable $e) use (&$told): void {
        $told[] = $e->getMessage();
    }]);
};

$batches();
$values = $make();
$nested = function (int $lists, mixed $inner): mixed {
    for ($i = 0; $i < $lists; $i++) {
        $inner = [$inner];
    }
    return $inner;
};
$self = ['x'];
$self['self'] = &$self;
$fails = new class () implements \JsonSerializable {
    public function jsonSerialize(): mixed
    {
        throw new \LogicException('no');
    }
};
$cart = (object) ['items' => 2];
$values->capture('u1', 'before');
$values->capture('u1', 'paid', ['amount' => 9.9, 'cart' => $cart, 'nan' => NAN, 'inf' => INF, 'file' => fopen(__FILE__, 'r'), 'self' => $self, 'deep' => $nested(300, 'x'), 'fails' => $fails]);
$cart->items = 3;
$values->capture('u1', 'after');
$values->flush();
$got = $batches();
check($names($got) === ['before paid after'], 'a value JSON cannot hold does not lose the batch');
$p = $got[0][1]['properties'];
check($p['amount'] === 9.9 && $p['cart'] === ['items' => 2], 'the other properties are as they were when captured');
check(array_intersect(['nan', 'inf', 'file', 'self', 'deep', 'fails'], array_keys($p)) === [] && count($told) === 6, 'the bad properties are left out, one report each');

$limits = $make(['release' => 'v1']);
// The server counts a text as 1 and takes 10.
$limits->capture('u1', 'deep', ['fits' => $nested(9, 'x'), 'over' => $nested(10, 'x')]);
// It takes 64 KB of properties, in UTF-8, without those it stores apart.
$room = 64 * 1024 - strlen('{"$lib":"php","text":""}');
$limits->capture('u1', 'fits', ['text' => str_repeat('é', intdiv($room, 2)), '$role' => str_repeat('r', 2000)]);
$limits->capture('u1', 'over', ['text' => str_repeat('é', intdiv($room, 2)) . 'x']);
$limits->capture('u1', '$feedback', ['$text' => str_repeat('a', 100000)]); // which it cuts itself
$limits->flush();
$got = $batches();
check($names($got) === ['deep fits $feedback'] && str_contains($told[1] ?? '', '"over" dropped: its properties pass 64 KB'), 'an event the server refuses for its size is said');
check($got[0][0]['properties']['fits'] === $nested(9, 'x') && str_contains($told[0], '"over" of "deep" left out') && count($told) === 2, 'and so is a value that nests too deep');

$answer('200 0 {"accepted":1,"rejected":[{"index":1,"reason":"too_long"}]}');
$half = $make();
$half->capture('u1', 'a');
$half->capture(str_repeat('a', 300), 'a');
$half->flush();
check($told === ['OpenLens: 1 events refused by the server'], 'the events refused in an answer 200 are counted');
$batches();

foreach ([
    ['301 0 https://user:pw' . chr(64) . 'lens.example.com/ol/capture?key=s3cr3t', 'HTTP 301, a redirect to https://lens.example.com/ol: '],
    ['302 0 https://sso.example.com/login/user-42?next=s3cr3t', 'HTTP 302, a redirect to https://sso.example.com: '],
    ['302', "HTTP 302, a redirect to http://127.0.0.1:$port: "],
    ['307', "HTTP 307, a redirect to http://127.0.0.1:$port: "],
    ['200 0 <html>', 'HTTP 200, but not as OpenLens does'],
    ['200 0 {}', 'HTTP 200, but not as OpenLens does'],
] as [$how, $said]) {
    $answer($how);
    $moved = $make();
    if (strlen($how) === 3) {
        check($moved->isEnabled('beta', 'u1', ['role' => 'admin']) && $told === [], "$how: a flag is read where the redirect leads");
        check(!$moved->checkIn('moved') && count($told) === 1, "$how: a check-in is not");
        $told = [];
        file_put_contents($log, '');
    }
    $moved->capture('u1', 'a');
    $moved->flush();
    $moved->capture('u1', 'b');
    $moved->flush();
    check($names($batches()) === ['a', 'a b'], "$how: events are kept, and no redirect is followed");
    check(count($told) === 1 && str_contains($told[0], $said) && preg_match('/s3cr3t|user|pw/', $told[0]) === 0, "$how: said once, " . ($told[0] ?? ''));
    $answer('200');
    $moved->flush();
    check($names($batches()) === ['a b'] && count($told) === 1, "$how: sent when OpenLens answers");
}

// An app without a handler reads it in its log.
$own = tempnam(sys_get_temp_dir(), 'oll');
$before = ini_set('error_log', $own);
foreach ([[null, 1], [function (\Throwable $e): void {
}, 0]] as [$handler, $lines]) {
    file_put_contents($own, '');
    $said = fn (): array => array_values(array_filter(explode("\n", (string) file_get_contents($own))));
    $quiet = new OpenLens("http://127.0.0.1:$port", 'pk_t', ['onError' => $handler]);
    $send = function (string $how) use ($quiet, $answer): void {
        $answer($how);
        $quiet->capture('u1', 'a');
        $quiet->flush();
    };
    $send('503');
    check($said() === [], 'without a handler or with one, any other error is not in the log');
    $moved = '307 0 https://lens.example.com/ol/capture?key=s3cr3t';
    $send($moved);
    $send($moved);
    check(count($said()) === $lines, "a redirect is there $lines times for two sends");
    $send('200');
    $send($moved);
    check(count($said()) === 2 * $lines, 'and again after OpenLens answered');
    foreach ($said() as $line) {
        check(str_contains($line, 'HTTP 307, a redirect to https://lens.example.com/ol: ') && preg_match('/s3cr3t|u1/', $line) === 0, 'it gives the address and nothing private');
    }
    $answer('200');
    $quiet->flush();
}
ini_set('error_log', (string) $before);
unlink($own);
$batches();

foreach (['503', '429'] as $away) {
    $answer($away);
    $kept = $make(['flushAt' => 2]);
    $kept->capture('u1', 'a');
    $kept->capture('u1', 'b');
    $kept->capture('u1', 'c');
    check(count($told) === 1, "$away: not asked again at each event");
    $kept->capture('u1', 'd');
    $answer('200');
    $kept->flush();
    $kept->flush();
    $got = $batches();
    check($names($got) === ['a b', 'a b c d', 'a b c d'], "$away: events are kept, in order");
    check(array_column($got[0], 'uuid') === array_slice(array_column($got[2], 'uuid'), 0, 2), "$away: sent again with the same uuids");
}
$answer('400');
$refused = $make();
$refused->capture('u1', 'a');
$refused->flush();
$answer('200');
$refused->capture('u1', 'b');
$refused->flush();
check($names($batches()) === ['a', 'b'] && count($told) === 1, 'what the server refuses is dropped');

$answer('503');
$many = $make(['flushAt' => 400]);
for ($i = 0; $i < 1100; $i++) {
    $many->capture('u1', "e$i", ['text' => str_repeat('x', 2000)]);
}
$answer('200');
$batches();
$many->flush();
$got = $batches();
$all = array_merge(...$got);
check(count($all) === 1000 && $all[0]['event'] === 'e100' && $all[999]['event'] === 'e1099', 'the queue has a bound, the oldest go');
check(count(array_filter($told, fn ($m) => str_contains($m, '100 events dropped'))) === 1, 'the loss is reported');
check(max(array_map(fn ($b) => strlen(json_encode($b)), $got)) < 1024 * 1024, 'a body stays under what the server takes');

$answer('503');
$large = $make(['flushAt' => 1000]);
$send = function (int $n) use ($large): void {
    for ($i = 0; $i < $n; $i++) {
        $large->capture('u1', "e$i", ['text' => str_repeat('x', 60000)]);
    }
};
$send(200);
$answer('200');
$batches();
$large->flush();
$all = array_merge(...$batches());
check(count($all) >= 130 && count($all) <= 133 && end($all)['event'] === 'e199' && str_contains(end($told), 'events dropped'), 'the queue has a bound in bytes');
$told = [];
$send(200);
$large->flush();
check(count(array_merge(...$batches())) === 200 && $told === [], 'which costs nothing while the server answers');

$answer('200 400');
$slow = $make(['timeout' => 0.5]);
foreach (['a', 'b', 'c', 'd'] as $name) {
    $slow->capture('u1', $name, ['$feature' => str_repeat('x', 500000)]); // one that has no limit: a request each
}
$slow->flush();
check(count($batches()) <= 2, 'a flush starts no request after its time');
$answer('200');
$slow->flush();
check(count($batches()) >= 2 && $told === [], 'the next one sends the rest');

$answer('503');
$calls = 0;
$loud = null;
$loud = $make(['flushAt' => 1, 'onError' => function () use (&$calls, &$loud): void {
    $calls++;
    $loud->flush();
    $loud->isEnabled('beta', 'u1');
    $loud->capture('u1', 'noted');
    throw new \RuntimeException("the handler's own");
}]);
$loud->capture('u1', 'a');
check($calls === 1 && count($batches()) === 1, 'nothing an error handler does reaches the app or loops');
$answer('200');
$loud->flush();
$batches();

foreach (['' => '503', 'http://127.0.0.1:9' => '200'] as $host => $how) {
    $answer($how);
    $private = $make(['timeout' => 1.0], $host);
    check(!$private->isEnabled('beta', 'user-42', ['role' => 'owner', 'account' => 'acme']) && count($told) === 1, 'the failure is reported');
    check(preg_match('/user-42|owner|acme/', $told[0]) === 0 && str_contains($told[0], '/flags'), 'its text does not name the user');
}
$answer('200');
check(!$make()->isEnabled('beta', 'u1', ['properties' => ['x' => new \stdClass()]]) && count($told) === 1, 'a trait that is no text is an error of onError');

$rethrown = 'function f() { throw new \\DomainException("crash"); } $ol->captureUncaught(); try { f(); } catch (\\Throwable $e) { $ol->captureException($e); ';
$messages = fn (): array => array_map(fn ($e) => $e['properties']['$message'], array_merge(...$batches()));
$run($rethrown . 'throw $e; }');
check($messages() === ['DomainException: crash'], 'an exception reported and thrown again counts once');
$run($rethrown . 'throw new \\LogicException("outer", 0, $e); }');
check($messages() === ['DomainException: crash'], 'and so does one thrown inside another');
$run($rethrown . '} throw new \\DomainException("crash");');
check($messages() === ['DomainException: crash', 'DomainException: crash'], 'another exception with the same message counts too');

$run('$ol->capture("u1", "a"); register_shutdown_function(function () use ($ol) { $ol->capture("u1", "b"); });');
check($names($batches()) === ['a', 'b'], 'what a later shutdown function captures is sent');
$run('$ol->capture("u1", "a");', '-d disable_functions=getmypid');
check($names($batches()) === ['a'], 'a host may disable getmypid()');

if (function_exists('pcntl_fork')) {
    $run('$ol->capture("u1", "parent"); $pid = pcntl_fork(); if ($pid === 0) { $ol->capture("u1", "child"); exit; } pcntl_waitpid($pid, $s);');
    $got = $names($batches());
    sort($got);
    check($got === ['child', 'parent'], 'a forked process sends its own events only');
}

require __DIR__ . '/forget.php';

$threw = false;
try {
    new OpenLens('http://x', '');
} catch (\InvalidArgumentException $e) {
    $threw = true;
}
check($threw, 'requires host and key');

proc_terminate($srv);
unlink($log);
unlink("$log.answer");
unlink("$log.answers");
unlink("$log.forgot");
echo "all passed\n";

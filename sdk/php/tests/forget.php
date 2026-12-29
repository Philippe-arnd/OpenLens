<?php
// Erasing a person (D-300, D-301, D-320): the one call whose outcome the app
// must learn. Run by test.php, with its server.
declare(strict_types=1);

namespace OpenLens {
    // The clock of forget(): it goes forward by what it waits, at once.
    function sleep(int $seconds): int
    {
        $GLOBALS['waits'][] = $seconds;
        return 0;
    }

    function hrtime(bool $asNumber = false): int|float
    {
        return \hrtime(true) + 1_000_000_000 * array_sum($GLOBALS['waits']);
    }
}

namespace {
    use OpenLens\ForgetError;
    use OpenLens\OpenLens;

    $waits = [];
    $eraseToken = 'olt_s3cr3t';
    $forgetful = function (string $host, array $options = []) use ($eraseToken): OpenLens {
        return new OpenLens($host, 'pk_t', $options + ['project' => 'shop', 'eraseToken' => $eraseToken, 'onError' => function (\Throwable $e): void {
            check(false, "the caller has the error, not onError: {$e->getMessage()}");
        }]);
    };
    /** What the server answers from now on. */
    $answers = function (array ...$all) use ($log): void {
        $GLOBALS['waits'] = [];
        file_put_contents("$log.answers", json_encode($all));
        file_put_contents("$log.forgot", '');
    };
    $calls = fn (): array => array_map(fn ($l) => json_decode($l, true), file("$log.forgot"));
    $refusal = function (callable $call): ForgetError {
        try {
            $call();
        } catch (ForgetError $e) {
            return $e;
        }
        check(false, 'it said that the person is erased');
    };
    $host = "http://127.0.0.1:$port";
    $done = [200, [], '{"done":true}'];

    $answers($done);
    $odd = "a/b c?d#e&f=%+é!'()*:;,@$[]";
    $ol = $forgetful("$host/", ['token' => 'olt_w', 'eraseToken' => "$eraseToken\n"]);
    $ol->forget(" $odd ");
    $ol->forget('u1', 'withdraw');
    $got = $calls();
    check(preg_match('#^/api/projects/shop/people/([A-Za-z0-9_.~%-]+)/forget\?reason=leave$#D', $got[0][0], $m) === 1 && rawurldecode($m[1]) === $odd, 'forget: the id is one segment of the path, without the spaces around');
    check($got[1][0] === '/api/projects/shop/people/u1/forget?reason=withdraw', 'forget: it says why');
    check($got[0][1] === "Bearer $eraseToken" && $got[0][2] === '', 'forget: the erase token only');

    $answers([503, ['Retry-After' => '60'], 'later'], [429, ['Retry-After' => '7'], ''], [504, [], ''], $done);
    $forgetful($host)->forget('u1', 'withdraw');
    check(count($calls()) === 4 && count(array_unique(array_column($calls(), 0))) === 1, 'forget: the same call again until it is done');
    check($waits[0] === 60 && $waits[1] >= 7 && $waits[2] >= 1, 'forget: it waits as long as it is asked to');

    foreach ([
        [[400, [], 'no'], 'HTTP 400'],
        [[401, [], 'no'], 'HTTP 401'],
        [[403, [], 'no'], 'HTTP 403'],
        [[404, [], 'no'], 'HTTP 404'],
        [[204, [], ''], 'HTTP 204'],
        [[200, [], '<html>Sign in</html>'], 'not as OpenLens does'],
        [[200, [], '{"done":false}'], 'not as OpenLens does'],
        [[200, [], 'null'], 'not as OpenLens does'],
        [[301, ['Location' => 'https://new.example.com/ol/api/projects/shop/people/u%2F42/forget?reason=leave'], ''], 'a redirect to https://new.example.com/ol: '],
        [[302, ['Location' => 'https://sso.example.com/login/u%2F42'], ''], 'a redirect to https://sso.example.com: '],
        [[307, ['Location' => '/login/u%2F42'], ''], "a redirect to $host: "],
    ] as [$answer, $text]) {
        $answers($answer, $done);
        $e = $refusal(fn () => $forgetful($host)->forget('u/42'));
        check($e->status === $answer[0] && !$e->retryable && str_contains($e->getMessage(), $text), "forget: not done, {$e->getMessage()}");
        check(preg_match('#u(/|%2F)42#', $e->getMessage()) === 0 && count($calls()) === 1, 'forget: asked once, and the id is not in the error');
    }

    foreach ([[503, ['Retry-After' => '60'], ''], [500, [], '']] as $answer) {
        $answers($answer);
        $e = $refusal(fn () => $forgetful($host)->forget('u1'));
        check($e->status === $answer[0] && $e->retryable && count($calls()) > 1 && array_sum($waits) <= 300, "forget: it gives up in the end, {$e->getMessage()}");
    }
    $answers([503, ['Retry-After' => '3600'], '']);
    check($refusal(fn () => $forgetful($host)->forget('u1'))->status === 503 && $waits === [], 'forget: no use to wait for longer than that');

    $waits = [];
    $away = $forgetful('http://127.0.0.1:9');
    $e = $refusal(fn () => $away->forget('u42'));
    check($e->status === 0 && $e->retryable && count($waits) > 1 && array_sum($waits) <= 300, "forget: no answer, {$e->getMessage()}");
    foreach (["{$e->getMessage()}", print_r($away, true)] as $text) {
        check(!str_contains($text, 'u42') && !str_contains($text, $eraseToken), 'forget: neither the id nor the token is shown');
    }
    check($e->getPrevious() === null, 'forget: nor is what PHP said');

    $answers($done);
    foreach ([[''], ['  '], ['u1', 'bye'], ['u1', '']] as $args) {
        $e = $refusal(fn () => $forgetful($host)->forget(...$args));
        check($e->status === 0 && !$e->retryable, "forget: nothing is asked, {$e->getMessage()}");
    }
    foreach (['', " \n", "olt_a\nolt_b", 'olt_é', false] as $bad) { // false: getenv() without the variable
        $e = $refusal(fn () => $forgetful($host, ['eraseToken' => $bad, 'token' => 'olt_w'])->forget('u1'));
        check(str_contains($e->getMessage(), 'eraseToken') && !str_contains($e->getMessage(), 'olt_'), 'forget: nor without its token');
    }
    check($calls() === [], 'forget: no call was made');
}

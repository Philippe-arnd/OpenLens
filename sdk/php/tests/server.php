<?php
// Fake OpenLens for the test, run with `php -S`: records POST bodies in a
// file, and answers /flags with "beta" for admins. The file `$log.answer`,
// when there is one, says how /capture and /flags answer: a status, after how
// many milliseconds, and a body. A 3xx leads to the body when it is an address,
// else to /moved, which answers 200.
$log = getenv('OL_LOG') ?: sys_get_temp_dir() . '/openlens-php-test.jsonl';
[$status, $wait, $body] = explode(' ', is_file("$log.answer") ? (string) file_get_contents("$log.answer") : '200') + [200, 0, '{"accepted":1}'];
$path = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);
if ($path === '/moved') {
    $status = 200;
} elseif ($status[0] === '3') {
    $to = preg_match('#^(https?:/)?/#', $body) === 1 ? $body : '/moved?' . ($_SERVER['QUERY_STRING'] ?? '');
    header("location: $to", true, (int) $status);
}
if ($_SERVER['REQUEST_METHOD'] === 'DELETE') {
    // forget(): `$log.answers` has the answer to each call [status, headers,
    // body] as JSON, the last one given again and again.
    file_put_contents("$log.forgot", json_encode([$_SERVER['REQUEST_URI'], $_SERVER['HTTP_AUTHORIZATION'] ?? '', $_SERVER['HTTP_X_OPENLENS_KEY'] ?? '']) . "\n", FILE_APPEND);
    $answers = json_decode((string) file_get_contents("$log.answers"), true);
    [$status, $headers, $body] = $answers[min(count(file("$log.forgot")), count($answers)) - 1];
    foreach ($headers as $name => $value) {
        header("$name: $value");
    }
    http_response_code($status);
    echo $body;
    return true;
}
if ($_SERVER['REQUEST_METHOD'] === 'POST' && str_starts_with((string) $path, '/check-in/')) {
    // Job check-ins: recorded with their URI; the job `too-fast` is refused.
    file_put_contents($log, json_encode(['key' => $_SERVER['HTTP_X_OPENLENS_KEY'] ?? '', 'check_in' => $_SERVER['REQUEST_URI']]) . "\n", FILE_APPEND);
    http_response_code($path === '/check-in/too-fast' ? 429 : ($status[0] === '3' ? (int) $status : 200));
    echo '{}';
    return true;
}
if ($_SERVER['REQUEST_METHOD'] === 'POST' && str_starts_with((string) $path, '/api/projects/')) {
    // Subscriptions: recorded with what authorises them; the project `closed`
    // refuses, `moved` answers with a redirect.
    file_put_contents($log, json_encode(['subscription' => $path, 'auth' => $_SERVER['HTTP_AUTHORIZATION'] ?? '', 'key' => $_SERVER['HTTP_X_OPENLENS_KEY'] ?? '', 'change' => json_decode(file_get_contents('php://input'), true)]) . "\n", FILE_APPEND);
    http_response_code(str_contains((string) $path, '/closed/') ? 422 : 200);
    if (str_contains((string) $path, '/moved/')) {
        header('location: /elsewhere', true, 302);
    }
    echo '{}';
    return true;
}
if ($path === '/elsewhere') {
    file_put_contents($log, json_encode(['elsewhere' => $_SERVER['HTTP_AUTHORIZATION'] ?? '']) . "\n", FILE_APPEND);
    echo '{}';
    return true;
}
if ($_SERVER['REQUEST_METHOD'] === 'POST') {
    $key = $_SERVER['HTTP_X_OPENLENS_KEY'] ?? '';
    file_put_contents($log, json_encode(['key' => $key, 'body' => json_decode(file_get_contents('php://input'), true)]) . "\n", FILE_APPEND);
    usleep(1000 * (int) $wait);
    http_response_code((int) $status);
    echo $body;
    return true;
}
http_response_code((int) $status);
header('content-type: application/json');
echo json_encode(['flags' => (($_GET['role'] ?? '') === 'admin') ? ['beta'] : []]);
return true;

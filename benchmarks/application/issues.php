<?php
function escape(string $text): string {
    return str_replace('&#039;', '&#39;', htmlspecialchars($text, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8'));
}

function report(): array {
    $text = 'text/plain; charset=utf-8';
    if ($_SERVER['REQUEST_METHOD'] !== 'GET') return [405, $text, 'Use GET'];
    $path = explode('?', $_SERVER['REQUEST_URI'], 2)[0];
    if ($path === '/health') return [200, $text, 'ok'];
    if ($path !== '/issues' && $path !== '/api/issues') return [404, $text, 'Missing'];
    $query = $_SERVER['QUERY_STRING'] ?? '';
    if ($query !== 'state=open' && $query !== 'state=closed') return [422, $text, 'Invalid state'];

    $issues = [
        [1, "Filter <tags> & links", 3, true],
        [2, "Fix 'export'", 5, false],
        [3, 'Read "notes"', 1, true],
        [4, "Résumé → PDF", 8, false],
        [5, "Sort 雪", 2, true],
        [6, "Save A & B", 2, false],
    ];
    $open = $query === 'state=open';
    $api = $path === '/api/issues';
    $count = $points = 0;
    $rows = '';
    foreach ($issues as [$id, $title, $score, $isOpen]) {
        if ($isOpen === $open) {
            $count++;
            $points += $score;
            if (!$api) $rows .= "<li>#$id " . escape($title) . " ($score)</li>";
        }
    }
    if ($api) return [200, 'application/json', '{"count":' . $count . ',"points":' . $points . '}'];
    $viewer = escape($_SERVER['HTTP_X_VIEWER'] ?? 'Guest');
    return [200, 'text/html; charset=utf-8', "<!doctype html><h1>$viewer · $count issues · $points points</h1><ol>$rows</ol>"];
}

[$status, $mime, $body] = report();
http_response_code($status);
header("Content-Type: $mime");
header('Content-Length: ' . strlen($body));
header('Cache-Control: no-store');
header('X-Content-Type-Options: nosniff');
header('Referrer-Policy: no-referrer');
header('Cross-Origin-Resource-Policy: same-origin');
header('Cross-Origin-Opener-Policy: same-origin');
header('Permissions-Policy: camera=(), microphone=(), geolocation=()');
header('X-Frame-Options: DENY');
$csp = "default-src 'none'";
if (str_starts_with($mime, 'text/html')) $csp .= "; frame-ancestors 'none'; form-action 'self'; base-uri 'none'";
header("Content-Security-Policy: $csp");
if ($status === 405) header('Allow: GET');
echo $body;

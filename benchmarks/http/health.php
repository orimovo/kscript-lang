<?php
if ($_SERVER['REQUEST_METHOD'] !== 'GET' || $_SERVER['REQUEST_URI'] !== '/health') {
    http_response_code(404);
    exit;
}
header('Content-Type: text/plain; charset=utf-8');
header('Content-Length: 2');
header('X-Content-Type-Options: nosniff');
header("Content-Security-Policy: default-src 'none'");
echo 'ok';

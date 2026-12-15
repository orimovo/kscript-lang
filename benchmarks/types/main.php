<?php
declare(strict_types=1);

function companyId(int $id): int {
    if ($id < 1 || $id > 99999) {
        throw new RuntimeException("invalid company");
    }
    return $id;
}

function username(string $raw): string {
    $user = strtolower(trim($raw));
    if (!preg_match('/\A@[a-z0-9_][a-z0-9_.-]{1,18}[a-z0-9_]\z/', $user)
        || str_contains($user, '..') || $user === '@admin' || $user === '@root') {
        throw new RuntimeException("invalid username");
    }
    return $user;
}

$inputs = [" @KiM ", "@JoAn_01", "@My.Team-7", "@ABCDEFGHIJKLMNOPQRST"];
$expected = ["kim", "joan_01", "my.team-7", "abcdefghijklmnopqrst"];
$total = 0;
for ($i = 0; $i < 10000; ++$i) {
    $index = $i % 4;
    $rawId = $i + 1;
    $raw = $inputs[$index];
    $company = companyId($rawId);
    $user = username($raw);
    for ($j = 0; $j < 10; ++$j) {
        $name = substr($user, 1);
        if ($name !== $expected[$index]) {
            throw new RuntimeException("unexpected normalization");
        }
        $total += $company + strlen($name) + $j;
    }
}
echo $total, PHP_EOL;

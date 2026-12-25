# Redis and Valkey

Read and write text keys and counters on a Redis-compatible server with `kscript/redis`. It covers a small set of commands and is meant for a trusted server on your own machine or private network.

⚠️ This page is about `kscript/redis` 0.1. Version 0.2 signs in with a password, uses TLS and host names, and has lists. Its address is in `kscript-services.json` and not in `--connect` ([what changes](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-redis/README.md#changes-in-020)).

## Start

Run a disposable Redis or Valkey server, then add the package.

```sh
kscript lib add kscript/redis
```

```kscript
import "kscript/redis" as redis

if not redis.ping() => throw ExampleError "No reply from Redis"

redis.set("greeting", "Hello", ttlSeconds: 60)
echo redis.get("greeting") // "Hello"
redis.delete("greeting")
```

Name the server's address when you run or build the program.

```sh
kscript lock main.kscript
kscript run main.kscript --connect 127.0.0.1:6379 --locked
kscript build main.kscript --out ./demo --locked
./demo --connect 127.0.0.1:6379
```

Without `--connect` the program cannot reach the server. `kscript serve` takes the same flag.

## Commands

| Function | Result |
| --- | --- |
| `ping()` | True when the server answers |
| `get(key)` | The text, or null for a missing key |
| `set(key, value, ttlSeconds)` | Stores the value. With no TTL the key never expires, even if it did before |
| `exists(key)` | True if the key is there |
| `delete(key)` | True if a key was removed |
| `expire(key, seconds)` | Sets an expiry. False for a missing key |
| `increment(key)` | Adds one and returns the new number. A missing key becomes 1 |

## Cache a slow result

```kscript
import "kscript/redis" as redis

fn report(): string => "42 orders"

var cached = redis.get("report:daily")
if cached == null {
    cached = report()
    redis.set("report:daily", cached, ttlSeconds: 300)
}
echo cached
```

## Count requests

```kscript
import "kscript/redis" as redis

let key = "visits:home"
let visits = redis.increment(key)
if visits == 1 => redis.expire(key, 60)
if visits > 100 => echo "Too many requests"
```

These are two separate commands. If the program stops between them, the key never expires. For rate limits shared between workers, use [kscript/shared](cache.md#share-between-workers), which counts in one step.

## Read several keys at once

`ping`, `get` and `exists` can be entries of a `parallel` block. The other functions can write, so the compiler refuses them there with `KS_PARALLEL`.

```kscript
import "kscript/redis" as redis

let page = parallel {
    title: redis.get("page:title"),
    draft: redis.exists("page:draft")
}
echo page.title ?? "Untitled"
```

## Run a server with your app

The [kscript/redis-provider](https://kscript.orimovo.co.uk/docs/lib/redis-provider/) and [kscript/valkey](https://kscript.orimovo.co.uk/docs/lib/valkey/) packages describe a server for a deployment environment. They do not connect to it from your code.

## Limits and permissions

| Topic | Rule |
| --- | --- |
| Address | `--connect` takes one loopback or private IP address and port, not a host name |
| Reach | The grant covers everything at that address. Give it a Redis server only |
| Security | No password (`AUTH`), no TLS. Only the default database. Never use an untrusted network |
| Who can call | Your application's own files |
| Size | Request and reply are each at most 1 MiB |
| Time | Each call has at most five seconds |
| Connections | Each call opens a new one. No pooling, cluster or subscriptions |
| Errors | A server error or bad reply stops the script |

A write that timed out may still have happened. Take care before you repeat `increment`.

Reference: [kscript/redis](https://kscript.orimovo.co.uk/docs/lib/redis/).

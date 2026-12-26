# Caching and rate limits

Keep a result so you do not have to work it out again. `kscript/cache` holds values inside one run of your program, and `kscript/shared` shares values, locks and limits between server workers.

| You need | Use |
| --- | --- |
| Reuse a value within one script or request | `kscript/cache` |
| Keep a value across requests and workers | `kscript/shared` |
| Count requests from a user or address | `kscript/shared` |
| A cache on a Redis server | [Redis](redis.md) |

## Cache within one run

```sh
kscript lib add kscript/cache@rc
```

```kscript
import "kscript/cache" as cache

let now = 1000
let notes = cache.memory()->put("notes:7", "First", now, 5s)

echo notes->lookup("notes:7", 5999) // "First"
echo notes->lookup("notes:7", 6000) // null
```

A store is a value that never changes. `put` and the other changes return a new store, so keep the result. It needs no permissions.

You supply the time as a number of milliseconds. It must never go backwards while the store is in use.

## Common tasks

`remember` adds a value only when the key is missing or expired. Tags let you remove related entries together.

```kscript
import "kscript/cache" as cache

var store = cache.memory(capacity: 64)
let now = 0

store = store->remember("home", "Welcome", now, 1m, tags: ["pages"])
store = store->remember("home", "Replaced", now, 1m)
echo store->lookup("home", now) // "Welcome"

store = store->invalidate("pages")
echo store->lookup("home", now) // null

store = store->put("a", "1", now, 1s)
store = store->forget("a")
store = store->purge(2000)
```

`remember` takes a ready value. If the value is slow to make, call `lookup` first and only make it when you get null.

| Option | Rule |
| --- | --- |
| `capacity` | 1 to 256 entries, 128 by default. A full store drops the entry that expires soonest |
| Key | 1 to 256 characters |
| Value | Text |
| Lifetime | More than zero, at most 365 days |
| Tags | Up to 16 for each entry, 1 to 64 characters each |

## Share between workers

A server gives each connection a fresh VM, so a `kscript/cache` store does not survive to the next request. `kscript/shared` keeps state in a SQLite file, through the `kscript-services` program.

Set it up like [the database](database.md): put the program in a private folder with this `kscript-services.json` beside it.

```json
{"shared": {"path": "/srv/app/data/shared.sqlite"}}
```

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/shared@rc
```

Add `"service": true` to the `kscript/shared` record in `kscript.json`, then run with `--service`.

```sh
kscript lib get
kscript lock main.kscript
kscript serve main.kscript --service /srv/app/bin/kscript-services --locked
```

```kscript service
import "kscript/service" as service
import "kscript/shared" as shared

let page = shared.get("page:home") ?? shared.add("page:home", "rendered", ttl: 1h)
echo page

let address = "192.0.2.1"
let limit = shared.take("login:{address}", limit: 30, per: 1m)
if not limit.allowed => echo "Wait {limit.resetAfter} seconds"

let held = shared.lock("order:42", ttl: 5s, wait: 1s)
if held != null {
    held->save("order:42:summary", "rendered", ttl: 6h)
    held->unlock()
}
```

| Call | Result |
| --- | --- |
| `get(key)` | The value or null |
| `put(key, value, ttl)` | Stores the value |
| `add(key, value, ttl)` | Stores only if the key is empty, and returns what the key holds |
| `forget(key)` | True if something was removed |
| `take(key, limit, per, cost)` | Counts a hit: `allowed`, `remaining`, `resetAfter` |
| `peek(key, limit, per)` | The same without counting |
| `reset(key)` | Clears the count |
| `lock(key, ttl, wait)` | A lease, or null while someone else holds it |
| `timeLeft(key)` | How long the value still lasts, or null |
| `free(key)` | Ends a lease whose holder died |

A lease offers `save`, `extend` and `unlock`. `save` writes only while you still hold it. A plain `put` ignores locks.

For long work take a longer lease and unlock in `finally`:

```
let held = shared.lock("report", ttl: 10m, wait: 30s)
if held != null {
    try { buildReport() } finally { held->unlock() }
}
```

`timeLeft`, `free` and a lease over 60 seconds need `kscript/shared` 0.1.0-rc.2 and `kscript-services` 0.1.0-rc.34.

## Limits and permissions

- Shared values are a cache and can be dropped at any time. Keep important records in a [database](database.md).
- A value or limit window lasts at most 7 days. A lock lasts at most a day, and waiting for one at most an hour.
- State is shared by processes on one machine that use the same file. It is not shared between machines.
- Values are stored as plain text. Do not store secrets.
- Every package with service access can read and change every key. A key prefix is not a boundary.
- A limit is not a substitute for limits at your proxy.
- A request that times out may already have counted a hit or taken a lock.

Reference: [kscript/cache](https://kscript.orimovo.co.uk/docs/lib/cache/) and [kscript/shared](https://kscript.orimovo.co.uk/docs/lib/shared/).

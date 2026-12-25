# Redis and Valkey

Keep values, counters and lists on a Redis or Valkey server with `kscript/redis`. It signs in with a password and uses TLS. A separate program, `kscript-services`, holds the address and speaks to the server.

⚠️ This page is about `kscript/redis` 0.2. It needs a KScript newer than 0.16.0.

## Set up

1. Get the `kscript-services` program for your platform from the [library releases](https://github.com/orimovo/kscript-libraries/releases) and check its checksum.
2. Put `kscript-services.json` in the same private folder, with the address of the server. On Unix use mode 0600.

```json
{ "redis": "redis://127.0.0.1:6379" }
```

3. Add the packages.

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/redis
```

4. In `kscript.json`, add `"service": true` to the record of `kscript/redis`. Then run `kscript lib get`.

## Start

```kscript service
import "kscript/redis" as redis

redis.set("greeting", "Hello", ttl: 1m)
echo redis.get("greeting") ?? "Nothing there"
redis.delete("greeting")
```

```sh
kscript lock main.kscript
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

`--service local` has no Redis address, so name the program of your own folder. `kscript-services check` says whether the server can be reached, and what to change if not.

## Calls

| Call | Result |
| --- | --- |
| `ping()` | True when the server answers |
| `get(key)` | The text, or null |
| `getMany(keys)` | A map with the text of each key that is there, in one step |
| `set(key, value, ttl:, ifAbsent:)` | True when stored. Without `ttl` the key stays. With `ifAbsent: true` only a free key is taken |
| `delete(key)`, `exists(key)` | Whether the key was there |
| `expire(key, ttl)` | Gives a key an end. False for a missing key |
| `timeLeft(key)` | A duration, or null for a missing key or one without an end |
| `increment(key, by:)` | The new number. `by` is 1 unless you give it, and may be negative |
| `append(key, value)` | Adds to the end of a list and returns its length |
| `takeFirst(key)` | Takes the first text out of a list, or null |
| `items(key, from:, limit:)` | Part of a list, 100 texts unless you give a limit, at most 1000 |

## When Redis is away

Each call throws a `RedisError`. A page can go on without its cache.

```kscript service
import "kscript/redis" as redis

fn report(): string => "42 orders"

let kept = redis.get("report:daily") catch redis.RedisError => null
if kept == null { redis.set("report:daily", report(), ttl: 5m) catch redis.RedisError => false }
echo kept ?? report()
```

| `code` | Meaning |
| --- | --- |
| `unavailable` | No answer in time. ⚠️ A write may still have happened, and is not sent again |
| `login` | Wrong user or password |
| `tls` | No safe connection, or a certificate that does not fit the name |
| `cluster` | The server is part of a cluster |
| `configuration` | The address needs TLS, or names a database that is not there |
| `wrong_type` | The key holds another kind of value, or bytes that are not text |
| `limit` | Too large, too many, or no memory left on the server |
| `denied` | No `redis` in the settings, or not allowed for this user or key |
| `failed` | Anything else |

No message holds the address, the password or words of the server.

## Count requests

```kscript service
import "kscript/redis" as redis

let visits = redis.increment("visits:home")
if visits == 1 => redis.expire("visits:home", 1m)
if visits > 100 => echo "Too many requests"
```

These are two commands. If the program stops between them, the key never expires. For rate limits shared between workers, use [kscript/shared](cache.md#share-between-workers), which counts in one step.

## The address

| `redis` in `kscript-services.json` | For |
| --- | --- |
| `"redis://127.0.0.1:6379"` | A server on this machine. `valkey://` means the same |
| `"rediss://user:PASSWORD@host:6380/1"` | Any other server, with TLS. `/1` is the database. Write `@` in a password as `%40` |
| `{"url": "rediss://…", "ca": "/srv/app/ca.pem"}` | A certificate of your own authority |
| `{"url": "…", "name": "shop"}` | Puts `shop:` in front of every key |

Without TLS a public address is refused. A private network without TLS, such as a container network, needs `"privateNetwork": true` beside `redis`.

## Run a server with your app

The [kscript/redis-provider](https://kscript.orimovo.co.uk/docs/lib/redis-provider/) and [kscript/valkey](https://kscript.orimovo.co.uk/docs/lib/valkey/) packages describe a server for a deployment environment. They do not connect to it from your code.

## Limits

| Topic | Rule |
| --- | --- |
| Size | A value has at most 1,000,000 bytes, and a key at most 1,024 |
| `parallel` | Redis calls are refused there with `KS_PARALLEL`. Read many keys with `getMany` |
| Database transactions | Redis is refused while one is open |
| Not here | Publish and subscribe, streams, your own scripts, clusters, Sentinel, a second server |

Coming from 0.1: `--connect` and `"connect": true` are replaced by the settings and `"service": true`, `ttlSeconds: 60` is now `ttl: 60s`, and a failure can be caught.

Reference: [kscript/redis](https://kscript.orimovo.co.uk/docs/lib/redis/).

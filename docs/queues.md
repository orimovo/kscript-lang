# Queues and background jobs

A queue keeps work to do later, such as sending a receipt after a web request. You declare queues and typed jobs in KScript, and a small separate program, `kscript-services`, stores them.

Three libraries work together:

| Library | What it gives you |
| --- | --- |
| [kscript/queue](https://kscript.orimovo.co.uk/docs/lib/queue/) | `queue` blocks and the raw queue functions |
| [kscript/job](https://kscript.orimovo.co.uk/docs/lib/job/) | `job` blocks: a typed payload and its handler |
| [kscript/worker](https://kscript.orimovo.co.uk/docs/lib/worker/) | `worker` blocks that run one job from a queue |

## Set up

Add the packages in this order. Some are preview releases, so they need `@rc`.

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/queue@rc
kscript lib add kscript/csv
kscript lib add kscript/convert
kscript lib add kscript/json@rc
kscript lib add kscript/job@rc
kscript lib add kscript/worker@rc
```

In `kscript.json`, add `"service": true` to the `kscript/queue`, `kscript/job` and `kscript/worker` entries. This lets them call the provider. Then refresh and lock.

```sh
kscript lib get
kscript lock main.kscript
```

Download the `kscript-services` file for your system from the [library releases](https://github.com/orimovo/kscript-libraries/releases) and check it against the release checksum. Put it in a private folder. Beside it, create `kscript-services.json` (mode 0600 on macOS and Linux) with the path of a new database.

```json
{ "jobs": "/srv/app/data/jobs.sqlite" }
```

## A first job

Save this as `main.kscript`.

```kscript service
import "kscript/job" as job
import "kscript/queue" as queue
import "kscript/worker" as worker

type Pages with [int] { min: 1 }

queue Reading(retries: 3, backoff: 30s) {}

job PlanReading(queues: [Reading]) {
    title: string,
    pages: Pages

    fn handle(item: PlanReading): bool {
        echo "Planning {item.title}"
        return item.pages < 500
    }
}

PlanReading->dispatch(title: "Dune", pages: 412)

let outcome = worker(queue: Reading, jobs: [PlanReading]) { }
echo "{outcome.status}"
```

Run it with the provider's absolute path.

```sh
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

`dispatch` stores the job. The `worker` block takes one job, runs its `handle` and removes it if the handler returns `true`. Without `--service` the run fails with `KS_GRANT`.

The compiler checks each dispatch. A wrong type is `KS_TYPE`, an unknown field is `KS_LABEL` and a broken limit such as `pages: 0` is `KS_REFINEMENT`.

## Common tasks

### Delay a job or avoid duplicates

```
PlanReading->dispatch(title: "Emma", pages: 300, delay: 5m)
PlanReading->dispatch(title: "Emma", pages: 300, key: "plan-emma")
```

While a job with the same `key` is still outstanding, a repeat dispatch does not add another. If a job lists several queues, `on: Mail` picks one. The first in the list is the default.

### Keep a worker running

Write the `worker` block at the top level of your entry file, not inside a function.

```kscript more
for turn in 0..100 {
    let outcome = worker(queue: Reading, jobs: [PlanReading]) { }
    if outcome.status == worker.Status.idle => break
}
```

A worker waits for work, then gives up after `maxIdlePolls` checks (default 240, 250 ms apart) and reports `idle`. The loop above then ends. Use a service manager to start it again.

To cap the whole run, add `--deadline SECONDS` (1 to 900).

To split the producer and the worker, put the second file in the same project. Run `kscript lock worker.kscript` once, then both start with `--locked`. [One lock](packages.md#one-lock-for-a-project) lists the packages of each.

### Retries and dead letters

| Outcome | Meaning |
| --- | --- |
| `done` | The handler returned `true` |
| `retried` | It returned `false`, threw, or the payload was invalid. It waits for `backoff` |
| `deadLettered` | The last attempt failed and the queue has a `deadLetter` queue |
| `idle` | Nothing to do |

```
queue Dead {}
queue Reading(retries: 3, backoff: 30s, lease: 60s, deadLetter: Dead, labels: {team: "books"}) {}
```

`outcome.code` says why: `rejected`, `failed`, `threw` or `unclaimed`. The dead-letter record holds the payload, the attempt count and the error type, never the error message. Without `deadLetter`, the queue keeps the job as failed.

| Queue option | Default | Meaning |
| --- | --- | --- |
| `retries` | 3 | Attempts, 1 to 100 |
| `backoff` | 30s | Wait before a retry |
| `lease` | 60s | How long a taken job is reserved |
| `deadLetter` | none | Queue that receives failures |
| `labels` | none | Up to eight entries, copied into the dead letter |
| `driver` | `service` | The only choice. Where the jobs are kept is up to `kscript-services.json`: a file, PostgreSQL, or Redis and Valkey from `kscript-services` 0.1.0-rc.21 ([choose one](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#where-jobs-are-kept)) |

### Look at failed jobs

```kscript more
for id in queue.failedIds("reading") {
    let failure = queue.inspectFailed("reading", id)
    if failure != null { echo "Job {id}: {failure?.attempts} attempts" }
}
```

`queue.retryFailed(name, id)` tries again, `queue.forgetFailed(name, id)` deletes, and `queue.pruneFailed(name, olderThan: 7d)` deletes old failures. Nothing deletes them automatically. `queue.stop(name)` pauses managed workers and `queue.resume(name)` allows new ones.

### Test without a queue

```kscript more
let sent = job.fake()->record(PlanReading, {title: "Dune", pages: 3}, delay: 5m)
assert(sent->count(PlanReading) == 1)
```

Put `assert` checks in a file ending `.test.kscript` and run `kscript test`. Use this to test the code that dispatches. It records the job and stores nothing.

### Plain text queues

Without job blocks, `queue.enqueue` stores a string and `queue.reserve` takes it. Call `queue.ack(job)` when the work is done or `queue.retry(job, delaySeconds: 30)` to try again. See the [library reference](https://kscript.orimovo.co.uk/docs/lib/queue/).

## Limits and safety

| Rule | Detail |
| --- | --- |
| Delivery | At least once. A slow or crashed worker means a job can run twice, so make handlers safe to repeat |
| Job payload | Up to 8,000 characters and 32 fields. Raw queue payloads up to 64 KiB |
| Jobs per worker | Up to 16 |
| Handlers | A `job` handler cannot read files or environment variables (`KS_GRANT`). For work that needs a key, use a [plain text queue](mail.md#send-in-the-background) |
| Secrets | Payloads are stored as plain text. Never put keys or passwords in them. A job cannot carry a `hidden` field |
| Access | `"service": true` allows every operation enabled in the provider. Use a separate provider for unrelated apps |

See also [Scheduling](scheduling.md), [Mail](mail.md) and [Security](security.md).

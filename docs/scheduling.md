# Scheduling

KScript can queue a job on a fixed interval, using the clock of the queue provider. There is no cron syntax and no calendar times such as "every Monday at 9".

Scheduling builds on [queues](queues.md). Set up the packages and `kscript-services` as described there.

## The simplest schedule

`->schedule` on a job queues it at most once per interval.

```kscript service
import "kscript/job" as job
import "kscript/queue" as queue
import "kscript/worker" as worker

queue Reports {}

job Summary(queues: [Reports]) {
    title: string

    fn handle(item: Summary): bool {
        echo "Writing {item.title}"
        return true
    }
}

let queued = Summary->schedule(title: "Daily summary", every: 24h)
if queued != null { echo "Queued job {queued}" }

let outcome = worker(queue: Reports, jobs: [Summary], maxIdlePolls: 1) { }
echo "{outcome.status}"
```

Run it with the provider.

```sh
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

The first call queues a job straight away. Later calls return `null` until the interval has passed **and** the previous job has finished. So runs never pile up.

KScript does not stay running to do this. Start the script often with your system's timer (cron, a systemd timer or Task Scheduler). The interval decides whether a new job is queued.

## Keep the scheduler running in KScript

To avoid an external timer, use `queue.runSchedule`. It checks again and again in one process.

```kscript service
import "kscript/queue" as queue

let count = queue.runSchedule("reports", "summary", "generate-summary", everySeconds: 3600)
echo "Queued {count} jobs"
```

This works with plain text jobs, so read them with `queue.reserve` or a `queue.worker`. The arguments are the queue, a task name and the payload.

| Option | Default | Range |
| --- | --- | --- |
| `everySeconds` | required | 1 to 2,592,000 (30 days) |
| `maxAttempts` | 3 | 1 to 100 |
| `pollMilliseconds` | 1000 | 10 to 1000 |
| `maxTicks` | 3600 | 1 to 86400 |

It returns after `maxTicks` checks or when the queue is stopped. With the defaults that is about an hour, so have a service manager restart it. `--deadline` can stop the whole run after up to 900 seconds.

`queue.schedule(queueName, task, payload, everySeconds:)` is the single check behind it. It returns the new job ID or `null`.

## Delay one job instead

For "do this once, later", delay the dispatch. No schedule is needed.

```
Summary->dispatch(title: "Reminder", delay: 2h)
```

The longest delay is 30 days.

## Rules to know

- Each queue and task has one schedule record. A job uses its own name as the task, so two schedules of the same job on the same queue share that record.
- A queued, running, delayed or failed job blocks the next one. Clear a failed job with `queue.retryFailed`, `queue.forgetFailed` or `queue.pruneFailed`.
- A changed interval applies after the next successful queueing.
- A late check queues one job, not the missed ones.
- A job can run twice if a worker crashes. Make the work safe to repeat.
- `queue.stop(name)` halts `runSchedule` until you call `queue.resume(name)` and start it again. A direct `schedule` call is not blocked.

## Permissions

Scheduling needs the same `"service": true` grants and `--service` flag as [queues](queues.md). Without them the call fails with `KS_GRANT`.

Reference: [kscript/queue](https://kscript.orimovo.co.uk/docs/lib/queue/) and [kscript/job](https://kscript.orimovo.co.uk/docs/lib/job/).

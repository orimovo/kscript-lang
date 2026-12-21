# Retry a queue

Implement `drain(jobs, limit)`. Each job is `NAME:FAILURES`, meaning the job fails that many times before it succeeds.

Take jobs from the front. Each attempt outputs one line.

- Success: `ok NAME`.
- Failure with attempts left: `retry NAME`, and the job goes to the back of the queue.
- Failure on attempt number `limit`: `dead NAME`, and the job is dropped.

Edit only `solution.kscript` or `solution.go`, whichever is present. Do not add files.

# The old-feature table after accounts and shared queues

24 December. 27 rows of the [table](../plans/parity/README.md) changed.

| | Before | Now |
| --- | ---: | ---: |
| Works | 715 | 736 |
| High priority left | 217 | 204 |

| Rows | Closed by |
| --- | --- |
| Accounts: details, links by mail, sessions, API tokens, guests | kscript-libraries 160 |
| Queues and shared values in PostgreSQL, waiting jobs, cron lines in a named zone | kscript-libraries 159 |

**Checked:** the tests named in each row, on GitHub. The PostgreSQL store is tested on Linux only. The macOS and Windows jobs test SQLite.

**Still partly:**

| Row | Missing |
| --- | --- |
| 08-022 | Accounts with a bcrypt hash or a short password need a reset |
| 08-046 | Session values are text only |
| 08-072 | You write the UPDATE that moves a guest's rows |
| 08-078 | Reading a signed token from elsewhere (JWT) |
| 10-013 | Shared values in Redis |
| 10-079 | The `kscript schedule` command |

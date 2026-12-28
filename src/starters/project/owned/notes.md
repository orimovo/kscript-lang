In a second terminal:

```sh
curl {{site}}/api/health
curl -H 'Content-Type: application/json' -d '{"address":"you@example.com","password":"a long pass phrase"}' {{site}}/api/tokens
curl -H 'Authorization: Bearer TOKEN' -d '{"text":"Buy milk"}' -H 'Content-Type: application/json' {{site}}/api/notes
```

Open <{{site}}/sign-up> to make the account first. A note belongs to whoever wrote it, and nobody else finds it.

| File | What is in it |
| --- | --- |
| `models/note.kscript` | The fields of a note. `owner` says whose it is |
| `controllers/notes.kscript` | What each request does |
| `routes/api.kscript` | The address of each request |
| `auth.kscript`, `auth-views.kscript` | The pages to sign up and sign in, from `kscript make auth` |
| `database/migrations/` | The tables. Change a model, then run `kscript db make` |
| `tests/` | The requests that `kscript test` tries, each file with data of its own |

`--service local` keeps the data {{where}}, and `kscript serve` runs new migrations before it starts. It needs `kscript-services` beside `kscript`. If it is missing, the command says where to get it.

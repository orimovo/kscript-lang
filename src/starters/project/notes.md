In a second terminal:

```sh
curl {{site}}/api/health
curl {{site}}/api/{{path}}
curl -H 'Content-Type: application/json' -d '{"text":"Buy milk"}' {{site}}/api/{{path}}
```

| File | What is in it |
| --- | --- |
| `models/note.kscript` | The fields of a note |
| `controllers/notes.kscript` | What each request does |
| `routes/api.kscript` | The address of each request |
| `policies/note.kscript` | Who may do what. Now anyone may change everything |
| `database/migrations/` | The tables. Change a model, then run `kscript db make` |
| `tests/` | The requests that `kscript test` tries, each file with data of its own |

`--service local` keeps the data {{where}}, and `kscript serve` runs new migrations before it starts. It needs `kscript-services` beside `kscript`. If it is missing, the command says where to get it.

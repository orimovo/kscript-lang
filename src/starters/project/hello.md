In a second terminal:

```sh
curl {{site}}/api/health
curl {{site}}/api/{{path}}
```

| File | What is in it |
| --- | --- |
| `routes/api.kscript` | The address of each request |
| `controllers/hello.kscript` | What a request does |
| `tests/` | What `kscript test` tries |

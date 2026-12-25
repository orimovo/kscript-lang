```sh
kscript test --service local
kscript serve --service local \
  --docker "$(realpath "$(command -v docker)")" --pass-env DATABASE_PASSWORD
```

The second command starts PostgreSQL in Docker, with the password that is in
`.env`, and then the project. Both stop together and the data stays. For a
PostgreSQL of your own write its address in `.env` and `external: true` in
`environments/local.kscript`.


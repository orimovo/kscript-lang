```sh
kscript test --service local
kscript serve --service local \
  --docker "$(realpath "$(command -v docker)")"{{pass}}
```

The second command starts {{title}} in Docker, with what is in `.env`, and then
the project. Both stop together and the data stays. For a {{title}} of your own
write its address in `.env` and `external: true` in `environments/local.kscript`.

# Follow-ups to the queue name of an environment

After orimovo/kscript-lang#619:

- `kscript queue` takes no `--env`, for any environment. The docs now say so
  and give the way there: `KSCRIPT_ENV`.
- A queue name that starts with `kscript-services` is refused, as the service
  keeps files under that name.
- A note says when `config({jobs: ..})` is not used: with `--service FILE`, and
  on a deployment of a run environment.

`tests/local_service.rs` covers the refusal and the note of `--service FILE`.
The note of a deployment and the `KSCRIPT_ENV` way were tried once by hand with
a real `kscript-services`.

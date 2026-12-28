# Strict leaves out the acting user

28 December 2026. A policy with `strict: true` covered every type that one of its
abilities takes, the signed-in user too. So the routes of `kscript/auth` were
refused once a model had a strict policy, and a project that `kscript make` had
written did not check (`tests/new_projects.py` of kscript-libraries).

Decided by the user, as relayed by the parity lead: strict leaves out the
`auth.User` of `kscript/auth` that stands first in an ability after the context,
and nothing else ([rule](../docs/language.md)).

Checked: `make_fields::a_strict_model_covers_its_routes_and_not_the_sign_in_pages`
with the released catalogue, which fails without the change; unguarded routes
that take the model, alone or with the user, are still refused. `--test it --
make policy`. Not checked: macOS and Windows.

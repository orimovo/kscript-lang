# The last two starters without paths, and a health answer that tells the truth

- `make app --web` and `--issues` write their `kscript/` lines without a path
  where this computer's lists name every version, and bring folders where one is
  missing or the build has no publisher key.
- In a full-stack project with sign-in, `/api/health` answered 200 while every
  page answered 500, when `http.origin` was missing. It now answers 500 then,
  with `NoSiteAddress` and the reason in the log. It asks only `request.site`,
  which is null exactly then: no call to another service, and developing with
  `--env dev` or `local` stays healthy. `kscript test` runs in neither, so there
  health is 500 as the pages are.

Checked: `make`, `projects` and `issues_starter` tests, the two starter tests,
and by hand on Linux with a build that has the publisher's key: both starters
check and test with pinned lines; the served full-stack starter answered 200
for `local` and `dev` without an origin, 500 for `none`, 200 with an origin.

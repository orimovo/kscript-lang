# The catalogue pin is raised by itself again

The watch starts Catalogue compatibility with the workflow token, and GitHub sends no `workflow_run` event for such a run, so no results were handled: no raise and no issue. The watch now dispatches the results workflow with the id of that run once it has ended. The raise also writes `site/kscript.lock` again, in a job that may only read. No new secret or permission.

Check: tools/test_catalogue_watch.py, run by `python3 -B tools/check.py`. The workflows themselves have not run yet: they run from `main`.

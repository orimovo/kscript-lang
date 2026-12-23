**23 December · the release starts the docs workflow (unreleased, CI).** GitHub starts no workflow for a tag that a workflow made, so `docs.yml` had never run for a release. The last job of Cut release now starts it on the new tag. It is the only release job with `actions: write`.

| Rule | Check |
| --- | --- |
| A dispatched run builds, translates and deploys on a `v*` tag only | `tools/test_publish_release.py` |
| The tag's commit is on main, or is exactly main plus its version bump, made again by main's own script | [require_released_commit.sh](../tools/require_released_commit.sh), same tests |

Open: the first real release has to show it. The site deployment job of #280 needs the same two conditions.

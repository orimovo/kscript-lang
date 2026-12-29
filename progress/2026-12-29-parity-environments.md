# Two rows about environments were there already

14-037: `kscript test` has an environment of its own, `test`, from `environments.test` and `.env.test`. Tried with the released 0.20.0 and `kscript/settings` of `catalog/1262.1`, and covered by `tests/settings.rs`. A test cannot be given another environment's name, and nothing was added for that.

15-117: a provider folder for each environment keeps its own queue connections and failed jobs. New test in orimovo/kscript-libraries#455, passed with 0.20.0.

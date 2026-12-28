# Say what `--deadline` and `--steps` take

`kscript run main.kscript --deadline 3s` answered `KS_GRANT` with the words of
a missing right. The code stays, and the message now says that `--deadline`
takes whole seconds, or that `--steps` takes a whole number.

`tests/budgets.rs` covers both. `--memory` and the flags of `serve` keep their
own messages.

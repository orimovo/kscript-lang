# The password test waits for its own typing

`typing_shows_again_however_a_password_ends` failed once on Linux ([51713807987](https://github.com/orimovo/kscript-lang/actions/runs/51713807987)): the terminal showed `Password? pw` after SIGTERM.

| | |
| --- | --- |
| Cause | `tests/support/person.py` typed and sent the signal in the same moment. Linux hands typing to a terminal from another thread, so the letters arrived after the program had ended and the terminal showed typing again |
| The program | Did what it should: typing is hidden while it asks, and shows afterwards |
| Change | The test waits 0.2 seconds between the typing and the signal |

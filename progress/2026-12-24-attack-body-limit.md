# The hostile-traffic test uses the new body limit

`kscript/http` in `catalog/568.2` takes 917,504 bytes of body, before it was 524,288 ([HTTP limits](../docs/http.md)). `oversized_input_is_refused` still sent 600,000 bytes and expected 413, so the compatibility run failed and proposed no catalogue. It now sends 920,000 bytes, which is above both limits.

| `tests/attacks/attacks.py --only oversized`, macOS arm64 | `catalog/560.1` | `catalog/568.2` |
| --- | --- | --- |
| Before | Passes in CI | Fails, 400 in place of 413 |
| Now, targets `build` and `vm` | Passes | Passes |

Not run here: the whole suite, and the cases with a database. CI runs them.

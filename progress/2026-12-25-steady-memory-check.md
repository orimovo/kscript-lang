# The memory check hardly depends on the machine

`tools/deployed.py` limited the resident peak. That number also counts pages of the program file and of shared libraries, and the system decides how many of them it reads ahead.

| Commit | Run | Starter peak | Limit |
| --- | --- | ---: | ---: |
| `91b3abe0` | [51710123413](https://github.com/orimovo/kscript-lang/actions/runs/51710123413) | 4,020 KiB | 4,149 KiB |
| `91b3abe0` | [51710203750](https://github.com/orimovo/kscript-lang/actions/runs/51710203750) | 4,180 KiB, failed | 4,149 KiB |

The check now limits two figures instead, each at 10% over its baseline:

| Figure | What it is | Seven starts of the starter |
| --- | --- | --- |
| `ownKiB` | The peak without pages of files | 444 to 452 KiB |
| `bytes` | The size of the program | The same each time |

The resident peak is still reported. A new shared library or a file that the program maps shows only there.

| Smallest of seven starts, KiB | Main `a3d81ae2` | Main `2e92c8c9`, the baseline |
| --- | ---: | ---: |
| Starter, `--fast` | 444 | 448 |
| Issues, `--fast` | 488 | 488 |
| Starter, `--native` | 348 | 344 |
| Issues, `--native` | 384 | 380 |

Runs: [51711249522](https://github.com/orimovo/kscript-lang/actions/runs/51711249522), [51711252534](https://github.com/orimovo/kscript-lang/actions/runs/51711252534), [51713807987](https://github.com/orimovo/kscript-lang/actions/runs/51713807987) and [51713801191](https://github.com/orimovo/kscript-lang/actions/runs/51713801191).

Open: the second run also shows that a program of `--native` needs 24% more instructions to start than its baseline (656,907 against 527,381). This change does not touch that. The file of a native program grew by 23% between `5f36371f` and `a3d81ae2`, from 1,918,880 to 2,361,680 bytes, and its baseline includes that.

Check: `python3 -B -m unittest discover -s tools -p test_growth.py`

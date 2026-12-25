# The memory check no longer depends on the machine

`tools/deployed.py` limited the resident peak. That number also counts pages of the program file, and the system decides how many of them it reads ahead.

| Commit | Run | Starter peak | Limit |
| --- | --- | ---: | ---: |
| `91b3abe0` | [51710123413](https://github.com/orimovo/kscript-lang/actions/runs/51710123413) | 4,020 KiB | 4,149 KiB |
| `91b3abe0` | [51710203750](https://github.com/orimovo/kscript-lang/actions/runs/51710203750) | 4,180 KiB, failed | 4,149 KiB |

The check now limits two figures instead, each at 10% over its baseline:

| Figure | What it is | Seven starts of the starter |
| --- | --- | --- |
| `ownKiB` | The peak without pages of files | 444 to 452 KiB |
| `bytes` | The size of the program | The same each time |

The resident peak is still reported. The baselines of both figures come from main `a3d81ae2`: [51711249522](https://github.com/orimovo/kscript-lang/actions/runs/51711249522) and [51711252534](https://github.com/orimovo/kscript-lang/actions/runs/51711252534).

Open: the second run also shows that a program of `--native` needs 24% more instructions to start than its baseline (654,314 against 527,381). This change does not touch that.

Check: `python3 -B -m unittest discover -s tools -p test_growth.py`

# The body order of the cost check takes the middle of three counts

**Change.** `tools/deployed.py` counts each request body size three times and takes the median. The limit (1.35), the sizes and every other figure are unchanged. The user chose this.

**Why.** `body order` failed `cost` on kscript-libraries main at 1.53. The same binary gave 0.94 to 1.58 over 18 local runs. One count is sometimes 150,000 to 250,000 instructions below the usual one, and when that happens to the middle size the order rises past the limit.

**Check.** `python3 -B tools/test_growth.py`: one stray count no longer decides a figure.

**Measured.** 20 rounds of three counts per size, linux-x64, valgrind, the starter built with `--fast`. The order from the first count alone was over 1.10 as usual and reached 1.33 and 1.59. From the median it was 0.96 and 1.58.

**Gap.** The median does not remove the failure. In one round of 20, two of the three counts of the middle size were low, and the order was 1.58. The stray counts that matter are low ones, so the largest of three would need all three to be low. That was not chosen or changed. Why a count is low is not known. CI machines were not measured.

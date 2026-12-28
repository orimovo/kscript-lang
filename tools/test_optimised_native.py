"""The optimised suite must cover both original inventories on every platform."""
import json
from pathlib import Path
import re
import unittest

from optimised_native import estimates


class OptimisedNativeTests(unittest.TestCase):
    def test_weights_follow_the_live_inventory(self):
        slow = "kscript::it::bare_updates::a_result_that_could_not_be_the_receiver_is_dropped"
        for platform in ("linux", "darwin", "win32"):
            with self.subTest(platform=platform):
                inventory = [slow, "new"]
                cold = estimates("default", inventory, {}, platform)
                self.assertGreater(cold[slow], cold["new"])
                warm = estimates("default", inventory, {slow: 0, "removed": 88}, platform)
                self.assertEqual(warm, {slow: 0, "new": cold["new"]})
                self.assertGreater(estimates("host", ["new"], {}, platform)["new"], 0)

    def test_worker_indices_match_the_plan(self):
        workflow = (Path(__file__).resolve().parents[1] / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
        native = workflow.split("\n  optimised-native:\n")[1]
        producer, workers = native.split("\n  native-worker:\n")
        workers, verify = workers.split("\n  native-verify:\n")
        self.assertNotIn("KSCRIPT_TEST_NO_OPT", native)
        self.assertNotIn("KSCRIPT_TEST_BATCH", native)
        self.assertIn("os: &native-platforms [ubuntu-24.04, windows-2022, macos-15]", producer)
        self.assertIn("suite: &native-suites [default, host]", producer)
        self.assertIn("cargo nextest archive --locked --archive-file tests.tar.zst\n", producer)
        self.assertIn("tests.tar.zst --features host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests\n", producer)
        self.assertIn('KSCRIPT_REQUIRE_RELEASED_CATALOGUE: "1"', workers)
        self.assertIn("os: *native-platforms", workers)
        self.assertIn("suite: *native-suites", workers)
        counts = re.search(r"matrix.suite == 'default' && (\d+) \|\| (\d+)", producer).groups()
        indices = json.loads(re.search(r"shard: (\[.*\])", workers)[1])
        for suite, count in zip(("default", "host"), counts):
            excluded = re.findall(r"suite: " + suite + r", shard: (\d+)", workers)
            self.assertEqual([i for i in indices if str(i) not in excluded], list(range(int(count))))
        self.assertIn("needs: [optimised-native, native-worker]", verify)
        self.assertIn("matrix: *native-matrix", verify)
        self.assertLess(verify.index("optimised_native.py verify"), verify.index("actions/cache/save"))

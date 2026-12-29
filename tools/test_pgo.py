from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import pgo


class TrainingTest(unittest.TestCase):
    def test_programs_are_files_of_this_checkout_that_no_timed_budget_uses(self):
        for name in pgo.TRAINING:
            with self.subTest(name=name):
                path = pgo.ROOT / name
                self.assertTrue(path.is_file() and not path.is_symlink())
                self.assertTrue(path.resolve().is_relative_to(pgo.ROOT / "examples"))
                self.assertFalse(name.startswith(("examples/bench/", "benchmarks/types/")))

    def test_a_training_run_sees_only_its_own_folder_of_the_environment(self):
        with patch.object(pgo.subprocess, "run") as run:
            pgo.train(Path("kscript"), Path("scratch"))
        self.assertEqual(run.call_count, 2 * len(pgo.TRAINING))
        for call in run.call_args_list:
            self.assertEqual(sorted(call.kwargs["env"]), ["HOME", "LLVM_PROFILE_FILE"])
            self.assertTrue(call.kwargs["check"])

    def test_the_command_is_built_to_count_then_built_with_those_counts(self):
        with tempfile.TemporaryDirectory() as tmp:
            steps = []

            def run(command, **_):
                if command[1] == "merge":
                    Path(command[command.index("-o") + 1]).write_bytes(b"counts")

            with patch.object(pgo, "profdata", return_value="llvm-profdata"), \
                    patch.object(pgo, "train", side_effect=lambda *_: steps.append("train")), \
                    patch.object(pgo, "cargo", side_effect=lambda t, d, f: steps.append((d, f))), \
                    patch.object(pgo.subprocess, "run", side_effect=run):
                pgo.build("x86_64-unknown-linux-musl", tmp)
            count, train, final = steps
            folder = Path(tmp).resolve()
            self.assertEqual((count, train), ((folder / "pgo/count", "-Cprofile-generate"), "train"))
            self.assertEqual(final[0], folder)
            used = Path(final[1].removeprefix("-Cprofile-use="))
            self.assertEqual((used.parent, used.read_bytes()), (folder / "pgo", b"counts"))


if __name__ == "__main__":
    unittest.main()

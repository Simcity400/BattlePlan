"""Every file with tests belongs to one machine, and the machines have about the same to do."""
import unittest

import shares

ROOT = shares.SECONDS.parents[2]


class Shares(unittest.TestCase):
    def test_every_file_is_in_one_share_whatever_is_known_of_it(self):
        files = [f"pkg/{at:03}_tests.blood" for at in range(97)]
        for seconds in ({}, {(files[0], "x"): {"linux": 500.0, "windows": 1.0}}, {(files[at], "x"): {"linux": float(at), "windows": 0.0} for at in range(97)}):
            for count in (1, 2, 7):
                for target in ("linux", "windows"):
                    parts = [shares.share(reversed(files), target, at, count, seconds) for at in range(1, count + 1)]
                    self.assertEqual([file for part in parts for file in part], files)

    def test_no_machine_is_without_a_file(self):
        for slow in range(5):
            files = [f"pkg/{at}_tests.blood" for at in range(5)]
            seconds = {(files[slow], "x"): {"linux": 900.0, "windows": 0.0}}
            for count in range(1, 6):
                parts = [shares.share(files, "linux", at, count, seconds) for at in range(1, count + 1)]
                self.assertEqual([file for part in parts for file in part], files)
                self.assertTrue(all(parts), (slow, count, parts))
        slowest = max(shares.known().items(), key=lambda one: one[1]["windows"])[0][0]
        self.assertEqual(shares.machines([slowest], "windows", 7), 1)

    def test_slow_files_are_spread(self):
        files = [f"pkg/{at:02}_tests.blood" for at in range(40)]
        seconds = {(file, "x"): {"linux": 20.0, "windows": 0.0} for file in files[30:34]}
        slow = [sum((file, "x") in seconds for file in shares.share(files, "linux", at, 4, seconds)) for at in range(1, 5)]
        self.assertEqual(sum(slow), 4)
        self.assertLessEqual(max(slow), 2)

    def test_a_test_that_waits_fills_no_machine(self):
        files = [f"pkg/{at}_tests.blood" for at in range(8)]
        listed = shares.known("90.0w 90.0w pkg/0_tests.blood waits\n90.0 90.0 pkg/1_tests.blood works\n")
        self.assertEqual([listed["pkg/0_tests.blood", "waits"]["waits"], listed["pkg/1_tests.blood", "works"]["waits"]], [True, False])
        heavy = shares.weights(files, "linux", listed)
        self.assertTrue(heavy[0] < 1 < heavy[1])

    def test_whoever_compiles_the_app_gets_fewer_tests(self):
        files = sorted([f"pkg/app/{at:02}_tests.blood" for at in range(4)] + [f"pkg/map/{at:02}_tests.blood" for at in range(36)])
        seconds = {(file, "x"): {"linux": 12.0, "windows": 12.0} for file in files}
        first, second = (shares.share(files, "linux", at, 2, seconds) for at in (1, 2))
        self.assertEqual(first + second, files)
        self.assertAlmostEqual(len(second) - len(first), shares.BUILD_APP / (12.2 / shares.PROCESSORS + shares.BUILD_FILE), delta=1, msg="the app's compile is worth so many tests")
        everywhere = [f"pkg/app/{at:02}_tests.blood" for at in range(20)] + files[4:24]
        seconds = {(file, "x"): {"linux": 12.0, "windows": 12.0} for file in everywhere}
        self.assertEqual(len(shares.share(everywhere, "linux", 1, 2, seconds)), 20, "two machines never compile the app where one can")

    def test_the_list_is_read_and_most_of_it_is_there(self):
        known = shares.known()
        there = sum((ROOT / file).is_file() and f'test "{name}"' in (ROOT / file).read_text(encoding="utf-8") for file, name in known)
        self.assertGreater(there, len(known) // 2, "test-seconds.txt is out of date")


if __name__ == "__main__":
    unittest.main()

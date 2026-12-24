"""Runs the Blood side of this comparison and says for each part how many lines both sides wrote and where they first
differ (Python 3.11+). It is B1's comparison with the parts of blood/parity/W1.toml.

usage: python blood/apps/parity/W1/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that reference.py filled. PROGRAM is a built Blood side; without it tools/blood.py builds and runs one.
"""
from pathlib import Path
import sys
import tomllib

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "B1"))
import compare

compare.PARTS = [case["part"] for case in tomllib.loads((HERE.parents[2] / "parity/W1.toml").read_text(encoding="utf-8"))["case"]]
compare.BLOOD = [*compare.BLOOD[:-2], "parity.w1.main", "--"]
compare.__doc__ = __doc__
sys.exit(compare.main(sys.argv[1:]))

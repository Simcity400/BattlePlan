"""Writes pkg/record/derive/frame/tabled.blood: which table the rows of each type belong to. A type that several tables share is
left out: whoever reads those names the table. --check compares instead."""
import collections, pathlib, re, sys
root = pathlib.Path(__file__).resolve().parents[2] / "pkg/record"
text = (root / "tables/rows.blood").read_text("utf-8")
cases = re.findall(r"^    (\w+)\(Vec<([\w.]+)>\)$", text[: text.index("\n}\n")], re.M)
out = ["/// Which table the rows of each type belong to. Written by blood/parity/R7/tabled.py.", "namespace record.derive", ""]
users = collections.Counter(row for _, row in cases)
for table, row in cases:
    if users[row] == 1:
        out.append(f"impl Tabled for {row} {{ fn table() -> record.tables.Table {{ .{table} }} }}")
made, place = "\n".join(out) + "\n", root / "derive/frame/tabled.blood"
if "--check" in sys.argv:
    sys.exit(0 if place.read_text("utf-8") == made else "tabled.blood is not what tabled.py writes")
place.write_text(made, "utf-8", newline="\n")
print(len(cases), "tables")

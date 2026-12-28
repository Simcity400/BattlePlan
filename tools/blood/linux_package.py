"""Linux inputs shared by both generations of the packer."""
import os
from pathlib import Path

from check_support import workspace

LOCAL_DXC = workspace(Path(__file__).resolve().parents[2]) / "build" / "dxc.tar.gz"
BLOOD_LINUX_SHADER_COMPILER = (
    os.environ.get("BATTLEPLAN_LINUX_DXC_URL") or LOCAL_DXC.as_uri(),
    "0ce443fe1f64114bfe227980089691e8bf377f2172f8eb466aa9ac978ec6108c",
    "lib/libdxcompiler.so",
    "da6ca91e94ee84e0fefd19bb3e48695cfc51eafcd72eceb5512d1cb8cc0d9cc9",
)

T64_ALTERNATIVES = {"libasound2t64": "libasound2"}


def portable_clause(clause):
    """Keep Ubuntu 24.04 t64 shlibdeps installable on Ubuntu 22.04 and Debian 12 via versioned alternatives."""
    alternatives = [part.strip() for part in clause.split("|") if part.strip()]
    present = {part.split(" ", 1)[0] for part in alternatives}
    out = []
    for part in alternatives:
        out.append(part)
        pkg, _, constraint = part.partition(" ")
        fallback = T64_ALTERNATIVES.get(pkg)
        if fallback and fallback not in present:
            out.append(f"{fallback} {constraint}" if constraint else fallback)
            present.add(fallback)
    return " | ".join(out)


def merged_depends(linked, loaded):
    clauses = [portable_clause(item.strip()) for item in linked.split(",") if item.strip()]
    names = {alt.strip().split(" ", 1)[0] for clause in clauses for alt in clause.split("|") if alt.strip()}
    def satisfied(spec):
        return any(alt.strip().split(" ", 1)[0] in names for alt in spec.split("|"))
    return ", ".join(clauses + [name for name in loaded if not satisfied(name)])

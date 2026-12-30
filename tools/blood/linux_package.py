"""Linux inputs shared by both generations of the packer."""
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

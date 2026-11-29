"""Repeat statistics for local measurements: medians with their observed spread, the alternating order of A/B runs,
and paired differences. A figure a run did not record is None and stays out of every statistic, never a zero."""

WIDE_PERCENT = 20.0


def present(values):
    return [value for value in values if value is not None]


def median(values):
    ordered = sorted(present(values))
    if not ordered:
        return None
    middle = len(ordered) // 2
    return ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2


def spread(values):
    """Median, observed min and max, the count, and max - min as a percentage of the median (None when the median is 0)."""
    known = present(values)
    if not known:
        return {"median": None, "min": None, "max": None, "n": 0, "spreadPercent": None}
    middle = median(known)
    width = max(known) - min(known)
    return {"median": middle, "min": min(known), "max": max(known), "n": len(known),
            "spreadPercent": 100.0 * width / abs(middle) if middle else None}


def wide(summary, limit=WIDE_PERCENT):
    return summary["n"] > 1 and summary["spreadPercent"] is not None and summary["spreadPercent"] > limit


def schedule(arms, repeats):
    """The run order for `repeats` rounds over `arms`: ABBA ABBA..., so slow drift in the machine falls on both arms."""
    if repeats < 1 or not arms:
        raise ValueError("a schedule needs at least one arm and one repeat")
    order = []
    for round_index in range(repeats):
        order += [(round_index + 1, arm) for arm in (arms if round_index % 2 == 0 else list(reversed(arms)))]
    return order


def paired(before, after):
    """after - before for each repeat both arms recorded, by repeat number."""
    return {repeat: after[repeat] - before[repeat] for repeat in sorted(set(before) & set(after))
            if before[repeat] is not None and after[repeat] is not None}


def paired_percent(before, after):
    """100 (after - before) / before for each repeat both arms recorded with a non-zero base, by repeat number."""
    return {repeat: 100.0 * change / before[repeat] for repeat, change in paired(before, after).items() if before[repeat]}


def fmt(value, digits=2):
    if value is None:
        return "not recorded"
    if isinstance(value, bool):
        return "yes" if value else "no"
    if isinstance(value, int):
        return f"{value:,}"
    if isinstance(value, float):
        return f"{value:,.{digits}f}"
    return str(value)


def fmt_spread(summary, digits=2):
    if summary["n"] == 0:
        return "not recorded"
    if summary["n"] == 1:
        return fmt(summary["median"], digits)
    return f"{fmt(summary['median'], digits)} [{fmt(summary['min'], digits)}–{fmt(summary['max'], digits)}]"

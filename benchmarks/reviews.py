"""Bind source reviews to pinned findings. A changed call site needs a new review."""

import hashlib
import json

COUNTS = ("confirmed_edges", "incorrect_edges", "uncertain_edges")
LABELS = ("correct", "incorrect", "uncertain")


def evidence(finding):
    body = {k: finding[k] for k in ("file", "line", "language")}
    edges = [
        {**edge, "items": sorted(edge["items"])} for edge in finding.get("edges", [])
    ]
    body["edges"] = sorted(edges, key=lambda edge: json.dumps(edge, sort_keys=True))
    return hashlib.sha256(json.dumps(body, sort_keys=True).encode()).hexdigest()


def load_reviews(path, repositories):
    revisions = {repo["name"]: repo["revision"] for repo in repositories}
    reviews = {}
    for line, text in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        entry = json.loads(text)
        name, rule, key = entry["repository"], entry["rule"], entry["key"]
        site = (name, rule, key)
        if (
            name not in revisions
            or entry["revision"] != revisions[name]
            or rule not in ("boolean-trap", "module-cycle")
            or site in reviews
        ):
            raise ValueError(
                f"{path}:{line}: unknown, stale or duplicate review {site}"
            )
        readers = set()
        for vote in entry["reviews"]:
            if (
                not vote["by"].strip()
                or vote["by"] in readers
                or not vote["reason"].strip()
                or vote["label"] not in LABELS
                or any(type(vote[k]) is not int or vote[k] < 0 for k in COUNTS)
            ):
                raise ValueError(f"{path}:{line}: invalid vote for {site}")
            readers.add(vote["by"])
        if not readers:
            raise ValueError(f"{path}:{line}: empty review for {site}")
        reviews[site] = entry
    return reviews


def assess(record, entry):
    total = len(record.get("edges", []))
    if not entry:
        return {
            "by": "unreviewed",
            "label": "uncertain",
            "confirmed_edges": 0,
            "incorrect_edges": 0,
            "uncertain_edges": total,
        }
    if entry["evidence"] != evidence(record):
        raise ValueError(f"changed review site for {record['key']}")
    votes = entry["reviews"]
    for vote in votes:
        if sum(vote[k] for k in COUNTS) != total:
            raise ValueError(f"review edge count mismatch for {record['key']}")
    labels = {vote["label"] for vote in votes}
    result = {
        "by": ", ".join(vote["by"] for vote in votes),
        "label": labels.pop() if len(labels) == 1 else "uncertain",
        "reviews": votes,
    }
    # Partial votes lack edge IDs. Match only unanimous tallies for all edges.
    counts = {tuple(vote[k] for k in COUNTS) for vote in votes}
    if len(counts) == 1 and (len(votes) == 1 or total in next(iter(counts))):
        result.update(zip(COUNTS, counts.pop(), strict=True))
    else:
        result.update(confirmed_edges=0, incorrect_edges=0, uncertain_edges=total)
    return result

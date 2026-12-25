#!/bin/sh
# Runs every case in tests/ on the real host, in batches.
#
# `solidcraft-cli plugin test` takes at most 256 cases from a package's tests/ folder. This
# copies the built package once per batch, each copy with every design file and its share of
# the cases, and tests each copy with --require-cases. The cases are dealt out entry by entry,
# so each batch has a case for every entry (an entry with one case gets it in every batch);
# every case runs at least once.
#
# Usage: scripts/test.sh [solidcraft-cli] [batch size] [K/N]   (after scripts/build.sh)
#
# With K/N, the cases are dealt into N batches and only batch K runs, so CI can run the N batches
# side by side; it stops if the cases need more than N batches of the size.
set -eu
cli=${1:-solidcraft-cli}
size=${2:-200}
only=${3:-}
id=$(python3 -c 'import json; print(json.load(open("plugin.json"))["id"])')
pkg="dist/$id"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

python3 - "$pkg" "$work" "$size" "$only" <<'EOF'
import glob, json, math, os, shutil, sys
pkg, work, size, only = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
cases = sorted(glob.glob(os.path.join(pkg, "tests", "*.json")))
n = max(1, math.ceil(len(cases) / size))
keep = None
if only:
    k, total = (int(x) for x in only.split("/"))
    if n > total:
        sys.exit(f"{len(cases)} cases need {n} batches of at most {size}, more than {total}: run more batches side by side (the matrix in .github/workflows/ci.yml)")
    if not 1 <= k <= total:
        sys.exit(f"batch {k} of {total} does not exist")
    n, keep = total, k - 1
by_entry = {}
for c in cases:
    with open(c) as f:
        by_entry.setdefault(json.load(f).get("entry"), []).append(c)
batches = [[] for _ in range(n)]
for entry in sorted(by_entry, key=str):
    group = by_entry[entry]
    if len(group) < n:
        for b in batches:
            b.append(group[0])
        group = group[1:]
    for i, c in enumerate(group):
        batches[i % n].append(c)
for i, b in enumerate(batches):
    if keep is not None and i != keep:
        continue
    dest = os.path.join(work, str(i), os.path.basename(pkg))
    shutil.copytree(pkg, dest)
    for old in glob.glob(os.path.join(dest, "tests", "*.json")):
        os.remove(old)
    for c in sorted(set(b)):
        shutil.copy(c, os.path.join(dest, "tests"))
    print(f"batch {i + 1} of {n}: {len(set(b))} cases")
EOF

status=0
for dir in "$work"/*/; do
    "$cli" plugin test "$dir$id" --require-cases || status=1
done
exit $status

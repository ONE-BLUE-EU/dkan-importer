"""Check each template's Sample sheet against the Master data index, before importing.

A temporary helper for preparing questions to the data owners (see BACKLOG.md, "Master data
index: sample normalisation"). It reads the files and prints a report; it changes nothing.
Retire it once dkan-importer checks the index itself.

Setup, once (openpyxl is not a dependency of this workspace):
    python3 -m venv /tmp/xlsx-venv && /tmp/xlsx-venv/bin/pip install openpyxl

Usage:
    /tmp/xlsx-venv/bin/python -I scripts/check_templates.py \
        "data/Master data index.xlsx" data/DCT_*.xlsx data/IrishSea*.xlsx data/Sample_Collection*.xlsx
"""
import collections as C
import os
import re
import sys

import openpyxl

index_path, templates = sys.argv[1], sys.argv[2:]
ix = openpyxl.load_workbook(index_path, data_only=True)


def blank(c):
    return c is None or (isinstance(c, str) and not c.strip())


def rows_of(ws):
    return [r for r in ws.iter_rows(min_row=2, values_only=True) if not all(blank(c) for c in r)]


def norm(v):
    if blank(v):
        return None
    if isinstance(v, float) and v.is_integer():
        v = int(v)
    v = str(v).strip().lower()
    return v[:-2] if re.fullmatch(r"\d+\.0", v) else v


def runs(xs):
    out = []
    for x in sorted(set(xs)):
        if out and x == out[-1][1] + 1:
            out[-1][1] = x
        else:
            out.append([x, x])
    return ", ".join(f"{a}" if a == b else f"{a}-{b}" for a, b in out)


# --- index
mm = {}
for r in rows_of(ix["Matrix mapping"]):
    mm[norm(r[0])] = r[1:4]
stations = rows_of(ix["Stations"])
label_to_station = C.defaultdict(set)  # (campaign, label) -> station ids
for s in stations:
    for lab in str(s[4] or "").split(";"):
        lab = lab.strip()
        if lab and lab.upper() != "N/A":
            label_to_station[(s[2], norm(lab))].add(norm(s[0]))
sm = rows_of(ix["Station mapping"])
sm_by_file = C.defaultdict(list)
for r in sm:
    sm_by_file[r[0]].append(r)
campaigns = {r[3]: r for r in rows_of(ix["Case studies index"]) if r[3] and r[1]}

print("Index files in Station mapping:")
for f, rs in sm_by_file.items():
    print(f"  {f}  ({len(rs)} ranges, campaign {sorted({str(r[4]) for r in rs})})")


REQUIRED = ["Sample Code", "Sample Tag", "Station Label", "Sample matrix", "Latitude", "Longitude"]
NA = (None, "n/a", "na")
ALIASES = {  # newer copies the index knows under an older name; drop once Station mapping is renamed
    "Sample_Collection_MedSea_SpanishCoast_JulAug25 10.xlsx": "Sample_Collection&Results_MedSea_SpanishCoast_JulAug25 1.xlsx",
}

for path in templates:
    name = os.path.basename(path)
    print("\n" + "=" * 100 + f"\n{name}")
    wb = openpyxl.load_workbook(path, data_only=True, read_only=True)
    if "Sample" not in wb.sheetnames:
        print("  BLOCKER: no 'Sample' sheet; sheets:", wb.sheetnames)
        continue
    allrows = list(wb["Sample"].iter_rows(values_only=True))
    head = [None if h is None else str(h).replace("*", "").strip() for h in allrows[0]]
    missing = [h for h in REQUIRED if h not in head]
    if missing:
        print("  BLOCKER: missing columns", missing, "header:", [h for h in head if h][:25])
        continue
    col = {h: head.index(h) for h in REQUIRED}
    data = {i + 1: r for i, r in enumerate(allrows) if i > 0 and not all(blank(c) for c in r)}
    print(f"  Sample sheet: {len(data)} non-blank rows, last row {max(data) if data else '-'}")
    if not data:
        continue
    get = lambda r, h: r[col[h]] if col[h] < len(r) else None

    # match to index file
    exact = name in sm_by_file
    src = name if exact else ALIASES.get(name)
    print(f"  Index file: {'exact match' if exact else ('NAME DIFFERS, index has ' + repr(src) if src else 'NOT FOUND')}")

    # matrix
    mv = C.Counter(get(r, "Sample matrix") for r in data.values())
    unknown = {v: n for v, n in mv.items() if norm(v) not in mm}
    nomatrix = {v: n for v, n in mv.items() if norm(v) in mm and mm[norm(v)][0] is None}
    print("  Matrix values:", dict(mv.most_common()))
    if unknown:
        rows_u = [i for i, r in data.items() if norm(get(r, "Sample matrix")) not in mm]
        print(f"  MATRIX NOT IN INDEX: {unknown}  rows {runs(rows_u)}")
    if nomatrix:
        rows_n = [i for i, r in data.items() if norm(get(r, "Sample matrix")) in mm and mm[norm(get(r, 'Sample matrix'))][0] is None]
        print(f"  Matrix maps to nothing (skip?): {nomatrix}  rows {runs(rows_n)}")

    # sample tags
    tags = C.Counter(get(r, "Sample Tag") for r in data.values())
    blank_tag = [i for i, r in data.items() if get(r, "Sample Tag") in (None, "")]
    dup_tag = {t: n for t, n in tags.items() if t not in (None, "") and n > 1}
    if blank_tag:
        print(f"  Blank Sample Tag: {len(blank_tag)} rows {runs(blank_tag)}")
    if dup_tag:
        print(f"  Duplicate Sample Tag: {len(dup_tag)} tags, e.g. {list(dup_tag.items())[:4]}")
    codes = C.Counter(get(r, "Sample Code") for r in data.values())
    blank_code = [i for i, r in data.items() if get(r, "Sample Code") in (None, "")]
    shared = sum(1 for c, n in codes.items() if c and n > 1)
    print(f"  Sample Code: {len(codes)} distinct, {shared} shared by >1 row, {len(blank_code)} blank")
    serial = [c for c in codes if c and re.search(r"_4\d{4}([,.]\d+)?$", str(c))]
    if serial:
        print(f"  Sample Codes ending in an Excel date number: {len(serial)}, e.g. {serial[:2]}")

    # station labels
    labs = C.Counter(get(r, "Station Label") for r in data.values())
    na_lab = [i for i, r in data.items() if norm(get(r, "Station Label")) in NA]
    print(f"  Station labels: {len(labs)} distinct; N/A or blank in {len(na_lab)} rows {runs(na_lab) if na_lab else ''}")

    if src:
        cs = {r[4] for r in sm_by_file[src]}
        print(f"  Campaigns (from Station mapping): {', '.join(f'{c} ' + ('in' if c in campaigns else 'NOT IN') + ' Case studies index' for c in sorted(map(str, cs)))}")
        # by label lookup
        unres_lab = C.Counter()
        multi = {}
        for i, r in data.items():
            lv = norm(get(r, "Station Label"))
            if lv in NA:
                continue
            found = set().union(*(label_to_station.get((c, lv), set()) for c in cs))
            if not found:
                unres_lab[lv] += 1
            elif len(found) > 1:
                multi[lv] = found
        print(f"  Label lookup in Stations: labels not found {dict(unres_lab) if unres_lab else 'none'}; ambiguous labels {multi or 'none'}")

        # row-range mapping check
        covered = {}
        for r in sm_by_file[src]:
            for rn in range(int(r[1]), int(r[2]) + 1):
                covered[rn] = r
        beyond = [rn for rn in covered if rn not in data]
        uncovered = [rn for rn in data if rn not in covered]
        agree = disagree = 0
        examples = []
        for rn, r in covered.items():
            if rn not in data:
                continue
            exp = norm(r[8])
            got = norm(get(data[rn], "Station Label"))
            if exp in ("n/a", None) and got in ("n/a", None, ""):
                agree += 1
            elif exp == got:
                agree += 1
            else:
                disagree += 1
                if len(examples) < 3:
                    examples.append((rn, r[8], get(data[rn], "Station Label")))
        # rows without a label: compare the mapping's station with an STnn in the Sample Code
        by_code = C.Counter()
        code_examples = []
        for rn, r in data.items():
            if norm(get(r, "Station Label")) not in NA or rn not in covered:
                continue
            m = re.search(r"ST(\d+)", str(get(r, "Sample Code") or ""), re.I)
            if not m:
                by_code["no STnn in code"] += 1
            elif norm(covered[rn][5]) == f"st{int(m.group(1)):02d}":
                by_code["agree"] += 1
            else:
                by_code["DISAGREE"] += 1
                if len(code_examples) < 3:
                    code_examples.append((rn, covered[rn][5], get(r, "Sample Code")))
        if by_code:
            print(f"  Unlabelled rows, mapping's station vs station in Sample Code: {dict(by_code)} {code_examples}")
        status = C.Counter(r[7] for r in sm_by_file[src])
        print(f"  Station mapping rows: label agrees {agree}, DISAGREES {disagree} {examples}")
        print(f"    template rows not covered by any range: {len(uncovered)} {runs(uncovered) if uncovered else ''}")
        print(f"    ranges pointing past the template's rows / at blank rows: {len(beyond)} {runs(beyond) if beyond else ''}")
        print(f"    statuses: {dict(status)}")


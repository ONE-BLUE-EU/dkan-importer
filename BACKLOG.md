# Backlog

Findings from reviewing the code against [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md) and
[SECURITY.md](SECURITY.md) on 2026-10-03. Ordered by priority.

## Open

- [ ] **Coordinate detection matches substrings of unrelated field names** (§3).
  `crates/excel-core/src/excel_validator.rs` treats any field whose name contains `lat`, `lon` or `lng`
  as a coordinate, so "Plate count", "Isolate", "Colony" or "Salinity class" are sent through the
  coordinate parser. Example: a string field "Isolate code" with the value `12` is parsed as
  latitude 12.0 and then fails validation as a number in a string column. Match whole words, or
  take the coordinate columns from the data dictionary.

## Master data index: sample normalisation

Background: [data/master-data-index-instructions.txt](data/master-data-index-instructions.txt).
The plan is to give `dkan-importer` the workbook `data/Master data index.xlsx` (the "index") and
rewrite every Sample row while importing it:

- the Matrix becomes the uniform value from the **Matrix mapping** sheet;
- the station label becomes a station from the **Stations** sheet, chosen with the **Station mapping** sheet;
- the Sample code becomes `ONE-BLUE_<case study>_<campaign>_<station>_<matrix code>_<number>`,
  for example `ONE-BLUE_C01_ESP25_ST01_SW_000001`.

Everything below comes from reading the index and the Spanish Coast template on 2026-12-09.

**Scope (decided 2026-12-09): Biota is left out for now.** The biota templates
(`DCT_BIOTA_Project_ONEBLUE_IRSA_UNIMI_BIRD_2024.xlsx`, `Sample_Collection_BIOTA.xlsx`) are not
imported with the index, and questions B1 and B2 wait until they are. One consequence: their 32
Station mapping rows point to stations that don't exist yet. If the importer checked every
reference in the index at startup, those rows would stop every import, biota or not. So the
startup check covers only the Station mapping rows of the template being imported.

### Fix in the workbook: broken characters

Some text in the workbook was saved with the wrong encoding at some point. UTF-8 bytes were read as
Windows-1252, so `μ` shows up as `Î¼`, `°` as `Â°` and `à` as `Ã`. It matters for two reasons:

- **Matrix mapping is looked up by its text.** A key spelled `Î¼m` will never match a template
  cell spelled `μm`, so those samples would find no matrix.
- **Station names are uploaded as they are**, so DKAN would show `St Carles de la RÃ pita`.

Checklist (cells are `Sheet!Cell`). Search and replace in Excel fixes each group:

- [x] **Matrix mapping, A18:A21, A265:A268, A740:A743** (12 cells). Replace `Î¼m` with `μm`,
  e.g. `Bottom seawater DNA 0.22 Î¼m` → `Bottom seawater DNA 0.22 μm`. Copy the `μ` from the
  templates themselves: there are two look-alike characters, U+03BC (Greek mu) and U+00B5
  (micro sign), and the key has to use the same one as the templates.
- [x] **Stations, D8 and F8**; **Station mapping, G1352 and J1352**: `St Carles de la RÃ pita` →
  `St Carles de la Ràpita`.
- [x] **Stations, D57**; **Station mapping, G171**: `Nova IcÃ ria` → `Nova Icària`.
- [x] **Stations, D64**; **Station mapping, G157**: `Roda de BerÃ` → `Roda de Berà`.
- [x] **Stations, D66**; **Station mapping, G159**: `PremiÃ Platja` → `Premià Platja`.
- [x] **Station mapping, K971:L1350** (760 cells, all from
  `Sample_Collection_AtlOc_IberianPeninsula_FebMar26 Vibrio fischerii.xlsx`). These are the
  `raw_latitude`/`raw_longitude` columns: replace `Â°` with `°`, e.g. `43Â°45.8368'N` →
  `43°45.8368'N`. The parsed `latitude`/`longitude` columns (M, N) are fine, so this is cosmetic
  unless we ever re-parse the raw values.

Done 2026-12-09: the workbook no longer contains `Ã`, `Â`, `Î` or `�` (checked with openpyxl across all four sheets).

### Decided (2026-12-09)

- **Only the Sample sheet is imported.** Analytical results are out of scope for this work, so how
  they link to samples (by Sample tag or Sample code) doesn't need an answer now.
- **A sample keeps its own coordinates** (PO, 2026-12-10, replacing the 2026-12-09 decision to
  use the station's point). The PO will decide later whether to use the station coordinates. So the
  Stations sheet's coordinates don't block the import. They should still be fixed: ST01 of ESP25
  (Stations row 67) has longitude 8.99455 and extent 1,122 km, an average that includes the
  `15.727E` typo; it should be 2.2621. 29 stations are flagged `coordinate_extent_over_5_km_review`.
- **Sample codes are made from the sheet alone** (decided 2026-12-10, after trying a CSV registry
  committed to git and then reading the codes back from DKAN). Each Excel file is one campaign
  and is the only source: an import rebuilds the samples, and in future their results, from it.
  So the parents of each prefix (case study, campaign, station, matrix code) are numbered 1, 2,
  3… in sheet order. The same file and index give the same codes; a corrected file may renumber
  them. **Rules that follow:** a template's samples and results are imported again together;
  results are matched to samples by Sample Tag and the template's Sample Code (kept in
  `source_sample_code`), never by the generated code; and both imports must use the same index.
  The dictionary describes the Sample Code as "to be used for reference in the CECsMarineDB"; a
  code cited outside DKAN may point to another sample after the template is corrected. **Not
  asked of the PO** (user, 2026-12-12): all is work in progress and no outside references are
  expected yet; revisit once imports settle and codes start being cited.
- [x] **Add `source_sample_code` to the live Samples data dictionary** (title "Source Sample Code",
  after `sample_code`) before importing a Sample sheet with `--index` on the live site. Done on
  the local site. Live has it (seen in the prod DB, 2026-12-19).
- **The sub-matrix goes into a new `sub_matrix` field** in the DKAN data dictionary, so the front
  end can filter on it. Taken from the `submatrix` column of Matrix mapping. The same dictionary
  change updates the allowed Matrix values to the new ones (Seawater, Sediment, Sea ice, Biota, Snow).
- **ST01 longitude fixed.** Spanish Coast, Sample sheet, column P, rows 2–4, 6–18 and 20–42 (39
  cells): `15.727E` → `002 15.727 E`, the format of the other stations (2 + 15.727/60 = 2.2621, where
  the other ST01 samples are). Done 2026-12-09 locally; the remote file is updated by hand.
- **"Arctic 2024" is `ARC24`**, as in Stations and Station mapping. Case studies index D12 was
  `ARC25`. Fixed 2026-12-09 locally and in the remote file.
- **The index's stations are trusted where it inferred them.** Catalan Coast has Station Label `N/A`
  in all 24 rows, and the index chose each station from the Sample Tag (`inferred_tag`, e.g.
  `CEC_Cat_Coast_C1P0` → `C1P0`). Those stations are used as they are.
- **Rows with matrix `field data` are not imported** (confirmed by the PO 2026-12-10: "they tell us nothing, drop them for now") (Ionian rows 64, 108, 145, 189, 226; North
  Adriatic rows 104–112). "observation", the word the PO used, doesn't occur in Matrix mapping.
- **A Sample matrix of `N/A` is filled from the Sample Code before import.** This only affects
  Spanish Coast rows 38–136 and 138–1078 (1,040 rows): every one of them names its matrix in the Sample
  Code (943 `seawater`, 97 `sediment`). A row whose matrix can't be found this way is imported as
  it is. Done 2026-12-09 in the local template (Sample sheet, column R). **Changed 2026-12-10:** the index maps
  `N/A` to no matrix, like `field data`, so the importer now leaves such rows out (and lists them)
  instead of importing them as written. No template we import has an `N/A` matrix left. 18 of these rows are lab blanks ("MiliQ water control") and become Seawater, like the 3
  other control rows in that file and "Control water" in Matrix mapping.
- **Matrix values are matched ignoring capitals and surrounding spaces.** Matrix mapping has
  `Sediment`/`sediment` (A458, A760) and `Surface Seawater`/`Surface seawater` (A738, A739), each
  pair with the same values. The importer refuses an index where two keys differ only in case but
  map to different values.

### Template check (2026-12-09)

Every Sample sheet we will import (the 10 non-biota templates in `data/`) was compared with the
index, with [scripts/check_templates.py](scripts/check_templates.py) (its docstring says how to
run it; re-run it after the PO's fixes). Row numbers below are Excel row numbers in each
template's Sample sheet.

| Template | Rows | Station mapping fits? | Problems |
| --- | ---: | --- | --- |
| `DCT_Project_ONEBLUE_Ionian_SeaWater_Nov2026.xlsx` | 243 | yes | `field data` rows, skipped; duplicate Sample Tags (PO 4) |
| `DCT_Project_ONEBLUE__Mid_Adriatic_SeaWater_nov2026.xlsx` | 237 | yes | duplicate Sample Tags (PO 4) |
| `IrishSea_Sample_Collection&Results 1.xlsx` | 152 | yes | none |
| `Sample_Collection_Aegean_06Mar2025.xlsx` | 491 | yes | 24 blank Sample Codes (PO 5) |
| `Sample_Collection_AtlOc_IberianPeninsula_FebMar26 final.xlsx` | 2,441 | yes (file name in the index fixed) | duplicate Sample Tags (PO 4) |
| `Sample_Collection_MedSea_SpanishCoast_JulAug25 10.xlsx` | 2,018 | **no**, from row 1152 (PO 3) | `N/A` matrix, filled from the Sample Code; ST01 longitude, fixed; duplicate Sample Tag (PO 4) |
| `Sample_Collection_North_Adriatic_28July2025.xlsx` | 312 | yes | `field data` rows, skipped |
| `Sample_Collection_Tyrrhenian Sea_DAB.xlsx` | 481 | yes | none |
| `Sample_Collection&Results_Arctic 1.xlsx` | 452 | yes | campaign code `ARC24`, fixed |
| `Sample_Collection&Results_CatCoast_March.xlsx` | 24 | yes | no Station Labels, no Sample Codes (stations from the index; PO 5) |

What is fine everywhere:
- **Every Sample matrix value in every template is in Matrix mapping** (after ignoring case and
  spaces), so no template stops on an unknown matrix.
- **Looking a station up by its label works**: every Station Label in every template is found in
  the Stations sheet's `source_station_labels`, and none points to two stations. Only rows whose
  label is `N/A` can't be looked up (Spanish Coast rows 2–1078, all of Catalan Coast).
- The ten templates cover all the non-biota files listed in Station mapping.

Fix in the index (us, no PO needed):
- [x] Station mapping column A, Iberian Peninsula: `… Vibrio fischerii.xlsx` → `… final.xlsx`
  (rows 871–1350; all 2,441 template rows still match). Done 2026-12-09 in the local copy.
- [x] Station mapping column A, Spanish Coast: `Sample_Collection&Results_MedSea_SpanishCoast_JulAug25 1.xlsx` →
  `Sample_Collection_MedSea_SpanishCoast_JulAug25 10.xlsx` (A174:A848, 675 cells), and the same
  name in Stations column G, `source_files` (G67:G92, 26 cells, not read by the importer). Done
  2026-12-10 in the local copy; the remote file is updated by hand. The 112 rows labelled N/A
  cover template rows 2–1078 and still fit; the ranges from row 1152 are stale but unused, as
  those rows have a Station Label.
- [x] `data/Sample_Collection&Results_Arctic 1 (1).xlsx`, a byte-for-byte copy of
  `Sample_Collection&Results_Arctic 1.xlsx`, deleted.

### For the PO

Sent to the PO on 2026-12-09, as a reply in the "[ONE-BLUE] Sample catalogue" email thread, with
the same numbering. **Answered 2026-12-10**; each answer is under its question.

- [x] **1. Station IDs repeat across campaigns. What goes into the station field?**
  `ST01`–`ST26` exist in Spanish Coast 2025 (C01/ESP25) and in Iberian Peninsula 2026 (C02/IBR26),
  and they are different places. Should the DKAN station field hold just `ST01` (the front end
  then also needs the campaign to find the station) or a unique value such as `ESP25_ST01`?
  Related: station IDs don't share one format. Spanish Coast uses `ST01`, Arctic plain numbers
  (`2`, `109`) and `IS1`, Ionian `SQI1`. They all end up in the new Sample code, e.g.
  `ONE-BLUE_C03_ARC23_109_SW_000001`. Is that acceptable?

  **Answer (PO):** leave it as it is. The station field holds the station ID as it is (`ST01`,
  `109`, `SQI1`); stations don't need to be identified on their own across campaigns. The IDs go
  into the new Sample code unchanged.

- [x] **2. What makes rows one "parent sample"?**
  The new code ends in a number shared by a parent sample and its sub-samples. The templates use
  different Sample code styles:
  - **one code per bottle**: e.g. `..._ST01-S_PFAS-A`, `..._ST01-S_PFAS-B`, `..._ST01-S_CHEM-A`.
    The parent is only implied by the shared part, `ST01-S`;
  - **one code shared by several bottles**, with the Sample Tag telling the bottles apart: e.g. 18
    Spanish Coast rows share `ONE-BLUE_ICM-CSIC_MedSP_seawater_OBM_ST01_45863,6215277778`. The
    trailing number is an Excel date turned into text.

  Ionian, Mid-Adriatic, North Adriatic and Tyrrhenian use shared codes. Three templates use both
  styles: Aegean (own codes in rows 2–137, shared after), Iberian Peninsula (own codes mostly up
  to row 1122, shared after) and Spanish Coast (own codes in rows 2–1078, shared after).
  Irish Sea and Arctic give every row its own code, with nothing linking rows. Catalan Coast has
  no Sample Codes at all (see 9).

  How should we tell which rows belong to the same parent sample? Is it acceptable for a template
  with no grouping (Irish Sea, Arctic) to give every row its own number?

  **Answer (PO):** there is no clear rule. Group by extra fields: Latitude/Longitude, Date of
  sampling start and perhaps the station. Where many rows repeat those columns and their Codes are
  similar, group the Codes into one parent sample and keep the Tags as they are.

  **Still open: turn this into a rule the importer can apply.** Tried on 2026-12-10 with key
  (Station Label, Sample matrix, Date of sampling start, Latitude, Longitude):
  - **Shared-code templates: the key gives exactly the code groups** (Ionian 16, Mid-Adriatic 15,
    North Adriatic 23, Tyrrhenian 44; no group mixes codes, no code is split).
  - **Per-bottle templates: the key alone is too coarse.** Surface and bottom bottles share date and
    position, so Iberian Peninsula ST01 on 2026-02-25 becomes one group of 24 codes, `…ST01-S…`
    and `…ST01-bottom…` together (148 groups for 1,165 codes; Spanish Coast 169 for 1,178). Adding
    Depth doesn't fix it: it splits 80 Spanish Coast shared codes that cover several depths. So the
    "similar Codes" part is needed, e.g. the code with its bottle suffix removed (`ST01-S`, `ST01-B`).
  - **Irish Sea and Arctic do group** under his rule: Irish Sea 152 rows → 10 groups (e.g. `Dublin 1`,
    2024-06-10: `IR01C01`, `IR01F01`, `IR01M01`, `IR01S01`, … 17 rows); Arctic 452 → 103.

  **Rule implemented (2026-12-10)**, in `excel-core/src/sample_code.rs`:
  1. rows with the same Sample Code are one parent, whatever their depth (keeps the 80 Spanish
     Coast shared codes whole);
  2. rows with different Sample Codes are one parent when station, matrix code, sub-matrix, Date
     of sampling start, Latitude, Longitude and **Depth (m)** match: one cast at one depth. Depth
     replaces the "similar codes" idea, which no single rule fits across the code styles, and
     splits surface from bottom (`ST01-S…` at 5 m, `ST01-bottom…` at 135 m);
  3. a row without a Sample Code is a parent of its own (PO, question 5).

  Parents per template under this rule (modelled in Python on the local templates, before the
  importer's own run): Ionian 16, Mid-Adriatic 15, North Adriatic 23, Tyrrhenian 44 (= their codes);
  Aegean 124 (168 codes); Iberian Peninsula 380 (1,165 codes); Spanish Coast 224 (1,178 codes);
  Irish Sea 10 (152); Arctic 111 (452); Catalan Coast 24 (no codes). Each sediment core slice
  (`…ST01-Top1` … `Top14`, one depth each) is its own parent; lab blanks without depth group by
  station and date.

- [x] **3. Station mapping no longer fits the Spanish Coast template from row 1152.**
  Station mapping finds each sample's station by file name and row numbers ("rows 1152–1153 of
  file X → station ST01"). For Spanish Coast it was built from an older copy,
  `Sample_Collection&Results_MedSea_SpanishCoast_JulAug25 1.xlsx`, which had 2,280 rows. The copy
  we'll import has 2,019.
  - **Rows 2–1151 still fit.** Rows 2–1078 have no Station Label, but the station Station mapping
    gives each of them agrees with the station number in its Sample code (all 1,077 rows).
  - **Rows 1152–2019 (868 rows) don't.** Station mapping says row 1152 is `EXP_BACO`, but row
    1152 is `OBM_ST01_LSURF_FIS`. Rows were removed or reordered, not simply shifted. The
    261 `unresolved` rows (labels `EXP_BACO…`, Station mapping rows 312–317, 344–349, 480–518) are
    gone from the current template: "BACO" appears only in the description of rows 1602, 1605,
    1673 and 1676 ("t0 experiment surf-deep BACO").

  Options:
  - **a. Find the station by its label (proposed).** Look up the row's Station Label (e.g.
    `OBM_ST01`) in the Stations sheet (`N/A; OBM_ST01; ST1` → ST01). This works for every labelled
    row in every template, whatever the row order. Rows labelled `N/A` (Spanish Coast 2–1078,
    Catalan Coast) would still use Station mapping's row numbers, which fit for those rows today.
  - **b. Rebuild the row numbers.** Redo the Spanish Coast part of Station mapping against the
    current template. It breaks again whenever the template changes. To catch that, the importer
    would compare each row's label with the mapping and stop if they differ.

  **Answer (PO):** option a, look the station up by its label. He also says he corrected the
  Spanish Coast part of the index ("I had made a mistake"). Re-downloaded 2026-12-10: the only
  changes are Case studies index D12 (`ARC24`, ours) and **E2, the Spanish Coast "Samples" link**,
  which now points to another Google spreadsheet (`1zZNSU…` instead of `1SWxeI…`). Station mapping
  is unchanged, so rows 1152–2019 still don't fit it. That doesn't matter with the label lookup:
  Station mapping is only needed for the unlabelled rows 2–1078, which still fit (all 1,077 agree
  with the station in their Sample Code).

  **Checked 2026-12-12 through Drive (`gdrive`): the new link is not the "10" file.** It is
  `Sample_Collection&Results_MedSea_SpanishCoast_JulAug25 1.xlsx` (2,279 rows), the layout Station
  mapping was built for; the user confirmed it is the right file. Done since, local and remote:
  - Sample matrix, rows 2–1078: `N/A` (which the index maps to "not a sample", so 1,076 real
    samples were left out) replaced by the matrix named in each Sample Code, copied from the same
    rows of the "10" file (same codes row for row): 979 `seawater`, 97 `sediment`; row 137
    (`Surface Seawater`) unchanged.
  - Index: Station mapping A174:A848 (675 cells) and Stations G67:G92 (26) name this file again,
    undoing the rename to "10" above.
  Local run after both: matrix normalised in all 2,279 rows, station found for 2,018 (941 by label,
  1,077 by Station mapping row), then the run stops on the 261 BACO experiment rows (labels
  `exp_baco…`, rows 1152–1163, 1235–1246, 1624–1860), which have no station in the Stations sheet.
  - The 261 BACO rows are an on-board incubation (Littoral/Oceanic, Surface/Deep, Control/
    Contaminant, T00–T08), with no coordinates or depth; the PO had marked their 51 Station mapping
    rows `unresolved`. Nothing ties them to one station (ST23, ST24 and ST25 were all sampled on
    2025-08-02). Decided 2026-12-12 (user): a Stations row for an experiment "station",
    `EXP-BACO` (C01, ESP25, labels `EXP_BACO; EXP_BACO_T00 … _T08; EXP_BACO_RNA`, no coordinates),
    added as Stations row 282, local and remote.
  Local run after all of the above: all 2,279 rows normalised, stationed and coded (387 parents),
  validation passes, uploaded to the local site.
  - The BACO rows fell into only 4 parent samples (170, 87, 2, 2 rows): with no coordinates or
    depth and one date, blank-matches-blank merged different bottles and time points. The draw
    (time point × bottle, ~78) is written only inside the tag, and the templates get no new
    columns (user, 2026-12-12), so the importer now joins a row with no Latitude, Longitude and
    Depth at all to no other row by rule 2 (rule 1, a shared Sample Code, still applies). Only
    Spanish Coast has such rows (268: 261 BACO, 5 MilliQ blanks, 2 ST2 "Oceanic Deep" rows without
    depth); its parents go from 387 to 647, every other template's stay the same.
  - Depth (m), rows 1866 and 1937 (`OMB_ST2_Odeep_DNA_06`, `…_RNA_06`) was blank. Filled
    2026-12-12 with 1550, the depth of ST2's DEEP rows (DAPI, FISH, FC, NUT): at every station with
    both, the deep DNA/RNA rows have the DEEP rows' depth (10 exactly; ST23 1067/1063, ST5
    1532/1575).
  - Date of sampling start, rows 2003–2280 (sediment core sub-samples: DNA, Dating, granulometry),
    was blank. Filled 2026-12-12 (user's decision, no PO check) with the date of the same station's
    dated sediment rows: each station has one sediment day, and the depths agree (19 of 23
    exactly; ST1 47/47.6, ST11 75/74, ST23 1063/1060, ST5 1575/1515). `ST18BL` takes ST18's.
    Column A there is `CONCATENATE("ONE-BLUE_", I, "_", M, "_", R, "_", J, "_", D)`, so those
    rows' Sample Codes gain the day number (`…_ST1_` → `…_ST1_45863`); the local file's cached
    values were extended the same way.

- [x] **4. Some Sample Tags are used twice.**
  The PO wants Sample Tags kept unchanged so records stay recognisable, so a tag should identify one
  row. These tags appear on two rows:
  - Ionian, 9 tags: the same tag on a seawater row and on a sediment row, e.g. `SQI2 Metals 1/3` on
    rows 36 (seawater) and 39 (bottom sediment); the same pattern for `SQI2/SQI4/…  Metals 1/3…3/3`;
  - Mid-Adriatic, 9 tags, same pattern: e.g. `HR2 Metals 1/3` on rows 35 (seawater) and 38 (bottom
    sediment);
  - Iberian Peninsula: `OBA-ST09-S-PFAS-BLK` on rows 229 and 233 (Sample Codes `…ST09-S_PFAS-BLK`
    and `…ST09-S_CHEM-BLK`, so row 233 looks like it should be `…CHEM-BLK`); `OBA-ST13-S-TOXI` on
    rows 333 and 341 (same Sample Code; row 341 fixed, see below);
  - Spanish Coast: `OBM-ST18-MT-MPLs` on rows 758 and 807 (same Sample Code; row 807 fixed, see
    below).

  Should these be fixed in the templates? Should the importer refuse a template with a repeated tag?

  **Answer (PO):** import them as they are, as long as the pair (Sample Tag, Sample Code) is
  unique. Keep a note for when the Analytical results are imported again: match each result to its
  sample carefully (see the Analytical results section).

  **The pair is not unique in two places** (checked 2026-12-10), so his condition fails there:
  - `Sample_Collection_AtlOc_IberianPeninsula_FebMar26 final.xlsx`, rows 333 and 341: tag
    `OBA-ST13-S-TOXI`, code `ONE-BLUE_ICM_AtlOcIP_seawater_ST13-S-TOXI` on both. Different samples:
    "Surface water 5 m" (depth 5) and "DCM" (depth 15).
  - `Sample_Collection_MedSea_SpanishCoast_JulAug25 10.xlsx`, rows 758 and 807: tag
    `OBM-ST18-MT-MPLs`, code `ONE-BLUE_ICM_MedSP_seawater_ST18-MT-MPLs` on both. Different positions
    (a transect `37 31.928 N - 37 29.796 N` and the point `37 20.653 N`).
  **Fixed in the local files (2026-12-12), following each template's own pattern:**
  - Iberian row 341 is in the DCM block (rows 334–340, all `…ST13-DCM…`), and other stations name
    their DCM toxicity row `…ST07-DCM-TOXI` / `OBA-ST07-DCM-TOXI` (ST32 the same). Row 341 becomes
    code `ONE-BLUE_ICM_AtlOcIP_seawater_ST13-DCM-TOXI`, tag `OBA-ST13-DCM-TOXI`.
  - Spanish Coast row 807 is in the ST19 block (rows 762–806) and has ST19's coordinates
    (`37 20.653 N`, `001 06.106 W`); only its code and tag were copied from ST18's row 758 (its time
    `12:08 - 12:38` too, left as it is). Row 807 becomes code
    `ONE-BLUE_ICM_MedSP_seawater_ST19-MT-MPLs`, tag `OBM-ST19-MT-MPLs`. The index had inferred the
    station from the wrong code: Station mapping row 260 (row 807) changes from ST18 to ST19 in
    `station_id` and `station_name`.
  Neither old value appears in any other sheet of the two templates. The remote files need the same
  edits (done by the user). After the fix the local Iberian run gives 379 parent samples (was 378),
  and rows 333 and 341 get `ONE-BLUE_C02_IBR26_ST13_SW_000001` and `…_000002`.

- [x] **5. Rows without a Sample Code.**
  - Aegean: 24 rows between 144 and 439, e.g. tag `OB1-BW-SPE-ANT-1`, station `OB1`;
  - Catalan Coast: all 24 rows.

  The new Sample code is generated anyway, so a missing original code only matters for grouping
  sub-samples (question 2). Should these rows each be their own parent sample, or can the codes be
  filled in?

  **Answer (PO):** each row gets its own number, especially when its Lat/Lon, Date of sampling
  and station are unique. (Aegean has 4 groups of blank-code rows that share all of those, e.g.
  6 rows at OB1, bottom seawater, 2025-01-08 09:54:32, rows from 144. Own number each, as he says.)

### Bioassays: Vibrio fischeri results (2026-12-19)
Imported on https://localhost with `--unpivot-bioassay`: Spanish Coast 168 rows, Iberian 132 rows, every row matched to its sample by Sample Tag + source_sample_code.
- [ ] Live: run `data/work/update-bioassays-dictionary.sh https://<live>` (7 titles set to the template headers, `source_sample_code` added), then the same two imports.
- [ ] Remote Iberian file, Bioassays!AA1: `OBA-ST09-S-ECOTOX-A, B, C, D` → `OBA-ST09-S-ECOTOX-A, B, C` (the Sample sheet has no ST09 D).
- [ ] `--check` file names carry only sheet and second: two checks in the same second overwrite each other's CSV. Add the Excel file's name.
- [ ] Two titles copy template typos ("differring", "Cathegorial"): fix in the templates and titles together, or keep.

### Biota: template fixes (2026-12-19)

The PO's "[ONE-BLUE] More data" email (2026-12-16) brings Biota in scope: import the Sample and Biota
parameters sheets of three files (index rows 16–18): `Sample_Collection_BIOTA.xlsx`,
`[NEW] DCT_BIOTA_Project_ONEBLUE_IRSA_UNIMI_BIRD_2024.xlsx` and the new
`DCT_Megafauna_BIOTA_Project_ONEBLUE_IRSA_dec26.xlsx`. Matrix code `BIO`.

The allowed values of the Biota parameters dictionary (Taxa group, Sex, Age class) are the
templates' own Dictionary sheet. Rule (user): fix what we can ourselves, locally; the user copies the
edits to the remote files. Done locally, 908 cells, listed
cell by cell in `data/work/biota-edits-2026-12-19.csv` (made by `data/work/biota_edits.py`, applied
by `data/work/setcells.py`, grouped for the remote in `data/work/biota-remote-edits-2026-12-19.md`):
- Taxa group spellings → the allowed values (`Cephalopods`/`chefalopoda` → Cephalopod, `Mammal` →
  Marine Mammal, `Reptile` → Sea Turtle, lowercase → capitalised). `Birds` → `Bird`, and `Bird` added
  to the dictionary's allowed values (`data/work/add-bird-taxa.sh <base-url>`) — [x] live (in prod's dictionary, seen 2026-12-20 after the sync; local has it from the sync).
- Sex `Female`/`Male` → `F`/`M`; Age class `Neonate`/`Young` → `Juvenile`; `N/A`, `nd`, `-` → blank.
- Ranges in number fields (`12.0-12.5`, `>40`, Excel dates that were `5-7`) blanked and kept in
  Notes; pooled `mean (range)` keeps the mean, the range goes to Notes. `Sample_Collection_BIOTA`
  rows 78–81 `20-41`…`20-44` read as an Excel drag-fill of `20-40`.
- Megafauna lengths/weights moved to Body length (cm) / Body weight (kg), as the Dictionary sheet says.
- `Sample_Collection_BIOTA` rows 108–109: "Loggerhead sea turtle" → Common bottlenose dolphin
  (Sample description "Dolphin muscle", GBIF columns and code suffix `Tt` all say dolphin).
  Turtle GBIF columns shifted (Class `Testudines`) fixed; Megafauna row 53 had a dolphin's GBIF columns.
- Megafauna: headers `Average length (cm)` / `Average individual wet weight (g)` → the dictionary's
  Total length / Individual wet weight; `Fork wet weight (g)` (empty) dropped; Sample Latitude/
  Longitude placeholder text ("add value representative of the station label", 33 rows) blanked.

**Still blocking the Biota Sample import (PO):** biota stations have no campaign (B2), the
station IDs differ between Stations and Station mapping (B1), `Sample_Collection_BIOTA` labels
stations by place (`Peniche` = 5 stations), the Megafauna file is not in Stations/Station mapping,
and the templates' "Candidate campaign" column (BJ) contradicts the geography (Peniche, Cadiz →
ION25; Saronikos gulf → TYR25; some `TYR25; ESP25`; empty in Megafauna). No Biota dataset exists.

### Biota: split by Candidate campaign (2026-12-19)

**Sources:** the three Biota files in `data/`, downloaded from Drive at 14:3x UTC on 2026-12-19, after
the PO filled in "Candidate campaign" and added `Case study` / `Campaign code` (Sample BK/BL, for Sample
code generation) to Megafauna and BIRD.
- The PO's Drive files did not have the 908 template fixes above. They were applied again
  (`data/work/setcells.py` with `biota-edits-2026-12-19.csv`; every old value matched).
- Sample_Collection_BIOTA got the two columns from us (`data/work/biota-codes-edits-2026-12-19.csv`):
  - Case study by the campaign's sea.
  - Campaign code only where the PO's own mapping decides it: NAD25 / TYR25 (the same campaigns in
    Megafauna) and AEG25 (index campaign of the same sea and year).
- LibreOffice with recalculate-on-load: every Sample and Biota parameters cell of the three sources
  equals its cached value (dates differ only in display).

**Split:** each source was split into one file per campaign by `data/work/split_biota.py` (its
docstring describes the rules), into `data/split-2026-12-19-biota/<source>/<source>__<campaign>.xlsx`.
Names use `_` for spaces and drop `[NEW] ` and `_Project_ONEBLUE` (Drive's upload failed on names of
119+ characters). 15 files: Megafauna 7, BIRD 1, Sample_Collection_BIOTA 7.
- A trailing "(…; verify)" note is not part of the campaign; the cell keeps it.
- Sample and Biota parameters: rows are split by campaign. Analytical results: sample columns are split by
  Sample Code or Tag. Every other sheet is copied whole. BIRD `VIO_01`–`VIO_04` name no sample and are
  kept.
- The split edits the XML, so formula cached values (the importer reads them) are kept.
- Template fixes:
  - Sample_Collection_BIOTA Sample!A103 (T120/25) built its code from row 107's station, so the code
    changed to `…_Venezia (VE)_T120/25`, in Sample and in Biota parameters.
  - In Megafauna, Sample!A65:A68 (empty rows) read row 61–64; their value stays empty.
- Checked:
  - `data/work/check_biota_split.py` per source: 63/63, 109/109 and 109/109 samples, 0 problems. It
    fails on a missing file and on the wrong source.
  - LibreOffice: 281 Sample Codes and 583 Biota parameters cells equal the cached values. A planted
    stale value was recalculated.

**Drive and index:**
- [x] First upload at 14:33 UTC, before the fixes and the new columns; replaced.
- [x] Re-uploaded at 14:49 UTC to Drive folder `1cImIz3vnZQG3ZpUYUTFZa3CWgVDqydD_`. The 15 files were
  downloaded again and are byte-identical to the split; ids are in `data/work/biota-split-drive-2026-12-19.tsv`.
- [x] Local index: the remote copy of 14:34 (with the PO's new Megafauna gids, unchanged at 14:49).
  Cells D16:F18 (Biota parameters, Samples, Chemistry of each source) are now
  "Initial file: <link>" plus one "Split file N: <link>" line per split file. F lists only files with
  chemistry. Built from the remote copy by `data/work/index_biota_links.py` + `setcells.py`
  (`data/work/index-biota-links-edits-2026-12-19.csv`). Laid out by `data/work/index_layout.py`:
  wrap on, top-aligned, D-F 140 wide, row heights to fit, no cell-wide links; checked by rendering in
  LibreOffice.
  - [x] Copied to the remote index by the user (15:44 UTC); data/Master data index.xlsx is now that remote copy.
- Live DKAN (checked 2026-12-19): the PO created 11 empty Biota datasets, one per campaign, titled as
  the Candidate campaign (`data/work/biota-datasets-live-2026-12-19.tsv`). Historical dolphin samples,
  North Adriatic (turtles) and Tyrrhenian Sea (turtles) each get split files from two sources.
  Tyrrhenian Sea (marine megafauna) 2024-2025 (2 samples, "species conflict; verify") has no dataset.
  The local site predates them: sync from prod before a local import.
- [x] 2026-12-20: the PO filled in the codes after the split (BIRD BIR24 → MED24; Spanish Coast ESP25;
  Iberian IBR25 / IBR26). Sources rebuilt as his Drive files + the 908 fixes (the only other
  difference), re-split: only those 3 files changed, only in Campaign code. Replaced on Drive as new
  versions (same ids); downloaded back, byte-identical.

### Biota: Sample codes and stations (2026-12-20)

- [x] `--codes-from-columns` (commit f9f1624): each row's case study and campaign come from its own
  `Case study` / `Campaign code` cells; its station is its Station mapping row's, whatever the label;
  no campaign_code needed in Station mapping; every row kept (one split file = one dataset; Iberian
  holds IBR25 and IBR26). Blank cells, cells other than letters and digits, and a case study other
  than the station's stop the run.
- [x] Local index: Stations and Station mapping rows of the 15 split files, by
  `data/work/biota_station_rows.py` (docstring has the rules). Station IDs as spelled in Stations
  (B1). Split rows matched back to their source rows (all 281); BIOTA/BIRD stations from the
  source's Station mapping rows, checked against each row's label (0 mismatches; the check fails
  when mutated). 59 Station mapping rows, no campaign_code.
  - Megafauna (not in the index): one station per Station Label. Same place within 5 km (the
    index's review threshold) reuses the station: Pellestrina → NAD-02 (3.3 km), Chioggia → NAD-07
    (0.9 km); their labels and source_files cells extended. 11 new: ION-01, NAD-08, MAD-01, TYR-05,
    NAD-09, TYR-06, TYR-07, NAD-10, NAD-11, NAD-12, TYR-08. Venezia, Cavallino Treporti, Rosolina
    are 8–10 km from the BIOTA stations of the same name, so new. Ionian Sea, North / Mid Adriatic
    Sea have no coordinates (flag `some_rows_without_parseable_coordinate_pair`); Pisa has two
    pairs 3.7 km apart (mean).
  - Paste files for the remote index: `data/work/biota-stations-2026-12-20-stations.tsv` (append
    to Stations), `-station-mapping.tsv` (append to Station mapping), `-stations-edits.csv`
    (4 cells of NAD-02 / NAD-07).
  - [ ] Remote index updated by the user.
- [ ] **PO (blocking):**
  - Historical dolphin samples 2011–2022 (Megafauna 15 rows, BIOTA 5): no Campaign code, none to
    infer (11 years, two seas).
  - Tyrrhenian Sea (marine megafauna) 2024–2025 (2 dolphins): no Campaign code (TYR25 by his
    area rule?) and no dataset.
  - Spanish Coast (biota) rows 46–55, Cadiz (Atlantic): C01 / ESP25 in his columns, but his
    Station mapping puts Cadiz at IBR-05, a C02 station.
  - BIRD: `Institution Code*` (required) blank in all 109 rows, Institution sheet empty; the file
    name says IRSA_UNIMI (CNR-IRSA or UNIMI?).
- [x] Template fix: the three Biota Sample sheets repeat AI:AL as AR:AU (same titles but for a
  double space, all empty), and duplicate headers stop the import. AR1:AU1 cleared
  (`data/work/biota-duplicate-headers-edits-2026-12-20.csv`), sources re-split: only those 4
  header cells changed in the 15 files. [ ] The 15 split files re-uploaded as new versions, and the
  edit made in the remote sources.
- [x] `--check` of the 15 split files (local Samples dictionary, `--index --codes-from-columns
  --extra-columns-to`): 10 pass; Historical dolphins ×2 and Tyrrhenian megafauna stop at their blank
  codes, Spanish Coast at the Cadiz case study, BIRD at Institution Code. Found and fixed on the way
  (9a2c10a): with `--extra-columns-to` the two columns moved into the remark before the codes read
  them.

### Deferred: Biota

Not needed until Biota is imported (see Scope above).

- [ ] **B1. Biota station IDs have a different spelling in each sheet. (PO)**
  Station mapping refers to biota stations as `BIO-C01-BAL-01`, `BIO-C02-IBR-02`, …, but the
  Stations sheet lists them as `BAL-01`, `IBR-02`, …. That's 32 Station mapping rows (2–9 and
  1351–1374, files `DCT_BIOTA_Project_ONEBLUE_IRSA_UNIMI_BIRD_2024.xlsx` and
  `Sample_Collection_BIOTA.xlsx`). Which spelling is correct?
- [ ] **B2. Biota stations have no campaign. (PO)**
  Rows 2–31 of the Stations sheet (ADR-01 … UNC-01, IBR-01 …) have an empty `campaign_code`, but
  the new Sample code needs one (the `ESP25` in `ONE-BLUE_C01_ESP25_…`). What should biota samples
  get: a campaign for each station, a special code such as `BIO`, or a code without a campaign?

## Sample imports with the index on the local site (2026-12-10)

Every template was imported twice into the local DKAN with `--index`. Aegean, Iberian Peninsula,
Irish Sea, North Adriatic, Ionian, Mid-Adriatic and Catalan Coast import, and the second import
keeps every code (Aegean: the two uploaded files are byte-identical). Still to do:

- [x] **Spanish Coast: 24 manta-trawl rows had text in number fields** (`30 min / 3 nusos`,
  `12:08 - 12:38`). Only in the old "10" file: the file the index links
  (`Sample_Collection&Results_MedSea_SpanishCoast_JulAug25 1.xlsx`) has Volume blank and Sampling
  duration - hours 0.5 in all of them (checked 2026-12-12). Dropped from the PO questions.
- [x] **Tyrrhenian Sea: four headers appeared twice**: Carbon organic particulate (μg/L), Nitrogen
  organic particulate (μg/L), Carbon organic dissolved (μmol/L), Nitrogen organic dissolved (mg/L)
  in columns 35–38 (AI:AL) and again in 44–47 (AR:AU). All eight are empty in all 991 rows (local
  and Drive copies identical), and the Dictionary describes both sets alike (rows 98–101 and
  107–110). Decided 2026-12-12 (user, no PO question): the second set deleted in the remote file
  (Sample AR:AU, Dictionary 107–110), verified, and the local copy replaced with it. Local run: 481
  rows, 44 parents, uploaded. Side effect of the Sheets save: Campaign!A2's cached formula value
  became `…_45859,375_…` (decimal comma) instead of `…_45859.375_…`; the Campaign sheet is not
  imported.
- [x] **Arctic: one file holds two campaigns (ARC23, ARC24), which have a dataset each.** The
  importer now takes `--campaign` (2026-12-12): it keeps the rows whose station is of that
  campaign, lists the others in the run log, and stops a sheet of several campaigns given none.
  Local run: ARC23 442 rows (106 parents), ARC24 10 rows (10 parents), both uploaded.
- [x] **Arctic: 107 rows had a time of day in Sampling duration - hours** (`16:00:00`,
  `00:29:00`, `23:20:00`, …; the same for every bottle of a cast, so a start time, not a
  duration). Decided 2026-12-12 (user, no PO question): the time moved into Date of sampling start
  (whose cell format already shows `hh:mm`), the duration cleared. Local file done; the remote got
  D2:D443 pasted, then F2:F453 cleared. Remote done and verified
  identical to the local file on every sheet (2026-12-12).

- [x] **Spanish Coast: 138 sediment latitudes had lost their decimals** (column O, rows 2004–2280,
  e.g. O2092 `37` for 36.6715), splitting cores of one station into two parent samples and placing
  them tens of km away. Fixed 2026-12-12 (user's decision): each station's cores share one
  longitude and depth, and every whole number is the rounding of the station's decimal latitude
  (123 cells); ST4 and ST6 from the station's other rows (39°52.012'N → 39.8669, 39°23.465'N →
  39.3911); ST20, which has two decimal values (36.1205, 36.1125), got 36.1125 as its sediment
  rows 858–862 give (listed in the PO email as a guess). Local import: 647 → 628 parents. Remote pasted and verified identical to local, all numbers (2026-12-12). This likely explains many `coordinate_extent_over_5_km_review` flags in the index.

**Ready for the live site (2026-12-12).** All 10 templates (11 imports: Arctic once per campaign)
pass on the local site with `data/work/import-samples.sh https://localhost`; every local file and
the index are identical to their Drive copies. The user imports to the live site with the same
script, after adding `source_sample_code` to the live Samples dictionary (the only difference from
the local one). The PO email now lists only the inferred Sample edits; the questions below were
not sent.

**Verified against DKAN's datastore (2026-12-12).** The importer's success said only that the file
was uploaded; DKAN imports it into the datastore afterwards, and two of its parser's habits lost
data there. Both fixed in the importer (commits c5dd043, ed5b81e), so the live import needs the
rebuilt binary (`cargo build -r -p dkan-importer`):
- **Backslashes:** DKAN reads `\` as an escape. The `\"` of a quote in the JSON of Remark 1
  (Iberian Peninsula `arenoso con guijarros y "petxines"`) broke the parse, and DKAN stopped the
  import at 1,882 of 2,441 rows, with `importerStatus: error`. Backslashes are now written doubled.
- **Characters cut by 8 KiB blocks:** DKAN converts each 8192-byte block to UTF-8 on its own, so a
  character on a boundary was garbled (Arctic row 321 `~0.7 µm` → `Âµm`, Spanish Coast row 1147
  `-20 ⁰C`). Such a record now has fields quoted to shift it; values unchanged.

After both, all 11 local imports were compared field by field with their CSVs through the datastore
API (`data/work/compare-datastore.py`): every row and value matches (DKAN drops `μ` from three
column names and writes numbers with fixed decimals; the placeholder becomes 0). Consistency
checks (`data/work/check-samples.py`): codes well formed, station in the code = `station_id`,
numbers 1..n per prefix with no gaps, (Sample Tag, source code) unique, dates well formed and in
the campaign's year, no negative depths, no blank tag/station/matrix/date.

**Source data errors left as they are** (the user: the templates are edited only for blockers;
these import fine). Template rows:
- Spanish Coast: ST01 rows 2–42 longitude `15.727E` (should be 2.2621); ST14 rows 562–614
  latitude 30.0753 (other rows 38.0753); ST12 rows 471–522 longitude −0.5728 (others +0.5729);
  ST15 rows 615–649 longitude +0.301 (others −0.301).
- Iberian Peninsula: ST08 rows 1279, 1280, 1283, 1284 at 43.7639, +7.2091 (ST01's position, sign
  flipped); ST11 rows 1281, 1282, 1285, 1286 longitude +1.99926 (others −1.99926); ST21 rows
  491–527 at ST16's position.
- Unclear: Iberian ST38 rows 994–1015 (−4.307 vs −5.312), ST40 rows 1042–1083 (−4.087 vs −4.840),
  ST24 rows 568–627 (40.737 vs 40.5727), ST01 manta trawl row 15 (44.57), ST20 rows 489–490 (ST19's
  position); field blanks at another station's position (Iberian 229, 233, 238; Spanish 227, 231,
  241, 392, 396, 402).

**To do:** the importer should wait for DKAN's datastore import and report its status and row
count, so a failure like the backslash one does not pass as success.

**Reviewed (2026-12-13), OK to merge and import.** Code and data reviewed independently. Follow-ups,
none triggered by the current files:
- A value starting with `\` still breaks DKAN's parser (unquoted: `Invalid Input c_escape`;
  quoted `"\\"`: `Machine did not halt`), checked with DKAN's own `Csv` parser. No current field
  starts with one. Refuse such a value with a named error, or write it so DKAN reads it.
- The refusal in `append_record` (no quoting clears the block boundary) has no test.
- The distribution CSV itself has doubled backslashes (3 Iberian rows): a standard CSV reader gets
  `\\"` in that JSON. The datastore is right.
- The §11 clippy lints (`unwrap_used`, `indexing_slicing`, …) and `#![forbid(unsafe_code)]` are not
  enforced by any `[lints]` table (older gap).
- Irish Sea Sample!B2 and B13 held several tags in one cell (B13 eight), so results tagged
  `ONE-BLUE-IE-01-A-C` (Analytical results (Water) uses it) would not match. **Fixed 2026-12-13**
  locally: B2 = `ONE-BLUE-IE-01-A-C`, B13 = `ONE-BLUE-IE-01-SG`, each equal
  to its Sample Code; re-imported locally, datastore verified. Remote edited by the user and
  verified identical to the local file on all 14 sheets (2026-12-13). B13 also
  named `ONE-BLUE-IE-01-{A,B,C}-PIFAS` and `-{A,B}-NT`, which have no rows of their own (stations
  02, 03, 08 have NT rows): station 01's NT samples may be missing from the sheet; not added.
- Irish Sea "Sampling duration - hours" (10.77–18.82) looks like a time of day, as the Arctic one
  was; imported as written.

## Open questions to data owners (Analytical results)

Raised by the unpivoter as "Questions to data owners" in the run logs of 2026-11-07/08. Each needs an answer, then a change to the unpivoter and a re-import of the
affected datasets. Points 4 and 5 are data left out of DKAN. Points 1–3 are already uploaded using
the assumption described.

- [ ] **"detected, not quantified" is not in the template's dropdown.** Results between the Limit of
  detection and the Limit of quantification, and `<LOQ`/`<MLOQ` results, are imported with Detection
  characterisation "detected, not quantified". The template has "detected semiquantitatively". Which
  one should be used? 3,640 cells: Arctic Ocean 2023 (I) 1,389; Spanish Coast 2025 1,344 (column water
  902, PFAS 366, Sediment 56, MNPLs water 11, Air 8, column wa-1 1); Ionian Sea 2025 886; Arctic Ocean
  2024 (II) 14; Iberian Peninsula 2026 Marine Toxins 7.
- [ ] **Numbers in rows with no Limit of quantification** are imported as "detected quantitatively",
  unless they are below the row's Limit of detection. Is that correct? 3,274 cells, Spanish Coast 2025:
  PFAS 2,190, Sediment 905, Air 179.
- [ ] **`X` in rows with no Concentration units** is imported as Peak Area (detected qualitatively),
  and the units are left blank. Is that correct? 116 cells: Spanish Coast 2025 (Sediment 88, MNPLs
  water 5, Air 2); Tyrrhenian Sea 2025 MNPLs 21.
- [ ] **µg/L rows are not imported.** How should they be handled (for example, converted to ng/L)? 42
  cells, Tyrrhenian Sea 2025, MNPLs sheet rows 2–5.
- [ ] **ng/L rows with no Limit of detection and no Limit of quantification are not imported**,
  because without either limit their results can't be characterised. Should they be imported, and if
  so, how? 69 cells, Arctic Ocean 2023, Analytical results (I).
- [ ] **When the Analytical results are imported again, match each result to its sample by
  Sample Tag and Sample Code together** (PO, 2026-12-10). A Sample Tag alone can belong to two
  samples: 9 tags in `DCT_Project_ONEBLUE_Ionian_SeaWater_Nov2026.xlsx` and 9 in
  `DCT_Project_ONEBLUE__Mid_Adriatic_SeaWater_nov2026.xlsx` are on a seawater row and a sediment
  row. See "For the PO", question 4.

## Done (2026-10-03)

- [x] **Empty numeric cells are uploaded as zero.** Kept on purpose, because DKAN infers column types
  from the CSV. Now documented on `NUMERIC_PLACEHOLDER` / `INTEGER_PLACEHOLDER` and in
  `crates/dkan-importer/README.md`, and pinned by `tests/excel_file_pipeline_test.rs`.
- [x] **Excel error cells (`#N/A`, ...) were uploaded as zero.** They now stop the import with a list of
  the affected cells. *Reversed on 2026-11-05 at the data owner's request:* error cells are read as blank
  cells again (so a numeric one is uploaded as the placeholder), and the run lists every one of them.
- [x] **Ambiguous dates.** Numeric dates are read day-first only. Month-first dates, and any other
  text in a `date`/`date-time` column, are now validation errors (previously uploaded as-is).
- [x] **Failures writing `errors.log` were ignored.** `write_error_to_log` now returns an error, and
  callers put the details in the error message when the log cannot be written.
- [x] **Data dictionary download didn't check the status and sent a placeholder header.** It now
  checks the status and no longer sends the `Bearer <token>` header. Tested against a local stub
  server.
- [x] **Panics where an error should be returned.** Fixed in `main.rs` (non-HTTPS URL, password prompt,
  CSV export), `utils.rs` (upload response without `file_url`) and `data_dictionary.rs`
  (dictionary without a title).
- [x] **Pivoter wrote dates as serial numbers.** It now applies a date format. Added the pivoter's
  first tests.
- [x] **Placeholder tests** (`assert!(true)` and one with no assertions) deleted.
- [x] **`mod tests` without `#[cfg(test)]`** fixed.
- [x] **`multipleOf` rounding that silently changed values** removed. Values are now validated
  against `multipleOf` as they are, with the existing floating-point tolerance.
- [x] **Schema errors swallowed in `extract_field_schemas`** — errors are now propagated.
- [x] **Clippy warnings** fixed. `cargo clippy --workspace --all-targets -- -D warnings` is clean.
- [x] **`pivoter` was committed as a broken submodule pointer**, so its source was never in the
  repository. It is now tracked as normal files.

## Deliberately not planned

Not worth the cost for an internal import tool: the clippy restriction lints and fuzzing (the panic
fixes above cover the real risk), memory tuning (§10), and splitting `excel_validator.rs`. Adding
`#![forbid(unsafe_code)]` is a one-line change per crate if wanted; there is no `unsafe` code.

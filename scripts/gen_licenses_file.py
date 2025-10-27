#!/usr/bin/env python3
"""
Generate an OPEN_SOURCE_LICENSES.md grouped by SPDX license from multiple
`cargo-attribution` outputs (one per target triple).

Features:
- Chooses a single SPDX ID per crate using a preference order
  (BSD-3-Clause → MIT → Apache-2.0 → BSD-2-Clause → ISC → MPL-2.0 → Zlib → Unicode-3.0 → 0BSD → CC0-1.0 → OpenSSL → Unlicense).
- Collapses multiple versions per crate name (configurable).
- Links crate names to crates.io (repo links omitted for compactness).
- Annotates only when the original license expression contains an OR between licenses: “— used under <SPDX>”.
- Extracts © holders (with years) from LICENSE headers (best-effort, first ~40 lines), fallback to Cargo authors.
- Embeds ONE canonical license text per SPDX ID from cargo-attribution's `licenses/` dir.
- Includes license exceptions (e.g., LLVM-exception) if used.
- Appends Apache NOTICE appendix by scanning NOTICE files via `cargo metadata`.
- Adds a short note that SPDX canonical texts may include placeholders (YEAR/OWNER).

Usage:
  python3 gen_open_source_licenses.py OPEN_SOURCE_LICENSES.md attribution-<triple> [more ...]

Run from the workspace root so `cargo metadata` can resolve packages.
Requires Python 3.11+ (tomllib). For Python 3.10, install `tomli` and adjust the import.
"""

from __future__ import annotations

import sys, re, subprocess, json, hashlib
from collections import defaultdict
from pathlib import Path

# ---------------- Configuration ----------------

# Preferred license order (first match wins)
PREFERRED = [
    "BSD-3-Clause","MIT","Apache-2.0","BSD-2-Clause","ISC",
    "MPL-2.0","Zlib","Unicode-3.0","0BSD","CC0-1.0","OpenSSL","Unlicense",
]

# Collapse multiple versions of the same crate name into one bullet
COLLAPSE_VERSIONS = True

# Prefer © holders extracted from LICENSE headers; fallback to Cargo authors
USE_LICENSE_COPYRIGHTS = True

# Annotate when the crate had an OR expression (true dual-/multi-licensing)
ANNOTATE_DUAL_LICENSE = True

# Link crate names to crates.io
LINK_CRATE_NAME_TO_CRATES_IO = True

# Append a "Third-party notices" appendix by scanning NOTICE files
APPEND_NOTICES = True

# Max bytes to read from a NOTICE file (0 = no limit)
NOTICE_MAX_BYTES = 0

# Candidate notice filenames (top-level of each crate dir)
NOTICE_FILENAMES = [
    "NOTICE", "NOTICE.txt", "NOTICE.md", "NOTICE.rst",
    "THIRD_PARTY_NOTICES", "THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.md"
]

# Candidate license filenames (top-level of each crate dir)
LICENSE_FILENAMES = [
    "LICENSE", "LICENSE.txt", "LICENSE.md",
    "COPYING", "COPYING.txt", "COPYING.md",
    "LICENSE-MIT", "LICENSE-APACHE", "LICENSE-APACHE-2.0",
    "LICENCE", "LICENCE.txt", "LICENCE.md",
]

# ---------------- Helpers ----------------

try:
    import tomllib  # py3.11+
except ModuleNotFoundError:  # pragma: no cover
    import tomli as tomllib  # type: ignore

def eprint(*a, **kw):
    print(*a, file=sys.stderr, **kw)

def choose_id(expr: str) -> str:
    """Pick a single SPDX ID from an expression using PREFERRED order."""
    toks = re.split(r'[^A-Za-z0-9\.-]+', expr or "")
    for spdx in PREFERRED:
        if spdx in toks:
            return spdx
    for t in toks:
        if re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9\.-]+', t):
            return t
    return "UNKNOWN"

def extract_exceptions(expr: str) -> list[str]:
    """Extract SPDX exception IDs used with WITH (e.g., LLVM-exception)."""
    ex: list[str] = []
    if not expr:
        return ex
    parts = re.split(r'\s+', expr)
    for i, tok in enumerate(parts):
        if tok == "WITH" and i + 1 < len(parts):
            nxt = parts[i+1]
            if re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9\.-]+', nxt):
                ex.append(nxt)
    return ex

def load_deps(attr_dir: Path) -> list[dict]:
    p = attr_dir / "dependencies.toml"
    if not p.exists():
        eprint(f"[warn] dependencies.toml not found in {attr_dir}")
        return []
    data = tomllib.loads(p.read_text(encoding="utf-8"))
    return data.get("dependencies", [])

def cargo_manifest_paths() -> dict[tuple[str,str], Path]:
    """Return {(name,version): package_dir} via `cargo metadata`."""
    try:
        proc = subprocess.run(
            ["cargo", "metadata", "--format-version=1"],
            check=True, capture_output=True, text=True
        )
    except Exception as exc:  # pragma: no cover
        eprint(f"[warn] Unable to run `cargo metadata`: {exc}")
        return {}
    try:
        meta = json.loads(proc.stdout)
    except json.JSONDecodeError:  # pragma: no cover
        eprint("[warn] Failed to parse cargo metadata JSON")
        return {}
    mapping: dict[tuple[str,str], Path] = {}
    for pkg in meta.get("packages", []):
        name = pkg.get("name")
        ver  = pkg.get("version")
        mpath = pkg.get("manifest_path")
        if name and ver and mpath:
            mapping[(name, ver)] = Path(mpath).parent
    return mapping

def read_license_text_factory(license_dirs: list[Path]):
    """Build a reader that can find canonical license texts in multiple layouts."""
    def read_license_text(lic_id: str) -> str | None:
        candidates: list[Path] = []
        for L in license_dirs:
            candidates.extend([
                L / lic_id,                     # no extension
                L / f"{lic_id}.txt",            # with .txt
                L / "text" / f"{lic_id}.txt",   # subdir 'text'
            ])
        for p in candidates:
            if p.exists() and p.is_file():
                try:
                    return p.read_text(encoding="utf-8")
                except Exception:
                    pass
        return None
    return read_license_text

def read_exception_text_factory(license_dirs: list[Path]):
    """Build a reader for SPDX exception texts."""
    def read_exception_text(ex_id: str) -> str | None:
        candidates: list[Path] = []
        for L in license_dirs:
            candidates.extend([
                L / "exceptions" / ex_id,              # no extension
                L / "exceptions" / f"{ex_id}.txt",     # with .txt
            ])
        for p in candidates:
            if p.exists() and p.is_file():
                try:
                    return p.read_text(encoding="utf-8")
                except Exception:
                    pass
        return None
    return read_exception_text

def find_notice_files(crate_dir: Path) -> list[Path]:
    """Return list of notice files at the top-level of a crate dir."""
    res: list[Path] = []
    try:
        items = list(crate_dir.iterdir())
    except Exception:
        return res
    names_lower = {n.name.lower(): n for n in items if n.is_file()}
    for cand in NOTICE_FILENAMES:
        p = names_lower.get(cand.lower())
        if p:
            res.append(p)
    return res

def find_license_files(crate_dir: Path) -> list[Path]:
    """Return list of license files at the top-level of a crate dir."""
    res: list[Path] = []
    try:
        items = list(crate_dir.iterdir())
    except Exception:
        return res
    names_lower = {n.name.lower(): n for n in items if n.is_file()}
    for cand in LICENSE_FILENAMES:
        p = names_lower.get(cand.lower())
        if p:
            res.append(p)
    return res

def read_file(p: Path) -> str:
    if NOTICE_MAX_BYTES and p.stat().st_size > NOTICE_MAX_BYTES:
        with p.open("rb") as f:
            return f.read(NOTICE_MAX_BYTES).decode("utf-8", errors="replace")
    return p.read_text(encoding="utf-8", errors="replace")

def extract_copyright_holders(text: str) -> list[str]:
    """Extract 'Copyright (c) YEAR[-YEAR] HOLDER' lines from the header of LICENSE files.
    Heuristics to avoid SPDX placeholders and Apache boilerplate:
      - require a 4-digit year (or range) on the line
      - ignore lines containing '[' or ']' or 'yyyy'
      - only scan the first ~40 lines
      - stop scanning when we hit common preambles ("Permission is hereby granted", "Apache License", "TERMS AND CONDITIONS", "APPENDIX")
    """
    holders: list[str] = []
    seen = set()
    lines = text.splitlines()
    max_scan = min(len(lines), 40)
    stop_markers = (
        "Permission is hereby granted",  # MIT/Zlib etc.
        "Apache License",                 # Apache canonical body
        "TERMS AND CONDITIONS",
        "APPENDIX",
    )
    for i in range(max_scan):
        line = lines[i].strip()
        if not line:
            continue
        L = line.lower()
        if any(m.lower() in L for m in stop_markers):
            break
        m = re.match(r'(?i)^copyright\s*\(c\)?\s*(?P<years>\d{4}(?:\s*[-–]\s*\d{4})?)\s+(?P<holder>.+)$', line)
        if not m:
            continue
        years = re.sub(r'\s+', ' ', (m.group('years') or '').strip())
        holder = (m.group('holder') or '').strip(" .;-")
        bad = ('[' in years or ']' in years or 'yyyy' in years.lower() or
               '[' in holder or ']' in holder or 'yyyy' in holder.lower())
        if bad or not holder:
            continue
        s = f"{years} {holder}".strip()
        if s and s not in seen:
            seen.add(s)
            holders.append(s)
    return holders

# Build display name (optionally link to crates.io)
def _name_label(crate_name: str) -> str:
    if LINK_CRATE_NAME_TO_CRATES_IO:
        return f"**[{crate_name}](https://crates.io/crates/{crate_name})**"
    return f"**{crate_name}**"

# ---------------- Main ----------------

def main(out_md: str, *attr_dirs: str) -> None:
    if not attr_dirs:
        eprint("usage: gen_open_source_licenses.py <OUTPUT.md> <attribution-dir> [more attribution-dirs...]")
        sys.exit(2)

    attr_paths = [Path(d) for d in attr_dirs]
    license_dirs = [p / "licenses" for p in attr_paths]
    read_license_text = read_license_text_factory(license_dirs)
    read_exception_text = read_exception_text_factory(license_dirs)

    # Gather deps and choose a single SPDX id per crate
    seen: dict[tuple[str,str], dict] = {}
    for d in attr_paths:
        for dep in load_deps(d):
            key = (dep.get("name"), dep.get("version"))
            if key not in seen:
                dep["_chosen_id"] = choose_id(dep.get("license",""))
                dep["_exceptions"] = extract_exceptions(dep.get("license",""))
                seen[key] = dep

    # Mark dual-/multi-licensed crates (OR-only annotation)
    def _extract_ids(expr: str) -> list[str]:
        toks = re.split(r'[^A-Za-z0-9\.-]+', expr or "")
        ids = [t for t in toks if t and t not in ("AND","OR","WITH")]
        return [t for t in ids if re.search(r'[A-Za-z]', t)]

    def _is_or_expression(expr: str) -> bool:
        expr = expr or ""
        # Ignore exceptions like "WITH LLVM-exception" when checking for OR
        expr_wo_ex = re.sub(r'\bWITH\b\s+[A-Za-z0-9\.-]+', '', expr, flags=re.IGNORECASE)
        return bool(re.search(r'\bOR\b', expr_wo_ex, flags=re.IGNORECASE))

    for _dep in seen.values():
        expr = _dep.get("license","") or ""
        ids = set(_extract_ids(expr))
        _dep["_is_multi"] = len(ids) > 1
        _dep["_is_or"] = _is_or_expression(expr)
        _dep["_license_expr"] = expr

    # Group by chosen license id & collect exceptions
    groups: dict[str, list[dict]] = defaultdict(list)
    exceptions_by_license: dict[str, set[str]] = defaultdict(set)
    for dep in seen.values():
        lic_id = dep["_chosen_id"]
        groups[lic_id].append(dep)
        for ex in dep["_exceptions"]:
            exceptions_by_license[lic_id].add(ex)

    # Build per-crate © holders from LICENSE files (best-effort)
    manifest_map = cargo_manifest_paths()
    license_copyrights: dict[tuple[str,str], list[str]] = {}
    if manifest_map and USE_LICENSE_COPYRIGHTS:
        for dep in seen.values():
            key = (dep.get("name"), dep.get("version"))
            crate_dir = manifest_map.get(key)
            if not crate_dir:
                continue
            holders_accum: list[str] = []
            for lf in find_license_files(crate_dir):
                try:
                    txt = read_file(lf)
                except Exception:
                    continue
                hs = extract_copyright_holders(txt)
                for h in hs:
                    if h not in holders_accum:
                        holders_accum.append(h)
            if holders_accum:
                license_copyrights[key] = holders_accum

    # Emit bullets for a license section
    def emit_bullets_for_license(lic_id: str, out_lines: list[str]) -> None:
        deps = groups[lic_id]
        if COLLAPSE_VERSIONS:
            by_name: dict[str, list[dict]] = defaultdict(list)
            for dep in deps:
                by_name[dep.get("name","")].append(dep)
            for name in sorted(by_name.keys(), key=str.lower):
                reps = by_name[name]
                vers = sorted({d.get("version") for d in reps if d.get("version")})
                repo = next((d.get("repository") for d in reps if d.get("repository")), None)
                authors = next((d.get("authors") for d in reps if d.get("authors")), [])
                # Merge holders across versions
                holders_set = set()
                for d in reps:
                    k = (d.get("name"), d.get("version"))
                    for h in license_copyrights.get(k, []):
                        holders_set.add(h)
                holders = sorted(holders_set)
                name_label = _name_label(name)
                line = f"- {name_label}"
                if vers:
                    line += " v" + ", v".join(vers)
                # repo omitted per your preference
                if holders:
                    line += " — © " + "; ".join(holders)
                elif authors:
                    line += " — © " + ", ".join(authors)
                if ANNOTATE_DUAL_LICENSE and any(d.get("_is_or") for d in reps):
                    line += f" — used under {lic_id}"
                out_lines.append(line + "\n")
        else:
            for dep in sorted(deps, key=lambda x: (x.get("name","").lower(), x.get("version") or "")):
                name = dep.get("name","")
                ver  = dep.get("version")
                # repo omitted per your preference
                authors = dep.get("authors") or []
                key = (name, ver)
                holders = license_copyrights.get(key, [])
                name_label = _name_label(name)
                line = f"- {name_label}"
                if ver: line += f" v{ver}"
                if holders:
                    line += " — © " + "; ".join(holders)
                elif authors:
                    line += " — © " + ", ".join(authors)
                if ANNOTATE_DUAL_LICENSE and dep.get("_is_or"):
                    line += f" — used under {lic_id}"
                out_lines.append(line + "\n")

    # Emit markdown
    out: list[str] = []
    out.append("# Open Source Licenses\n\n")
    out.append("**Onionmasq** is dual licensed under both [Apache-2.0](https://spdx.org/licenses/Apache-2.0.html) and [MIT](https://spdx.org/licenses/MIT.html)\n\n")
    out.append("Below is a list of third-party Rust libraries bundled in this app, grouped by license.\n\n")
    out.append("_Note: License texts below are the official SPDX canonical versions and may include placeholders (e.g., YEAR/OWNER). Actual attributions appear in the bullets above._\n\n")

    for lic_id in sorted(groups.keys()):
        lic_link = f"[{lic_id}](https://spdx.org/licenses/{lic_id}.html)"
        out.append(f"## {lic_link}\n\n")

        emit_bullets_for_license(lic_id, out)

        # One canonical license text
        text = read_license_text(lic_id)
        out.append("\n<details><summary>Full license text</summary>\n\n")
        out.append(text or "_(License text file not found by cargo-attribution.)_")
        out.append("\n\n</details>\n")

        # Any exceptions used with this license (once each)
        exs = sorted(exceptions_by_license.get(lic_id, []))
        for ex in exs:
            ex_text = read_exception_text(ex)
            out.append(f"\n<details><summary>License exception: {ex}</summary>\n\n")
            out.append(ex_text or "_(Exception text file not found by cargo-attribution.)_")
            out.append("\n\n</details>\n")

        out.append("\n---\n\n")

    # Append Third-party notices appendix (Apache NOTICE, etc.)
    if APPEND_NOTICES:
        # Collect Apache-2.0 deps and scan for NOTICE files
        notices_items: list[tuple[str,str,str]] = []
        manifest_map2 = cargo_manifest_paths()  # ensure we have it
        apache_deps = [d for d in seen.values() if d["_chosen_id"] == "Apache-2.0"]
        for dep in apache_deps:
            key = (dep.get("name"), dep.get("version"))
            crate_dir = manifest_map2.get(key) if manifest_map2 else None
            if not crate_dir:
                continue
            for nf in find_notice_files(crate_dir):
                try:
                    txt = read_file(nf)
                except Exception as exc:
                    eprint(f"[warn] Could not read NOTICE for {key}: {exc}")
                    continue
                crate_id = f"{dep.get('name')} v{dep.get('version')}"
                notices_items.append((crate_id, str(nf), txt))

        # Deduplicate by content hash
        deduped: list[tuple[str,str,str]] = []
        seen_hashes: set[str] = set()
        for crate_id, path_str, txt in notices_items:
            h = hashlib.sha256(txt.encode("utf-8")).hexdigest()
            if h not in seen_hashes:
                seen_hashes.add(h)
                deduped.append((crate_id, path_str, txt))
        notices_items = deduped

        if notices_items:
            out.append("# Third-party notices\n\n")
            out.append("The following notices are provided as required by their respective projects (e.g., Apache-2.0 §4(d)).\n\n")
            for crate_id, path_str, txt in notices_items:
                out.append(f"## {crate_id}\n\n")
                out.append(f"_Source: {path_str}_\n\n")
                out.append("```text\n")
                out.append(txt.rstrip("\n"))
                out.append("\n```\n\n")

    Path(out_md).write_text("".join(out), encoding="utf-8")
    eprint(f"[ok] Wrote {out_md}")

if __name__ == "__main__":
    if len(sys.argv) < 3:
        eprint("usage: gen_open_source_licenses.py <OUTPUT.md> <attribution-dir> [more attribution-dirs...]")
        sys.exit(2)
    main(sys.argv[1], *sys.argv[2:])

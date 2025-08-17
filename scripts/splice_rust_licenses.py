#!/usr/bin/env python3
import sys, pathlib, hashlib

MARK_BEGIN = "<!-- BEGIN RUST DEPENDENCIES -->"
MARK_END   = "<!-- END RUST DEPENDENCIES -->"

USAGE = f"""Usage:
  scripts/splice_rust_licenses.py <TOR_VPN_OPEN_SOURCE_LICENSES.md> <RUST_OPEN_SOURCE_LICENSES.md> [--check]

It replaces the content between:
  {MARK_BEGIN}
  {MARK_END}
with the generated Rust licenses.
If markers don't exist, it appends a new "## Rust dependencies" section with markers at the end.
"""

def main():
    if len(sys.argv) < 3:
        print(USAGE, file=sys.stderr); sys.exit(2)
    check_mode = ("--check" in sys.argv)
    args = [a for a in sys.argv[1:] if a != "--check"]
    out_file = pathlib.Path(args[0])
    rust_file = pathlib.Path(args[1])

    if not out_file.exists():
        print(f"error: {out_file} not found", file=sys.stderr); sys.exit(1)
    if not rust_file.exists():
        print(f"error: {rust_file} not found", file=sys.stderr); sys.exit(1)

    base = out_file.read_text(encoding="utf-8")
    rust = rust_file.read_text(encoding="utf-8")

    # Build the section we will insert
    section = []
    section.append(MARK_BEGIN + "\n")
    section.append("\n## Rust dependencies\n\n")
    section.append(rust.strip() + "\n")
    section.append(MARK_END + "\n")
    new_block = "".join(section)

    if MARK_BEGIN in base and MARK_END in base:
        pre, rest = base.split(MARK_BEGIN, 1)
        _, post = rest.split(MARK_END, 1)
        updated = pre + new_block + post
    else:
        # Append to end, with a horizontal rule
        sep = "" if base.endswith("\n") else "\n"
        updated = base + sep + "\n---\n\n" + new_block

    if check_mode:
        def digest(s: str) -> str:
            return hashlib.sha256(s.encode("utf-8")).hexdigest()
        if digest(updated) != digest(base):
            print("Rust licenses section is out of date. Please run the generator and commit the changes.", file=sys.stderr)
            sys.exit(1)
        else:
            print("Rust licenses section is up to date.")
            return

    out_file.write_text(updated, encoding="utf-8")
    print(f"ok: spliced Rust licenses into {out_file}")

if __name__ == "__main__":
    main()

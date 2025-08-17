# 3rd-party open source licenses

This file details the goals, and process for generating a proper set of licenses
and copyright attributions that are required for inclusion in any distribution.

## Goals

We want to create a file that lists the proper licenses, and attributions
(copyright lines) for every necessary dependency, including canonical links to
the crate. Each dependency needs to be listed, its license needs to be noted and
its copyright information also noted. The full license and any necessary,
license-dependent, notices or exceptions should also be included.

We want to include only transitive runtime dependencies, and omit build/dev
dependencies. We want a single, verbatim license text per SPDX ID using the
canonical license from SPDX. This keeps the file short and clear, while
remaining complaint.

This generator prefers BSD-3-Clause over alternatives when a crate is
dual-/multi-licensed, so anything like `BSD-3-Clause OR MIT` or `MIT OR
Apache-2.0 OR BSD-3-Clause` will be grouped under BSD-3-Clause, with annotations
of dual/multi-licensed crates.

**NOTE:** The current method currently narrows the scope to those dependencies
that are Android only. This will need to be expanded to include other platforms,
as necessary.

## Howto

`scripts/gen_licenses.sh` will by default output `OPEN_SOURCE_LICENSES.md`,
unless otherwise specified as the first argument. It will install
`cargo-attribution`, if you do not have it installed; ensure the correct targets
exist, and generate attributions for each platform. It will then run
`gen_licenses_file.py` which will parse the `cargo-attribution` outputs and
group them together and then produce the `OPEN_SOURCE_LICENSES.md` output.

**NOTE:** the `attribution*/` directories that are created do not need to be
checked into the repository, they are transitive.

The resulting file should be added to the **Tor VPN** `OPEN_SOURCE_LICENSES.md`
file so that it lists licenses properly.

This should be wired up into the CI to generate this automatically.

## How generating license information works

To generate the `OPEN_SOURCE_LICENSES.md` file found here, `cargo-attribution`
was used for each relevant target, which produces (not checked into the
repository):

- `attribution-<triple>/dependencies.toml`: (one record per runtime dep: name,
version, license expr, authors, repo)
- `attribution-<triple>/self.toml`
- `attribution-<triple>/licenses/<SPDX-ID>.txt`: (canonical SPDX license texts fetched)

**NOTE:** one dependency, `bounded-vec-deque` declares a license, "GPL-3.0+ OR
BSD-3-Clause", but the SPDX parser used by cargo-attribution rejects the old +
suffix for GNU licenses (SPDX 3.0 replaced it with explicit forms), so it errors
with `GnuNoPlus`. The modern, valid spellings are GPL-3.0-or-later or
GPL-3.0-only. The right way that this is supposed to be put into the
`bounded-vec-dequeue` license is, "GPL-3.0-or-later OR BSD-3-Clause".

Irritatingly, there is no way to override this with `cargo-attribution`, one has
to either fix it upstream, vendor the library, or patch the file locally so the
script can run. `cargo-attribution` parses the license from Cargo metadata, so
it chokes before any external override could apply. `cargo-attribution` gets
each crate’s license from your local Cargo checkout (via cargo metadata),
i.e. from the crate's own Cargo.toml on disk. The `bounded-vec-dequeue` project
source link on docs.rs points to a gitlab.com repository that no longer exists,
indeed the entire user on gitlab.com doesn't exist any longer
(cf. https://gitlab.com/Moongoodboy/bounded-vec-deque and
https://gitlab.com/Moongoodboy), so submitting a bug or MR upstream is
difficult. As a result, in order to proceed, I changed the local cargo
checkout's metadata of the project to be able to continue.

Once `cargo-attribution` has successfully run, then we generate one Markdown
file (grouped by SPDX) from the per-target outputs by reading all the
dependencies.toml files from the per-target folders, de-duplicating crates by
(name, version), chooses a single license ID per crate using a preferred order,
groups crates under that license, embeds the canonical text from
licenses/<ID>.txt (so each license body appears once).

That will produce a single OPEN_SOURCE_LICENSES.md with one section per SPDX ID,
all crates under that section (with repo + © authors when present), and one
canonical license text pulled from cargo-attribution’s downloaded SPDX files. 

The notices appendix pulls top-level files named NOTICE, NOTICE.txt, NOTICE.md,
etc., for crates you’re using under Apache-2.0 (per §4(d)).

This produces a grouped once, single canonical text per license, with per-crate
attributions inline, along with exceptions captured once under the relevant
license (eg. the LLVM exception sits under Apache-2.0 as a single expandable
block), and finally version collapsing should be clear so we avoid repetition,
while still maintaining precision. 


